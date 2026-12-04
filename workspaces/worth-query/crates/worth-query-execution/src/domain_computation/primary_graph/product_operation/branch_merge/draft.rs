//! Everything a merge or a patch changes, decided before anything is written.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use worth_execution::ExecutionRequest;
use worth_merge_algebra::custody_gate::{check_aftermath_rewind, check_effect_rewind};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::lineage::{CommitNamingPlan, LineageRecordTarget};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::{PatchDirection, ProductBranchObservation, RetainedCommitRange};

use super::change::WorthQuerySemanticChange;
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::correspondence::{Correspondence, KeyLookup, KeyedHead};
use super::derived_touches::{DerivedTouches, FreshFamilies, WorthQueryDerivedOutput};
use super::disclosure::Projection;
use super::emergency_elevation::{refuse_transfer, ElevationKinds};
use super::entities::EntityMerge;
use super::entity_draft::EntityDraft;
use super::intents::{Birth, MergeIntents};
use super::naming::{NamingDraft, RecordChoice};
use super::opened_sides::OpenedSides;
use super::owned_restorations::OwnedRestorations;
use super::patch_edge::PatchEdge;
use super::policies::InstalledMergePolicies;
use super::records::{CommitRecords, HistoricalRecords};
use super::regions::{CommitTouches, MergeRegions, TouchReader, TouchedRecords};
use super::relation_draft::draft_relations;
use super::removals::{SharedBirths, SideHistory};
use super::resolution::WorthQueryMergeResolutions;
use super::review::WorthQueryMergeReview;
use super::workflows::draft_workflows;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;

/// What an entity is after the merge, where that is not what it was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fate {
    /// Under the identity it has on another branch.
    Created,
    /// Under an identity of its own.
    Restored,
    Deleted,
}

/// The merged records, as changes to the target's, and what could not be decided.
pub(super) struct MergeDraft {
    pub(super) intents: MergeIntents,
    pub(super) naming: Option<CommitNamingPlan>,
    pub(super) changes: Vec<WorthQuerySemanticChange>,
    pub(super) conflicts: Vec<WorthQueryMergeConflict>,
    /// Records of either side the draft read.
    pub(super) touched: usize,
    /// No commit the source adds changed a record.
    pub(super) source_unchanged: bool,
    /// What either side's producers derived. None of it is merged.
    pub(super) derived: BTreeSet<WorthQueryDerivedOutput>,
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
    pub(super) shown: &'a Projection,
    pub(super) elevation: &'a ElevationKinds,
    pub(super) fresh: &'a FreshFamilies,
    /// What a caller shown the whole merge may merge by.
    pub(super) review: Option<WorthQueryMergeReview>,
    pub(super) regions: &'a MergeRegions,
    pub(super) target: &'a ProductBranchObservation,
    /// The merged head, or the commit the patch is of.
    pub(super) source: &'a ProductBranchObservation,
    pub(super) patch: Option<PatchEdge<'a>>,
    /// The sides chosen for fields the merge cannot decide.
    pub(super) resolutions: &'a WorthQueryMergeResolutions,
}

/// What each part of a draft's history touched.
struct Touched {
    target: TouchedRecords,
    source: TouchedRecords,
    patched: TouchedRecords,
}

impl Touched {
    fn sides(&self) -> [&TouchedRecords; 3] {
        [&self.target, &self.source, &self.patched]
    }

    fn derived(&self) -> BTreeSet<WorthQueryDerivedOutput> {
        let outputs = self.sides().map(|side| side.derived.outputs().cloned());
        outputs.into_iter().flatten().collect()
    }

    fn refuse_authored_output(&self) -> Result<(), Denial> {
        let authored = |one: &&TouchedRecords| {
            let mut sides = self.sides().into_iter();
            sides.any(|side| one.derived.were_authored(side))
        };
        match self.sides().iter().any(authored) {
            true => Err(Denial::DerivedOutputAuthored),
            false => Ok(()),
        }
    }
}

