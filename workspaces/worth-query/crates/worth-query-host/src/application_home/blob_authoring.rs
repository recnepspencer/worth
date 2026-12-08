//! Binds attempt staging to this Home's physical blob store and branch policy.
use std::sync::Arc;

use super::branch_catalog::BranchAbility;
use super::runtime::WorthQueryApplicationHome;
use super::storage::{BlobError, BlobKey, BlobPutOptions, BlobStore, BlobWritePrecondition};
use crate::session::blobs::{object_key, staging_namespace};
use worth_foundational::facade::HomeIncarnation;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestExt as _;
use worth_runtime_world::facade::{AttemptBlobMedia, BlobStageDenial, StagedBlobId};

// Lease keys sort after every hexadecimal payload key.
const LEASE_PREFIX: &str = "lease.";

impl<S: ApplicationSchema, P: 'static> WorthQueryApplicationHome<S, P> {
    pub(crate) fn install_blob_authoring(&self) -> Result<(), BlobError> {
        let runtime = self.graph_runtime();
        if !runtime.has_blob_fields() {
            return Ok(());
        }
        if let Some(global) = &self.inner.global
            && self.inner.directory.is_some()
        {
            let reaped = reap_staging_leases(&self.relational_blob_store()?)?;
            global
                .world()
                .blob_staging()
                .note_reaped_attempt_leases(reaped);
        }
        let home: Arc<HomeLoan<S, P>> = Arc::new(self.internal_home_loan());
        runtime.install_blob_authoring(
            Arc::new(HomeBlobMedia(home.clone())),
            self.home_incarnation()
                .unwrap_or_else(HomeIncarnation::initial),
            self.relational_blob_staging_bytes(),
            move |principal, scope, branch, phase| {
                let Some(home) = home() else {
                    return false;
                };
                let Some(authorization) = home.inner.branch_authorization.as_ref() else {
                    return false;
                };
                let runtime = home.graph_runtime();
                if home.inner.environments.governs(runtime, branch) {
                    return false;
                }
                let request = runtime
                    .request(principal, scope)
                    .on_branch(runtime.current_world());
                authorization
                    .require(BranchAbility::StageBlob, &request, phase)
                    .is_ok()
            },
        );
        Ok(())
    }
}

type HomeLoan<S, P> = dyn Fn() -> Option<WorthQueryApplicationHome<S, P>> + Send + Sync;

struct HomeBlobMedia<S, P>(Arc<HomeLoan<S, P>>);

impl<S: ApplicationSchema, P: 'static> AttemptBlobMedia for HomeBlobMedia<S, P> {
    fn stage(
        &self,
        id: StagedBlobId,
        object: [u8; 32],
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), BlobStageDenial> {
        let home = (self.0)().ok_or(BlobStageDenial::Unavailable)?;
        let store = home.relational_blob_store().map_err(unavailable)?;
        let namespace = staging_namespace();
        let key = object_key(&object);
        let insert = || BlobPutOptions {
            precondition: BlobWritePrecondition::IfAbsent,
            ..Default::default()
        };
        let head = match store.head(&namespace, &key).map_err(unavailable)? {
            Some(head) => head,
            None => match stage_payload(&store, &namespace, &key, bytes, insert(), execution) {
                Ok(head) => head,
                Err(BlobError::PreconditionFailed) => store
                    .head(&namespace, &key)
                    .map_err(unavailable)?
                    .ok_or(BlobStageDenial::Unavailable)?,
                Err(cause) => return Err(unavailable(cause)),
            },
        };
        if head.etag.bytes() != object || head.byte_len != bytes.len() as u64 {
            return Err(BlobStageDenial::Unavailable);
        }
        store
            .put(&namespace, &lease_key(id), &object, insert())
            .map_err(unavailable)?;
        Ok(())
    }

    fn retire_lease(&self, id: StagedBlobId) {
        if let Some(home) = (self.0)()
            && let Ok(store) = home.relational_blob_store()
        {
            let _ = store.delete(&staging_namespace(), &lease_key(id));
        }
    }
}

fn stage_payload(
    store: &BlobStore<'_>,
    namespace: &super::storage::BlobNamespace,
    key: &BlobKey,
    bytes: &[u8],
    options: BlobPutOptions,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<super::storage::BlobHead, BlobError> {
    let mut upload = store.begin_put(namespace, key, options)?;
    for chunk in bytes.chunks(256 * 1024) {
        execution.consult().map_err(|_| BlobError::UploadFailed)?;
        upload.write_chunk(chunk)?;
    }
    execution.consult().map_err(|_| BlobError::UploadFailed)?;
    upload.commit()
}

fn unavailable(_: BlobError) -> BlobStageDenial {
    BlobStageDenial::Unavailable
}

pub(crate) fn lease_key(id: StagedBlobId) -> BlobKey {
    BlobKey::parse(&format!(
        "{LEASE_PREFIX}{}",
        object_key(&id.object_bytes()).as_str()
    ))
    .expect("attempt lease coordinates are valid keys")
}

fn reap_staging_leases(store: &BlobStore<'_>) -> Result<usize, BlobError> {
    let namespace = staging_namespace();
    let mut after = None;
    let mut reaped = 0_usize;
    loop {
        let page = store.list_prefix(&namespace, LEASE_PREFIX, after.as_ref(), 64)?;
        for lease in page.items {
            reaped += usize::from(store.delete(&namespace, &lease.key)?);
        }
        let Some(next) = page.next_cursor else {
            return Ok(reaped);
        };
        after = Some(next);
    }
}

pub(crate) fn is_attempt_lease(key: &BlobKey) -> bool {
    key.as_str().starts_with(LEASE_PREFIX)
}
