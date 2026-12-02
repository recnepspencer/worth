//! Reconcile persistent naming before reconciling the records it identifies.

mod changes;
mod components;
mod groups;
mod history;
mod postures;
mod reach;

use std::collections::{BTreeMap, BTreeSet};

use worth_merge_algebra::naming::{decide_naming, NamingVerdict};
use worth_relational::facade::lineage::{
    CommitNamingPlan, LineageRecordTarget as Record, PersistentNameKey as Key,
};
use worth_runtime_world::facade::PatchDirection;

use super::change::WorthQuerySemanticChange;
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::derived_touches::DerivedTouches;
use super::draft::DraftBasis;
use super::intents::MergeIntents;
use super::regions::TouchedRecords;
use super::resolution::WorthQueryNamingResolutionPosture as Posture;
use super::WorthQueryBranchMergeDenial as Denial;
pub(super) use changes::diff_naming;
use history::{records, Names, NamingHistory, Transition};
pub(super) use reach::expand_source_reach;

/// The record's membership in a naming conflict. A choice governs the whole
/// connected transition, including creations and retirements.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RecordChoice {
    Target,
    Source,
}

#[derive(Default)]
pub(super) struct NamingDraft {
    target: Names,
    source: Names,
    transitions: BTreeSet<Transition>,
    records: BTreeMap<Record, RecordChoice>,
    conflicts: BTreeSet<Key>,
    group_plan: CommitNamingPlan,
    pub(super) group_changes: BTreeSet<Key>,
    pub(super) has_source_groups: bool,
}

impl NamingDraft {
    pub(super) fn decide(
        basis: &DraftBasis<'_>,
        target_touched: &TouchedRecords,
        source_touched: &TouchedRecords,
        subjects: &mut TouchedRecords,
    ) -> Result<Self, Denial> {
        // The scope grant has no naming surface. Read only the records it
        // disclosed, with naming kinds excluded from authored-key pairing.
        if !basis.shown.is_whole() || !basis.layout.declares_persistent_names() {
            return Ok(Self::default());
        }
        let history = NamingHistory {
            runtime: basis.runtime,
            execution: basis.execution,
            derived: DerivedTouches::SetAside(basis.fresh),
        };
        let target_basis = basis.target.basis().relational_basis();
        let source_basis = basis.patch.map_or_else(
            || basis.source.basis().relational_basis(),
            |edge| edge.after().basis().relational_basis(),
        );
        let (mut target_transitions, mut groups) = history.deltas(basis.regions.target_ranges())?;
        let source_ranges = basis.patch.as_ref().map_or_else(
            || basis.regions.source_ranges(),
            |edge| std::slice::from_ref(edge.range()),
        );
        let (mut source_transitions, source_groups) = history.deltas(source_ranges)?;
        if basis
            .patch
            .is_some_and(|edge| edge.direction == PatchDirection::Compensate)
        {
            source_transitions.clear();
        }
        let has_source_groups = !source_groups.is_empty();
        groups.extend(source_groups);
        let candidates = records(subjects)
            .chain(
                target_transitions
                    .iter()
                    .chain(&source_transitions)
                    .flat_map(Transition::records),
            )
            .collect();
        let target = history.names(target_basis, &candidates, &BTreeSet::new())?;
        let source = history.names(source_basis, &candidates, &BTreeSet::new())?;
        let keys = target
            .births
            .keys()
            .chain(source.births.keys())
            .copied()
            .collect();
        let target = history.names(target_basis, &candidates, &keys)?;
        let source = history.names(source_basis, &candidates, &keys)?;
        let observed = match basis.patch {
            Some(edge) => vec![edge.before().basis().relational_basis()],
            None => basis
                .regions
                .bases()
                .map(|base| base.basis().relational_basis())
                .collect(),
        };
        let bases = observed
            .iter()
            .copied()
            .map(|base| history.names(base, &candidates, &keys))
            .collect::<Result<Vec<_>, _>>()?;
        target_transitions.retain(|transition| applied(&target, transition));
        source_transitions.retain(|transition| applied(&source, transition));
        let mut draft = Self {
            target,
            source,
            transitions: source_transitions,
            has_source_groups,
            ..Self::default()
        };
        draft.group_changes = groups.combine(
            basis,
            (target_basis, source_basis, &observed),
            &mut draft.group_plan,
            &mut draft.conflicts,
        )?;
        let mut disagreements = BTreeMap::new();
        draft.binding_conflicts(&bases, &mut disagreements);
        let mut unavailable = BTreeSet::new();
        for (&record, &(name, live)) in &draft.source.held {
            if !live && !draft.target.births.contains_key(&name) {
                // A published tombstone is observable even when both sides
                // lack a live record. It cannot be reconstructed as a birth
                // with no target mutation.
                disagreements.entry(name).or_default().insert(record);
                unavailable.insert(record);
            }
        }
        draft.transition_conflicts(
            &target_transitions,
            target_touched,
            source_touched,
            &mut disagreements,
        );
        let connected = components::connected_conflicts(
            disagreements,
            target_transitions.iter().chain(&draft.transitions),
        );
        draft.select(basis, subjects, connected, &unavailable);
        Ok(draft)
    }

