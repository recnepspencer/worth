//! The installed Home custody and the two origins of staged blob authority.

use std::sync::Arc;
use worth_foundational::facade::HomeIncarnation;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_runtime_world::facade::{AttemptBlobMedia, AttemptBlobStaging};

use super::WorthQueryPrimaryGraphApplicationRuntimeInner;
use crate::basis::WorthQueryProductBranch;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

pub(crate) enum BlobAuthor<S> {
    Action(WorthQueryAuthenticatedExternalPrincipal<S>),
    Producer(&'static str),
}

type BranchBlobAuthorization<S> = dyn Fn(
        &WorthQueryAuthenticatedExternalPrincipal<S>,
        &WorthQueryRequestScope,
        WorthQueryProductBranch,
        &WorthQueryAdvancementPhase<'_>,
    ) -> bool
    + Send
    + Sync;

pub(super) struct HomeBlobAuthoring<S> {
    pub(super) media: Arc<dyn AttemptBlobMedia>,
    pub(super) incarnation: HomeIncarnation,
    pub(super) quota: u64,
    pub(super) authorize: Box<BranchBlobAuthorization<S>>,
}

impl<S> WorthQueryPrimaryGraphApplicationRuntimeInner<S> {
    pub fn install_blob_authoring(
        &self,
        media: Arc<dyn AttemptBlobMedia>,
        incarnation: HomeIncarnation,
        quota: u64,
        authorize: Box<BranchBlobAuthorization<S>>,
    ) {
        assert!(self
            .blob_authoring
            .set(HomeBlobAuthoring {
                media,
                incarnation,
                quota,
                authorize
            })
            .is_ok());
    }

    pub(crate) fn producer_blob_staging(
        &self,
        identity: &'static str,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        request: &WorthQueryRequestScope,
    ) -> Option<AttemptBlobStaging> {
        self.attempt_blob_staging(BlobAuthor::Producer(identity), phase, branch, request)
    }

    pub(crate) fn attempt_blob_staging(
        &self,
        author: BlobAuthor<S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        request: &WorthQueryRequestScope,
    ) -> Option<AttemptBlobStaging> {
        let custody = self.blob_authoring.get()?;
        let world = self.global_principals.get()?.world.upgrade()?;
        let mut digest = worth_foundational::Sha256Digest::default();
        let is_producer = matches!(author, BlobAuthor::Producer(_));
        match author {
            BlobAuthor::Action(principal) => {
                if principal.confinement().is_some()
                    || !(custody.authorize)(&principal, request, branch, phase)
                {
                    return None;
                }
                let identity = principal.identity();
                for part in [identity.issuer().as_bytes(), identity.subject().as_bytes()] {
                    digest.update(&(part.len() as u64).to_le_bytes());
                    digest.update(part);
                }
            }
            BlobAuthor::Producer(identity) => {
                digest.update(b"worth.blob.producer.v1");
                digest.update(identity.as_bytes());
            }
        }
        Some(AttemptBlobStaging::new(
            world,
            Arc::clone(&custody.media),
            custody.incarnation,
            digest.finish(),
            custody.quota,
            request.clock().sampler().monotonic(),
            is_producer,
        ))
    }
}
