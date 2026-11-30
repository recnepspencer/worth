//! The whole merge of two heads, decided before anything is written.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::{ProductBranchObservation, RetainedCommitRange};

use super::change::WorthQuerySemanticChange;
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::correspondence::{Correspondence, KeyLookup, KeyedHead};
use super::entities::{EntityMerge, EntitySides};
use super::entity_draft::EntityDraft;
use super::intents::MergeIntents;
use super::policies::InstalledMergePolicies;
use super::records::{CommitRecords, EntityState, HistoricalRecords};
use super::regions::{touched_by_commit, MergeRegions, TouchedRecords};
use super::relation_draft::draft_relations;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;

/// What an entity is after the merge, where that is not what it was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fate {
    Created,
    Deleted,
}

/// The merged records, as changes to the target's, and what could not be decided.
pub(super) struct MergeDraft {
    pub(super) intents: MergeIntents,
    pub(super) changes: Vec<WorthQuerySemanticChange>,
    pub(super) conflicts: Vec<WorthQueryMergeConflict>,
    /// Records of either side the draft read.
    pub(super) touched: usize,
    /// No commit the source adds changed a record.
    pub(super) source_unchanged: bool,
    /// Every record a merged reference names, and what losing it is about.
    pub(super) references: Vec<(Subject, EntityId)>,
}

/// Everything a draft reads.
pub(super) struct DraftBasis<'a> {
    pub(super) graph: &'a WorthQueryPrimaryGraphIntegrationHandle,
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
    pub(super) policies: &'a InstalledMergePolicies,
    pub(super) regions: &'a MergeRegions,
    pub(super) target: &'a ProductBranchObservation,
    pub(super) source: &'a ProductBranchObservation,
}

/// The heads and bases as records.
pub(super) struct OpenedSides<'a> {
    pub(super) target: CommitRecords<'a>,
    pub(super) source: CommitRecords<'a>,
    pub(super) bases: Vec<Rc<CommitRecords<'a>>>,
    pub(super) correspondence: Correspondence,
}

impl OpenedSides<'_> {
    /// Whether the merged records hold this one.
    pub(super) fn survives(
        &self,
        fates: &BTreeMap<EntityId, Fate>,
        id: EntityId,
    ) -> Result<bool, Denial> {
        Ok(match fates.get(&id) {
            Some(Fate::Created) => true,
            Some(Fate::Deleted) => false,
            None => self.target.entity(id)?.is_some(),
        })
    }

    /// A record as the target names it, wherever it is still held.
    pub(super) fn any_entity(&self, id: EntityId) -> Result<Option<EntityState>, Denial> {
        let in_source = self.correspondence.in_source(id);
        for (records, id) in [(&self.target, id), (&self.source, in_source)] {
            if let Some(held) = records.entity(id)? {
                return Ok(Some(held));
            }
        }
        for base in &self.bases {
            for id in [id, in_source] {
                if let Some(held) = base.entity(id)? {
                    return Ok(Some(held));
                }
            }
        }
        Ok(None)
    }
}

/// Every record the touched ones are or name, on either head.
fn named_records(
    target: &CommitRecords<'_>,
    source: &CommitRecords<'_>,
    touched: &TouchedRecords,
) -> Result<BTreeSet<EntityId>, Denial> {
    let mut named = touched.entities.clone();
    for records in [target, source] {
        for id in &touched.entities {
            if let Some(held) = records.entity(*id)? {
                named.extend(held.references().map(|(_, id)| id));
            }
        }
        for id in &touched.relations {
            if let Some(held) = records.relation(*id)? {
                named.extend([held.from, held.to]);
            }
        }
    }
    Ok(named)
}

