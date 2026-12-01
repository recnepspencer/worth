//! The final seed flush commits principals, relations, their endpoints, and
//! any entity kinds constrained by `BlockCommit` invariants first, then commits
//! remaining relation-free entity rows in bounded batches so a large seed never
//! has to form one canonical commit above the Home's commit limit.
use std::collections::BTreeSet;

use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::history::CommitId;

use super::{
    commit_bootstrap_rows, WorthQueryPrimaryGraphBootstrap,
    WorthQueryPrimaryGraphInstallationDenial,
};
use crate::domain_computation::primary_graph::application_query::managed_index::SelectedSources;

/// Entity rows per detached seed commit. An ordinary row costs a few KiB of
/// canonical commit (ten thousand accounts formed one 45 MB commit), so a
/// thousand rows stays well below the Home's 32 MiB canonical commit limit.
pub(super) const DETACHED_ENTITY_ROWS_PER_COMMIT: usize = 1_000;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphBootstrap<Schema> {
    /// Commits all pending bootstrap rows. When more than
    /// [`DETACHED_ENTITY_ROWS_PER_COMMIT`] relation-free, invariant-unconstrained
    /// entity rows are pending, commits principals, anchored entities, and
    /// relations first and then commits the detached entities in bounded
    /// batches. Every split commit receives a fresh Source initialization grant
    /// when `selected_sources` is present.
    pub(super) fn commit_final_seed_batches(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected_sources: Option<&SelectedSources>,
    ) -> Result<CommitId, WorthQueryPrimaryGraphInstallationDenial> {
        if self.rows.is_empty()
            && self.typed_rows.entity_rows.is_empty()
            && self.typed_rows.relation_rows.is_empty()
        {
            return Ok(self
                .last_seed_commit_id
                .expect("a principal seed batch was committed"));
        }
        if self.typed_rows.entity_rows.len() <= DETACHED_ENTITY_ROWS_PER_COMMIT {
            return self.commit_all_pending_rows(execution, selected_sources);
        }
        let endpoints = self
            .typed_rows
            .relation_rows
            .iter()
            .flat_map(|row| {
                [
                    (row.from_kind, row.from_key.as_str()),
                    (row.to_kind, row.to_key.as_str()),
                ]
            })
            .collect::<BTreeSet<_>>();
        let detached_count = self
            .typed_rows
            .entity_rows
            .iter()
            .filter(|row| {
                !self.invariant_anchored_entity_kinds.contains(&row.kind)
                    && !endpoints.contains(&(row.kind, row.key.as_str()))
            })
            .count();
        if detached_count <= DETACHED_ENTITY_ROWS_PER_COMMIT {
            drop(endpoints);
            return self.commit_all_pending_rows(execution, selected_sources);
        }
        let invariant_kinds = &self.invariant_anchored_entity_kinds;
        let (anchored, mut detached): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.typed_rows.entity_rows)
                .into_iter()
                .partition(|row| {
                    invariant_kinds.contains(&row.kind)
                        || endpoints.contains(&(row.kind, row.key.as_str()))
                });
        drop(endpoints);
        if !self.rows.is_empty()
            || !anchored.is_empty()
            || !self.typed_rows.relation_rows.is_empty()
        {
            let principal_count = self.rows.len();
            let entity_count = anchored.len();
            let relation_count = self.typed_rows.relation_rows.len();
            let initialization =
                selected_sources.map(|selected| self.source_initialization_for(selected));
            let commit_id = commit_bootstrap_rows(
                execution,
                &self.graph,
                initialization,
                self.committed_principal_count,
                std::mem::take(&mut self.rows),
                anchored,
                std::mem::take(&mut self.typed_rows.relation_rows),
                self.seed_admission_time,
            )?;
            self.committed_principal_count += principal_count;
            self.committed_entity_count += entity_count;
            self.committed_relation_count += relation_count;
            self.last_seed_commit_id = Some(commit_id);
        }
        while !detached.is_empty() {
            let rest = if detached.len() > DETACHED_ENTITY_ROWS_PER_COMMIT {
                detached.split_off(DETACHED_ENTITY_ROWS_PER_COMMIT)
            } else {
                Vec::new()
            };
            let chunk = std::mem::replace(&mut detached, rest);
            let rows = chunk.len();
            let initialization =
                selected_sources.map(|selected| self.source_initialization_for(selected));
            let commit_id = commit_bootstrap_rows(
                execution,
                &self.graph,
                initialization,
                self.committed_principal_count,
                Vec::new(),
                chunk,
                Vec::new(),
                self.seed_admission_time,
            )?;
            self.committed_entity_count += rows;
            self.last_seed_commit_id = Some(commit_id);
        }
        self.typed_rows.pending_entity_keys.clear();
        Ok(self
            .last_seed_commit_id
            .expect("at least one seed batch was committed"))
    }

    fn commit_all_pending_rows(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected_sources: Option<&SelectedSources>,
    ) -> Result<CommitId, WorthQueryPrimaryGraphInstallationDenial> {
        let principal_count = self.rows.len();
        let entity_count = self.typed_rows.entity_rows.len();
        let relation_count = self.typed_rows.relation_rows.len();
        let initialization =
            selected_sources.map(|selected| self.source_initialization_for(selected));
        let commit_id = commit_bootstrap_rows(
            execution,
            &self.graph,
            initialization,
            self.committed_principal_count,
            std::mem::take(&mut self.rows),
            std::mem::take(&mut self.typed_rows.entity_rows),
            std::mem::take(&mut self.typed_rows.relation_rows),
            self.seed_admission_time,
        )?;
        self.committed_principal_count += principal_count;
        self.committed_entity_count += entity_count;
        self.committed_relation_count += relation_count;
        self.last_seed_commit_id = Some(commit_id);
        self.typed_rows.pending_entity_keys.clear();
        Ok(commit_id)
    }
}