impl<'a> DraftBasis<'a> {
    /// Complexity: O(records either side touched since the bases).
    pub(super) fn draft(&self) -> Result<MergeDraft, Denial> {
        let history =
            HistoricalRecords::new(self.runtime, self.execution, self.shown, self.elevation);
        let mut touches = CommitTouches::default();
        let touched = self.touched(&mut touches)?;
        if let Some(edge) = &self.patch {
            let reverting = matches!(edge.direction, PatchDirection::Compensate);
            super::custody::refused(check_aftermath_rewind(
                reverting,
                touched.patched.holds_committed_aftermath,
            ))?;
            let sent = touched.patched.sends_external_effect;
            super::custody::refused(check_effect_rewind(reverting, sent))?;
        }
        // A patch changes what its edge touched. A merge changes what either
        // side did.
        let mut subjects = touched.patched.clone();
        if self.patch.is_none() {
            subjects.extend(&touched.target);
            subjects.extend(&touched.source);
        }
        let incoming = if self.patch.is_some() {
            &touched.patched
        } else {
            &touched.source
        };
        let naming = NamingDraft::decide(self, &touched.target, incoming, &mut subjects)?;
        let sides = self.open(&history, &touches, &subjects, touched.patched.clone())?;
        let owned = OwnedRestorations::select(self, &sides, &subjects, &naming)?;
        let merge = EntityMerge {
            policies: self.policies,
            fields: super::field_merge::FieldMerge {
                history: &history,
                regions: self.regions,
                touches: &touches,
                patch: self.patch,
            },
        };
        let mut draft = MergeDraft {
            intents: MergeIntents::default(),
            naming: None,
            changes: Vec::new(),
            conflicts: Vec::new(),
            touched: subjects.len() + naming.group_changes.len(),
            source_unchanged: touched.source.len() == 0 && !naming.has_source_groups,
            derived: BTreeSet::new(),
            references: Vec::new(),
        };
        let mut fates = BTreeMap::new();
        for target_id in sides.subjects(&subjects) {
            let named = LineageRecordTarget::Entity(target_id);
            let mut entity = sides.entity_sides(target_id, naming.holds_shared_birth(named))?;
            let mut drafting = EntityDraft {
                basis: self,
                draft: &mut draft,
                fates: &mut fates,
                merge: &merge,
            };
            match naming.choice(named) {
                Some(RecordChoice::Target) => continue,
                Some(RecordChoice::Source) => {
                    if naming.restores(named) {
                        entity.birth = Birth::Fresh;
                    }
                    drafting.keep_source_lineage(entity)?;
                    continue;
                }
                None => {}
            }
            if sides.correspondence.is_ambiguous(target_id) {
                drafting.ambiguous(&entity);
                continue;
            }
            if let Some(side) = owned.parents.get(&target_id) {
                drafting.restore_parent(entity, *side)?;
                continue;
            }
            let outcome = merge.reconcile(&entity)?;
            drafting.apply(entity, outcome)?;
        }
        let fresh = (self.fresh, (&sides, &fates));
        draft.derived = fresh
            .0
            .keyed(self.layout, fresh.1, touched.derived().into_iter())?;
        let mut relations = self.relations(&touched, &fates);
        relations
            .relations
            .extend(subjects.relations.iter().copied());
        draft_relations(
            self,
            &mut draft,
            &sides,
            &fates,
            (&relations, &naming, &owned),
            &merge.fields,
        )?;
        for (subject, id) in std::mem::take(&mut draft.references) {
            // A record no shown commit holds is of a kind that is not shown.
            let hidden = !self.shown.is_whole() && sides.any_entity(id)?.is_none();
            if !hidden && !sides.named_by_value(&fates, id)? {
                let retired = WorthQueryMergeConflict::new(subject, Kind::EndpointRetired);
                draft.conflicts.push(retired);
            }
        }
        draft.naming = naming.finish(
            self,
            &draft.intents,
            &mut draft.conflicts,
            &mut draft.changes,
        )?;
        draft_workflows(self, &mut draft, &sides, &fates, &subjects)?;
        if !self.shown.is_whole() {
            super::canonical_order::sort(&mut draft.changes, &mut draft.conflicts);
        }
        Ok(draft)
    }

