use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedExtentCopyRecipe, PersistedPhysicalRecoveryProjection,
};

use super::super::{selected_segment_rewrite::damaged, RecordPublicationDirector};
use super::obligation::CopyDestination;
use crate::physical_runtime::{
    durability::RetiredArtifact, record_serving::RecordAppendError,
    recovery::replay_wal::RedoMember,
};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime::record_serving::publication::director) fn admit_recovered_copy(
        &self,
        member: &RedoMember,
        projection: &PersistedPhysicalRecoveryProjection,
        recipe: PersistedExtentCopyRecipe,
        base: &DurablePhysicalRootManifest,
    ) -> Result<(), RecordAppendError> {
        let intent = recipe.intent();
        let lsn = member.binding.member().lsn_range().start().get();
        let successor = base.generation().checked_add(1).ok_or_else(damaged)?;
        if member.binding.group().member_count().get() != 1
            || projection.source_root_generation() != base.generation()
            || self.current_extent_source(base, intent.source().record())? != intent.source()
        {
            return Err(damaged());
        }
        let slot = self
            .copy_obligation
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut state = slot
            .as_ref()
            .ok_or_else(damaged)?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.intent != Some((intent, recipe.intent_lsn(), recipe.intent_digest()))
            || state.publication_lsn != Some(lsn)
            || state.published_root.is_some()
        {
            return Err(damaged());
        }
        let reservation = state.reservation.clone();
        let mut destination = reservation.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*destination, CopyDestination::PendingPublication) {
            return Err(damaged());
        }
        self.verify_recovered_copy_destination(recipe)?;
        *destination = CopyDestination::Published;
        state.published_root = Some(successor);
        let source = intent.source();
        self.root_owner.restore_displaced(
            base.generation(),
            RetiredArtifact::Extent {
                extent: source.extent().get(),
                generation: source.extent_generation(),
                range: source.arena_range(),
            },
            source.arena_range().length(),
        );
        state.physical_growth.take();
        Ok(())
    }
}