    fn select(
        &mut self,
        basis: &DraftBasis<'_>,
        subjects: &mut TouchedRecords,
        conflicts: Vec<(Key, BTreeSet<Record>)>,
        unavailable: &BTreeSet<Record>,
    ) {
        for (key, involved) in conflicts {
            let chosen = match basis.resolutions.naming(key) {
                Some(Posture::KeepSourceLineage) if involved.is_disjoint(unavailable) => {
                    RecordChoice::Source
                }
                Some(Posture::KeepTargetLineage) => RecordChoice::Target,
                _ => {
                    self.conflicts.insert(key);
                    RecordChoice::Target
                }
            };
            for record in involved {
                self.records.insert(record, chosen);
                match record {
                    Record::Entity(id) => {
                        subjects.entities.insert(id);
                    }
                    Record::Relation(id) => {
                        subjects.relations.insert(id);
                    }
                }
            }
        }
    }

    fn binding_conflicts(&self, bases: &[Names], conflicts: &mut BTreeMap<Key, BTreeSet<Record>>) {
        let keys: BTreeSet<_> = self
            .target
            .births
            .keys()
            .chain(self.source.births.keys())
            .collect();
        for &name in keys {
            let target = self.target.binding(name);
            let source = self.source.binding(name);
            let target_changed = bases.iter().any(|base| base.binding(name) != target);
            let source_changed = bases.iter().any(|base| base.binding(name) != source);
            if decide_naming(
                target_changed,
                source_changed,
                target == source,
                false,
                false,
            ) == NamingVerdict::Conflict
            {
                let affected = conflicts.entry(name).or_default();
                affected.extend(self.target.live.get(&name).copied());
                affected.extend(self.source.live.get(&name).copied());
            }
        }
        for (&record, &(name, _)) in self.target.held.iter().chain(&self.source.held) {
            if let Some(affected) = conflicts.get_mut(&name) {
                affected.insert(record);
            }
        }
    }

    fn transition_conflicts(
        &self,
        target_transitions: &BTreeSet<Transition>,
        target_touched: &TouchedRecords,
        source_touched: &TouchedRecords,
        conflicts: &mut BTreeMap<Key, BTreeSet<Record>>,
    ) {
        let target_touched: BTreeSet<_> = records(target_touched).collect();
        let source_touched: BTreeSet<_> = records(source_touched).collect();
        for (lineage, other, touched, is_target) in [
            (target_transitions, &self.transitions, &source_touched, true),
            (
                &self.transitions,
                target_transitions,
                &target_touched,
                false,
            ),
        ] {
            let mut contested = BTreeMap::<Key, Vec<&Transition>>::new();
            for transition in other {
                for parent in &transition.parents {
                    contested.entry(parent.name).or_default().push(transition);
                }
            }
            for transition in lineage {
                for parent in &transition.parents {
                    let opposing = contested.get(&parent.name).map_or(&[][..], Vec::as_slice);
                    let same = opposing.contains(&transition);
                    let amend = touched.contains(&parent.record);
                    let verdict = decide_naming(
                        is_target || !opposing.is_empty(),
                        !is_target || !opposing.is_empty(),
                        same,
                        !is_target && amend,
                        is_target && amend,
                    );
                    if verdict == NamingVerdict::Conflict {
                        let affected = conflicts.entry(parent.name).or_default();
                        affected.extend(transition.records());
                        affected
                            .extend(opposing.iter().flat_map(|transition| transition.records()));
                    }
                }
            }
        }
    }

    pub(super) fn holds_shared_birth(&self, record: Record) -> bool {
        matches!((self.target.held.get(&record), self.source.held.get(&record)),
            (Some((target, true)), Some((source, true))) if target == source)
    }

    pub(super) fn restores(&self, record: Record) -> bool {
        matches!(self.target.held.get(&record), Some((_, false)))
    }

    pub(super) fn choice(&self, record: Record) -> Option<RecordChoice> {
        self.records.get(&record).copied()
    }

    pub(super) fn finish(
        self,
        basis: &DraftBasis<'_>,
        intents: &MergeIntents,
        conflicts: &mut Vec<WorthQueryMergeConflict>,
        changes: &mut Vec<WorthQuerySemanticChange>,
    ) -> Result<Option<CommitNamingPlan>, Denial> {
        if !self.conflicts.is_empty() {
            conflicts.extend(self.conflicts.iter().copied().map(naming_conflict));
        }
        if !conflicts.is_empty()
            || self.source.births.is_empty()
                && self.target.births.is_empty()
                && self.group_plan.groups.is_empty()
        {
            return Ok(None);
        }
        postures::assemble(self, basis, intents, conflicts, changes)
    }
}

fn applied(side: &Names, transition: &Transition) -> bool {
    let mut successors: Vec<_> = transition
        .successors
        .iter()
        .map(|child| child.name)
        .collect();
    successors.sort_unstable();
    transition.parents.iter().all(|binding| {
        let Some((name, live)) = side.held.get(&binding.record) else {
            return false;
        };
        if *name != binding.name {
            return false;
        }
        if *live {
            transition.successors.contains(binding)
        } else {
            side.successors.get(name) == Some(&successors)
        }
    }) && transition
        .successors
        .iter()
        .all(|binding| match side.live.get(&binding.name) {
            Some(&holder) => holder == binding.record,
            None => side.held.get(&binding.record) == Some(&(binding.name, false)),
        })
}

pub(super) fn naming_conflict(name: Key) -> WorthQueryMergeConflict {
    WorthQueryMergeConflict::new(Subject::Naming { name }, Kind::NamingConflict)
}