    fn touched(&self, touches: &mut CommitTouches) -> Result<Touched, Denial> {
        let reader = TouchReader {
            runtime: self.runtime,
            execution: self.execution,
            layout: self.layout,
            shown: self.shown,
            elevation: self.elevation,
            guard_transfer: self.shown.is_whole() && self.patch.is_none(),
            derived: DerivedTouches::SetAside(self.fresh),
        };
        let mut read = |ranges: &[RetainedCommitRange]| {
            let mut whole = TouchedRecords::default();
            for range in ranges {
                whole.extend(&touches.read(reader, range)?);
            }
            Ok::<_, Denial>(whole)
        };
        let source = read(self.regions.source_ranges())?;
        if reader.guard_transfer {
            refuse_transfer(source.emergency_elevation)?;
        }
        let target = read(self.regions.target_ranges())?;
        let patched = match &self.patch {
            Some(edge) => read(std::slice::from_ref(edge.range()))?,
            None => TouchedRecords::default(),
        };
        let touched = Touched {
            target,
            source,
            patched,
        };
        touched.refuse_authored_output()?;
        Ok(touched)
    }

    /// Every relation the draft has to look at: what it changes, and what could
    /// race that or lose an end to it.
    fn relations(&self, touched: &Touched, fates: &BTreeMap<EntityId, Fate>) -> TouchedRecords {
        let mut relations = touched.patched.clone();
        let deletes = fates.values().any(|fate| *fate == Fate::Deleted);
        if self.patch.is_none() || deletes || !relations.relations.is_empty() {
            relations.extend(&touched.target);
            relations.extend(&touched.source);
        }
        relations
    }

    fn open<'s>(
        &self,
        history: &'s HistoricalRecords<'a>,
        touches: &'s CommitTouches,
        subjects: &TouchedRecords,
        patched: TouchedRecords,
    ) -> Result<OpenedSides<'s, 'a>, Denial>
    where
        'a: 's,
    {
        let (target_basis, source_basis) = (
            self.target.basis().relational_basis(),
            self.source.basis().relational_basis(),
        );
        let open = |basis| {
            CommitRecords::open(
                self.runtime,
                self.execution,
                self.shown,
                self.elevation,
                basis,
            )
        };
        let (target, head) = (open(target_basis)?, Rc::new(open(source_basis)?));
        let merge_bases: Vec<_> = self
            .regions
            .bases()
            .map(|base| history.at(base))
            .collect::<Result<_, _>>()?;
        let (source, bases) = match &self.patch {
            Some(edge) => (history.at(edge.after())?, vec![history.at(edge.before())?]),
            None => (Rc::clone(&head), merge_bases.clone()),
        };
        let since = |ranges| SideHistory {
            history,
            ranges,
            touches,
        };
        let (target_history, source_history) = (
            since(self.regions.target_ranges()),
            since(self.regions.source_ranges()),
        );
        let correspondence = self.correspond(
            (&target, target_basis, target_history),
            (&head, source_basis, source_history),
            &merge_bases,
            &named_records(&target, &head, subjects)?,
        )?;
        let shared_births = if self.patch.is_none()
            && self.shown.is_whole()
            && self.layout.declares_persistent_names()
        {
            SharedBirths::of(target_history, source_history)
        } else {
            SharedBirths::default()
        };
        Ok(OpenedSides {
            target,
            source,
            bases,
            merge_bases,
            correspondence,
            target_history,
            shared_births,
            source_history,
            patch: self.patch,
            patched,
        })
    }

    fn correspond(
        &self,
        target: CorrespondingHead<'_, 'a>,
        source: CorrespondingHead<'_, 'a>,
        bases: &[Rc<CommitRecords<'a>>],
        candidates: &BTreeSet<EntityId>,
    ) -> Result<Correspondence, Denial> {
        let lookup = KeyLookup {
            graph: self.graph,
            runtime: self.runtime,
            execution: self.execution,
            layout: self.layout,
        };
        let [target, source] = [target, source].map(|(records, basis, side)| KeyedHead {
            records,
            basis,
            side,
        });
        lookup.correspond(&target, &source, bases, candidates)
    }
}

type CorrespondingHead<'s, 'a> = (
    &'s CommitRecords<'a>,
    &'s worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    SideHistory<'s, 'a>,
);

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
