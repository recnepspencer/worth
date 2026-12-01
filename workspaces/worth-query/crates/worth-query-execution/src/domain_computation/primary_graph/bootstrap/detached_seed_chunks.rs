//! The final seed flush commits entity rows that no pending relation reaches in
//! bounded batches ahead of the rest, so a large seed never has to form one
//! canonical commit above the Home's commit limit. Relations and the entities
//! they connect stay together in the final batch, as an explicit
//! `commit_seed_batch` requires.
use std::collections::BTreeSet;

use worth_query_installation::facade::ApplicationSchema;

use super::{
    commit_bootstrap_rows, WorthQueryPrimaryGraphBootstrap,
    WorthQueryPrimaryGraphInstallationDenial,
};

/// Entity rows per leading seed commit. An ordinary row costs a few KiB of
/// canonical commit (ten thousand accounts formed one 45 MB commit), so a
/// thousand rows stays well below the Home's 32 MiB canonical commit limit.
pub(super) const DETACHED_ENTITY_ROWS_PER_COMMIT: usize = 1_000;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphBootstrap<Schema> {
    /// Commits full chunks of relation-free entity rows and leaves the last
    /// partial chunk, principals, relations and their endpoints pending. The
    /// first chunk takes the Source initialization, as the first explicit seed
    /// batch would.
    pub(super) fn commit_detached_entity_chunks(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        initialization: &mut Option<
            super::super::application_query::managed_index::SourceInitializationRequest,
        >,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        if self.typed_rows.entity_rows.len() <= DETACHED_ENTITY_ROWS_PER_COMMIT {
            return Ok(());
        }
        let endpoints = self
            .typed_rows
            .relation_rows
            .iter()
            .flat_map(|row| {
                [
                    (row.from_kind.clone(), row.from_key.as_str()),
                    (row.to_kind.clone(), row.to_key.as_str()),
                ]
            })
            .collect::<BTreeSet<_>>();
        let (mut detached, anchored): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.typed_rows.entity_rows)
                .into_iter()
                .partition(|row| !endpoints.contains(&(row.kind.clone(), row.key.as_str())));
        drop(endpoints);
        while detached.len() > DETACHED_ENTITY_ROWS_PER_COMMIT {
            let rest = detached.split_off(DETACHED_ENTITY_ROWS_PER_COMMIT);
            let chunk = std::mem::replace(&mut detached, rest);
            let rows = chunk.len();
            let commit_id = commit_bootstrap_rows(
                execution,
                &self.graph,
                initialization.take(),
                self.committed_principal_count,
                Vec::new(),
                chunk,
                Vec::new(),
                self.seed_admission_time,
            )?;
            self.committed_entity_count += rows;
            self.last_seed_commit_id = Some(commit_id);
        }
        detached.extend(anchored);
        self.typed_rows.entity_rows = detached;
        Ok(())
    }
}