impl<'a> DraftBasis<'a> {
    /// Complexity: O(records either side touched since the bases).
    pub(super) fn draft(&self) -> Result<MergeDraft, Denial> {
        let history = HistoricalRecords::new(self.runtime, self.execution);
        let (target_touches, source_touches) = (
            self.touches(MergeRegions::target)?,
            self.touches(MergeRegions::source)?,
        );
        let mut touched = TouchedRecords::default();
        for commit in target_touches.iter().chain(&source_touches).flatten() {
            touched.extend(commit);
        }
        let sides = self.open(&history, &touched, (&target_touches, &source_touches))?;
        let merge = EntityMerge {
            policies: self.policies,
            history: &history,
            regions: self.regions,
            target_touches: &target_touches,
            source_touches: &source_touches,
        };
        let mut draft = MergeDraft {
            intents: MergeIntents::default(),
            changes: Vec::new(),
            conflicts: Vec::new(),
            touched: touched.len(),
            source_unchanged: source_touches
                .iter()
                .flatten()
                .all(|commit| commit.len() == 0),
            references: Vec::new(),
        };
        let mut fates = BTreeMap::new();
        for target_id in self.subjects(&sides, &touched) {
            let entity = self.sides_of(&sides, target_id)?;
            let mut drafting = EntityDraft {
                basis: self,
                draft: &mut draft,
                fates: &mut fates,
            };
            if sides.correspondence.is_ambiguous(target_id) {
                drafting.ambiguous(&entity);
                continue;
            }
            let outcome = merge.reconcile(&entity)?;
            drafting.apply(entity, outcome)?;
        }
        for (subject, id) in std::mem::take(&mut draft.references) {
            if !sides.survives(&fates, id)? {
                let retired = WorthQueryMergeConflict::new(subject, Kind::EndpointRetired);
                draft.conflicts.push(retired);
            }
        }
        draft_relations(self, &mut draft, &sides, &fates, &touched)?;
        Ok(draft)
    }

    fn touches(
        &self,
        side: impl Fn(&MergeRegions, usize) -> &RetainedCommitRange,
    ) -> Result<Vec<Vec<TouchedRecords>>, Denial> {
        (0..self.regions.bases().len())
            .map(|base| {
                let range = side(self.regions, base);
                touched_by_commit(self.execution, self.runtime, self.layout, range)
            })
            .collect()
    }

    fn ranges<'t>(
        &'t self,
        side: impl Fn(&MergeRegions, usize) -> &RetainedCommitRange,
        touches: &'t [Vec<TouchedRecords>],
    ) -> Vec<(&'t RetainedCommitRange, &'t [TouchedRecords])> {
        let of_base = |(base, touches): (usize, &'t Vec<TouchedRecords>)| {
            (side(self.regions, base), touches.as_slice())
        };
        touches.iter().enumerate().map(of_base).collect()
    }

    fn open(
        &self,
        history: &HistoricalRecords<'a>,
        touched: &TouchedRecords,
        (target_touches, source_touches): (&[Vec<TouchedRecords>], &[Vec<TouchedRecords>]),
    ) -> Result<OpenedSides<'a>, Denial> {
        let (target_basis, source_basis) = (
            self.target.basis().relational_basis(),
            self.source.basis().relational_basis(),
        );
        let target = CommitRecords::open(self.runtime, self.execution, target_basis)?;
        let source = CommitRecords::open(self.runtime, self.execution, source_basis)?;
        let bases: Vec<_> = self
            .regions
            .bases()
            .map(|base| history.at(base))
            .collect::<Result<_, _>>()?;
        let lookup = KeyLookup {
            graph: self.graph,
            runtime: self.runtime,
            execution: self.execution,
            layout: self.layout,
        };
        let named = named_records(&target, &source, touched)?;
        let (keyed_target, keyed_source) = (
            KeyedHead {
                records: &target,
                basis: target_basis,
                history,
                ranges: self.ranges(MergeRegions::target, target_touches),
            },
            KeyedHead {
                records: &source,
                basis: source_basis,
                history,
                ranges: self.ranges(MergeRegions::source, source_touches),
            },
        );
        let correspondence = lookup.correspond(&keyed_target, &keyed_source, &bases, &named)?;
        Ok(OpenedSides {
            target,
            source,
            bases,
            correspondence,
        })
    }

    /// Every touched record once, by the target's name for it.
    fn subjects(&self, sides: &OpenedSides<'_>, touched: &TouchedRecords) -> BTreeSet<EntityId> {
        let named = |id: &EntityId| sides.correspondence.in_target(*id);
        touched.entities.iter().map(named).collect()
    }

    fn sides_of(
        &self,
        sides: &OpenedSides<'_>,
        target_id: EntityId,
    ) -> Result<EntitySides, Denial> {
        let correspondence = &sides.correspondence;
        let source_id = correspondence.in_source(target_id);
        let in_target = |state: EntityState| state.renaming(|id| correspondence.in_target(id));
        let bases = sides
            .bases
            .iter()
            .map(|base| {
                let held = match base.entity(target_id)? {
                    None if source_id != target_id => base.entity(source_id)?,
                    held => held,
                };
                Ok(held.map(in_target))
            })
            .collect::<Result<_, Denial>>()?;
        Ok(EntitySides {
            target_id,
            source_id,
            target: sides.target.entity(target_id)?,
            source: sides.source.entity(source_id)?.map(in_target),
            bases,
        })
    }
}
