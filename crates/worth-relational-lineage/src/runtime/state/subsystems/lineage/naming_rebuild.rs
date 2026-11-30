//! Lineage holder bindings and reconstruction inputs.

use std::collections::BTreeMap;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::lineage::data::events::{
    LineageEventKind, LineageEventRecord, LineageSubject,
};
use crate::contracts::lineage::data::graph::LineageNode;
use crate::contracts::lineage::data::naming::{PersistentNameHolder, PersistentNameIdentity};

use super::naming_basis::{AuthoritativeLineageBasis, NamingBasisUnavailable};
use super::LineageState;
use crate::lineage::tiered::CowMap;

impl LineageState {
    pub fn record_relation_lineage(&mut self, relation_id: RelationId, lineage_id: LineageId) {
        self.relation_lineages.insert(relation_id, lineage_id);
        self.relation_lineage_holders
            .insert(lineage_id, relation_id);
    }

    pub(crate) fn relation_lineage(&self, relation_id: RelationId) -> Option<LineageId> {
        if let Some(&lineage) = self.relation_lineages.get(&relation_id) {
            return Some(lineage);
        }
        let scope = crate::lineage::tiered::NamingReadScope::new();
        let holder = PersistentNameHolder::Relation(relation_id);
        let mut historical = None;
        for slot in self.name_indexes.by_branch.values() {
            let super::name_indexes::BranchNameIndex::Current(index) = slot else {
                continue;
            };
            if let Some(lineage) = index.live_lineage_in(&holder, &scope) {
                return Some(lineage);
            }
            if historical.is_none() {
                historical = index.latest_holder_lineage_in(
                    crate::lineage::index::LineageHolder::Relation(relation_id),
                    &scope,
                );
            }
        }
        historical
    }

    pub(crate) fn relation_lineages_snapshot(&self) -> Vec<(RelationId, LineageId)> {
        self.relation_lineages
            .iter()
            .map(|(&r, &l)| (r, l))
            .collect()
    }

    pub fn record_fork_ancestry_metadata(
        &mut self,
        target: BranchId,
        source: BranchId,
        fork_commit_id: CommitId,
    ) {
        let replaced = self.branch_forks.get(&target).cloned();
        self.branch_forks
            .insert(target.clone(), (source.clone(), fork_commit_id));
        if let Some((old_source, old_cutoff)) = replaced
            && let Some(by_cutoff) = self.fork_children.get_mut(&old_source)
        {
            if let Some(children) = by_cutoff.get_mut(&old_cutoff) {
                children.remove(&target);
                if children.is_empty() {
                    by_cutoff.remove(&old_cutoff);
                }
            }
            if by_cutoff.is_empty() {
                self.fork_children.remove(&old_source);
            }
        }
        self.fork_children
            .get_or_default(&source)
            .get_or_default(&fork_commit_id)
            .insert(target);
    }

    pub(crate) fn holder_and_name_for_lineage(
        &self,
        branch_id: &BranchId,
        lineage_id: LineageId,
    ) -> Result<Option<(PersistentNameHolder, PersistentNameIdentity)>, NamingBasisUnavailable>
    {
        let scope = crate::lineage::tiered::NamingReadScope::new();
        let index = self
            .name_indexes
            .read(branch_id)
            .map_err(NamingBasisUnavailable::from)?;
        let answer = index.and_then(|index| index.holder_and_name_in(lineage_id, &scope));
        scope.settle().map_err(NamingBasisUnavailable::Storage)?;
        Ok(answer)
    }

    /// Complexity: O(N) full scan; audits and courts only.
    pub fn authoritative_branch_naming_basis(
        &self,
        branch_id: &BranchId,
    ) -> AuthoritativeLineageBasis {
        self.name_indexes
            .read(branch_id)
            .unwrap_or_else(|denial| panic!("audit of an unavailable naming basis: {denial:?}"))
            .map(|index| {
                index
                    .audit_commit_basis()
                    .unwrap_or_else(|cause| panic!("audit of a damaged naming page: {cause:?}"))
            })
            .unwrap_or_default()
    }

    /// Complexity: O(live names) full scan; returns typed error on damaged cold
    /// pages or an unavailable naming basis instead of panicking.
    pub(crate) fn branch_live_persistent_names(
        &self,
        branch_id: &BranchId,
    ) -> Result<BTreeMap<PersistentNameIdentity, PersistentNameHolder>, NamingBasisUnavailable>
    {
        self.name_indexes
            .read(branch_id)
            .map_err(NamingBasisUnavailable::from)?
            .map_or_else(
                || Ok(BTreeMap::new()),
                |index| {
                    index
                        .live_holders()
                        .map_err(NamingBasisUnavailable::Storage)
                },
            )
    }
}

/// The records of every lineage a `Create` or `Restore` binds (both named and
/// unnamed, so historical fork slicing preserves unnamed lineage bindings).
pub(super) fn named_holders(
    events: &[LineageEventRecord],
    nodes: &CowMap<LineageId, LineageNode>,
    relation_holders: &CowMap<LineageId, RelationId>,
) -> (Vec<(LineageId, EntityId)>, Vec<(LineageId, RelationId)>) {
    let mut entities = Vec::new();
    let mut relations = Vec::new();
    let bound = events.iter().filter(|event| {
        matches!(
            event.kind(),
            LineageEventKind::Create | LineageEventKind::Restore
        )
    });
    for event in bound {
        for &lineage in event.targets() {
            match event.subject() {
                LineageSubject::Entity => {
                    if let Some(node) = nodes.get(&lineage) {
                        entities.push((lineage, node.entity_id()));
                    }
                }
                LineageSubject::Relation => {
                    if let Some(relation) = relation_holders.get(&lineage) {
                        relations.push((lineage, *relation));
                    }
                }
            }
        }
    }
    (entities, relations)
}
