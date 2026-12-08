//! Retire expired staging leases before reclaiming their unreferenced extents.
use super::{
    authorize_blob_staging, object_key, remove_staging_entry, resumable, staging_namespace,
    BlobAccessDenial, SessionBlobs,
};
use crate::application_home::storage::{BlobError, BlobKey, BlobReclaimReport};
use crate::program::InstallableProgram;
use worth_query_execution::facade::application_home_integration::collect_live_blob_refs;

impl<P: InstallableProgram> SessionBlobs<'_, '_, P> {
    /// Sweep at most `budget` staging entries and pass the same bound to Store's
    /// chunk reclamation. Live uploads and attachments in publication stay held.
    pub fn reclaim_unreferenced(
        &self,
        budget: usize,
    ) -> Result<BlobReclaimReport, BlobAccessDenial> {
        authorize_blob_staging(self.session).map_err(|_| BlobAccessDenial::StageDenied)?;
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let global = self
            .session
            .home
            .global()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let staging = global.world().blob_staging();
        let store = home.relational_blob_store()?;
        if budget != 0 {
            resumable::reclaim(&store, staging, self.wall_now()?, budget)?;
        }
        let now = home.clock().sampler().monotonic();
        for _ in 0..budget.min(staging.staging_count()?) {
            if let Some(expired) = staging.next_expired(now)? {
                remove_staging_entry(&store, &expired)?;
                expired.deleted();
            }
        }
        if budget != 0
            && let Some(collection) = global.begin_blob_collection()?
        {
            let scope = self.session.fresh_scope();
            let live = self
                .session
                .with_funded_advancement(&scope, |phase| {
                    let graph = self.session.home.graph_runtime();
                    let execution = phase
                        .checked_execution_request_for(graph.product_runtime())
                        .map_err(|_| BlobAccessDenial::StagedBlobUnavailable)?;
                    collect_live_blob_refs(graph, &execution, &collection, budget)
                        .map_err(BlobAccessDenial::from)
                })
                .map_err(|_| BlobAccessDenial::StagedBlobUnavailable)??;
            let ns = staging_namespace();
            let after = collection.resume_after().as_ref().map(object_key);
            let page = store.list_prefix(&ns, "", after.as_ref(), budget)?;
            let objects = page
                .items
                .iter()
                .filter(|head| {
                    !resumable::is_resumable(&head.key)
                        && !crate::application_home::blob_authoring::is_attempt_lease(&head.key)
                })
                .map(|head| object_coordinate(&head.key))
                .collect::<Result<Vec<_>, _>>()?;
            let next = page
                .next_cursor
                .as_ref()
                .filter(|key| {
                    !resumable::is_resumable(key)
                        && !crate::application_home::blob_authoring::is_attempt_lease(key)
                })
                .map(object_coordinate)
                .transpose()?;
            collection.retire_unreferenced(&live, objects, next, |object| {
                store.delete(&ns, &object_key(&object)).map(|_| ())
            })?;
        }
        Ok(store.reclaim_unreferenced(budget)?)
    }
}

fn object_coordinate(key: &BlobKey) -> Result<[u8; 32], BlobError> {
    let (pairs, remainder) = key.as_str().as_bytes().as_chunks::<2>();
    if !remainder.is_empty() || pairs.len() != 32 {
        return Err(BlobError::StorageUnavailable);
    }
    let mut object = [0; 32];
    for (byte, pair) in object.iter_mut().zip(pairs) {
        let high = char::from(pair[0])
            .to_digit(16)
            .ok_or(BlobError::StorageUnavailable)?;
        let low = char::from(pair[1])
            .to_digit(16)
            .ok_or(BlobError::StorageUnavailable)?;
        *byte = (high * 16 + low) as u8;
    }
    Ok(object)
}
