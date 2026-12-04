//! Authoring an archive's commits again, parents first, on branches of the
//! import.

use std::collections::BTreeMap;

use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::application_home_integration::{
    author_archived_commit, create_named_branch, create_retained_branch, home_product_branch,
    WorthQueryAdmittedArchiveSource, WorthQueryImportedRecords,
};
use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as MergeDenial;
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_query_package_archive::facade::{
    WorthQueryArchiveBranchDelta, WorthQueryArchiveCommitOrigin,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::decision::BranchOperation;
use super::super::BranchDenial;
use crate::program::InstallableProgram;
use import_mapper::{remap_identities, CarriedCommit, ParentSlots};

mod import_mapper;

/// The archive's own history as this Home holds it.
pub(super) struct ImportedHistory {
    pub(super) records: WorthQueryImportedRecords,
    pub(super) nodes: BTreeMap<WorthQueryArchiveCommitOrigin, ImportedCommit>,
    /// Every Native commit the import authored, in the order it did.
    pub(super) commits: Vec<u64>,
    _topology: Option<ExecutionMemoryReservation>,
}

#[derive(Clone)]
pub(super) struct ImportedCommit {
    pub(super) observed: ProductBranchObservation,
    /// The branch this import authored it on.
    pub(super) branch: Option<WorthQueryProductBranch>,
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Author every commit of the archive, parents first. Answers its history
    /// here and the branch that holds the source head.
    pub(super) fn author_archive(
        &self,
        delta: &WorthQueryArchiveBranchDelta<'_>,
        source: &WorthQueryAdmittedArchiveSource,
        (nodes, topology): (
            BTreeMap<WorthQueryArchiveCommitOrigin, ImportedCommit>,
            Option<ExecutionMemoryReservation>,
        ),
        (name, opened): (&str, &mut Vec<WorthQueryProductBranch>),
    ) -> Result<(ImportedHistory, WorthQueryProductBranch), BranchDenial> {
        let unknown = || BranchDenial::Merge(MergeDenial::ReviewArchiveForged);
        // Each commit binds once, after every parent it names.
        let parents = bind_carried(&nodes, delta).ok_or_else(unknown)?;
        let mut bound = Vec::with_capacity(nodes.len() + delta.commits.len());
        bound.extend(nodes.values().cloned());
        let mut history = ImportedHistory {
            records: WorthQueryImportedRecords::default(),
            nodes,
            commits: Vec::with_capacity(
                delta
                    .commits
                    .iter()
                    .map(|commit| commit.authored_bodies.len())
                    .sum(),
            ),
            _topology: topology,
        };
        let mut last = None;
        for ((index, commit), (first, second)) in delta.commits.iter().enumerate().zip(parents) {
            let mainline = bound[first].clone();
            let merged = second.map(|slot| bound[slot].clone());
            let bodies = source.bodies(index);
            // A merge is never spliced: it authors its one change itself.
            if bodies > 1 && merged.is_some() {
                return Err(unknown());
            }
            let (mut head, branch) = match (bodies > 0, mainline.branch) {
                (true, Some(branch)) if self.is_head(branch, &mainline.observed)? => {
                    (mainline.observed, branch)
                }
                _ => self.cut_import(&mainline.observed, name, opened)?,
            };
            for body in 0..bodies {
                // A merge inside the archive moves its branch as a merge does.
                let kind = match merged {
                    Some(_) => ReferenceMoveKind::Merge,
                    None => ReferenceMoveKind::Write,
                };
                let decided = self.decide(&head, kind, name.as_bytes())?;
                let merged = merged.as_ref().map(|merged| &merged.observed);
                let authored = author_archived_commit(
                    self.graph,
                    self.phase,
                    self.scope(),
                    (&head, merged),
                    (source, index, body),
                    &mut history.records,
                    &decided,
                )
                .map_err(BranchDenial::Merge)?;
                if let Some((commit, wakes)) = authored {
                    history.commits.push(commit.0);
                    self.after_settlement(((), wakes));
                }
                head = self.observe(branch)?;
            }
            let imported = ImportedCommit {
                observed: head,
                branch: Some(branch),
            };
            last = imported.branch;
            bound.push(imported.clone());
            history.nodes.insert(commit.origin, imported);
        }
        Ok((history, last.ok_or_else(unknown)?))
    }

    fn is_head(
        &self,
        branch: WorthQueryProductBranch,
        observed: &ProductBranchObservation,
    ) -> Result<bool, BranchDenial> {
        Ok(self.observe(branch)?.selected_commit() == observed.selected_commit())
    }

    /// Cut a branch of the import at `from`. The first has the import's name.
    fn cut_import(
        &self,
        from: &ProductBranchObservation,
        name: &str,
        opened: &mut Vec<WorthQueryProductBranch>,
    ) -> Result<(ProductBranchObservation, WorthQueryProductBranch), BranchDenial> {
        let name = match opened.len() {
            0 => name.to_owned(),
            more => format!("{name}/{more}"),
        };
        if !opened.is_empty() && self.installed(&name)?.is_some() {
            return Err(BranchDenial::BranchAlreadyExists);
        }
        let (graph, phase, execution) = (self.graph, self.phase, self.execution);
        // A head is copied as `create_branch` copies one; only history behind
        // a head is forked from what it retains.
        let holder = home_product_branch(from.lifecycle_incarnation());
        let at_head = self.is_head(holder, from)?;
        let cut = match at_head {
            true => create_named_branch(graph, phase, execution, holder, &name)?,
            false => create_retained_branch(graph, phase, execution, from, &name)?,
        };
        let branch = home_product_branch(cut);
        opened.push(branch);
        let observed = self.observe(branch)?;
        // The head moved before the branch was cut from it.
        if observed.parent_commit() != Some(from.selected_commit()) {
            return Err(BranchDenial::Moved);
        }
        Ok((observed, branch))
    }
}

/// Admit the binding table, parent plan, observations and map nodes before
/// creating any branch. A commit can name at most itself and two parents.
pub(super) fn reserve_topology(
    execution: &ExecutionRequest<'_, '_>,
    frontiers: usize,
    commits: usize,
    bodies: usize,
) -> Result<Option<ExecutionMemoryReservation>, BranchDenial> {
    use std::mem::size_of;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;

    let overflow = || {
        BranchDenial::Merge(MergeDenial::Read(
            RelationalExecutionDenialCause::MemoryOverflow,
        ))
    };
    let bindings = frontiers.checked_add(commits).ok_or_else(overflow)?;
    // The already validated closure uses only bound origins.
    let ranks = bindings;
    // Bound a sparsely populated BTreeMap node per key, including its links.
    let rank_row = 16 * size_of::<(WorthQueryArchiveCommitOrigin, u64)>();
    let observation_row = 16 * size_of::<(WorthQueryArchiveCommitOrigin, ImportedCommit)>();
    let rank_bytes = ranks.checked_mul(rank_row + 2 * size_of::<Option<usize>>());
    let observation_bytes = bindings.checked_mul(observation_row + size_of::<ImportedCommit>());
    let plan_bytes = commits
        .checked_mul(
            2 * size_of::<ParentSlots>()
                + size_of::<CarriedCommit>()
                + size_of::<WorthQueryProductBranch>(),
        )
        .and_then(|plan| plan.checked_add(bodies.checked_mul(size_of::<u64>())?));
    let bytes = rank_bytes
        .zip(observation_bytes)
        .zip(plan_bytes)
        .and_then(|((ranks, observations), plan)| {
            ranks.checked_add(observations)?.checked_add(plan)
        })
        .ok_or_else(overflow)?;
    execution
        .reserve_retained_memory(bytes as u64)
        .map_err(super::archive::archive_memory_denial)
}

/// Rank every origin the frontier and the delta name, equal origins equally,
/// and bind the delta's commits after the frontier.
fn bind_carried(
    frontier: &BTreeMap<WorthQueryArchiveCommitOrigin, ImportedCommit>,
    delta: &WorthQueryArchiveBranchDelta<'_>,
) -> Option<Vec<ParentSlots>> {
    let mut ranks = BTreeMap::new();
    let mut rank = |origin: WorthQueryArchiveCommitOrigin| {
        let next = ranks.len() as u64;
        *ranks.entry(origin).or_insert(next)
    };
    let bound: Vec<u64> = frontier.keys().map(|origin| rank(*origin)).collect();
    let carried: Vec<CarriedCommit> = (delta.commits.iter())
        .map(|commit| {
            let merged = commit.merged_source.map(&mut rank);
            (rank(commit.origin), rank(commit.mainline), merged)
        })
        .collect();
    remap_identities(ranks.len(), &bound, &carried)
}
