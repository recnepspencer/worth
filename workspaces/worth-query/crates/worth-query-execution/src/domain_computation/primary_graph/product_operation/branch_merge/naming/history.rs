//! Canonical naming evidence at the selected branch bases.

use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionRequest;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::change_source::RelationalObservationReadDenial;
use worth_relational::facade::lineage::{
    LineageEventKind, LineageRecordTarget as Record, PersistentNameBirthParts,
    PersistentNameKey as Key, PersistentNameOfRecord, PersistentNameTarget,
    RelationalPersistentNameReadDenial,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::RetainedCommitRange;

use super::super::regions::TouchedRecords;
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::groups::GroupTouches;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Binding {
    pub(super) record: Record,
    pub(super) name: Key,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Transition {
    pub(super) parents: Vec<Binding>,
    pub(super) successors: Vec<Binding>,
}

impl Transition {
    pub(super) fn records(&self) -> impl Iterator<Item = Record> + '_ {
        self.parents
            .iter()
            .chain(&self.successors)
            .map(|binding| binding.record)
    }
}

#[derive(Default)]
pub(super) struct Names {
    pub(super) live: BTreeMap<Key, Record>,
    pub(super) held: BTreeMap<Record, (Key, bool)>,
    pub(super) births: BTreeMap<Key, PersistentNameBirthParts>,
    pub(super) successors: BTreeMap<Key, Vec<Key>>,
}

pub(super) fn records(touched: &TouchedRecords) -> impl Iterator<Item = Record> + '_ {
    touched
        .entities
        .iter()
        .copied()
        .map(Record::Entity)
        .chain(touched.relations.iter().copied().map(Record::Relation))
}

#[derive(Clone, Copy)]
pub(super) struct NamingHistory<'a> {
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
}

impl NamingHistory<'_> {
    pub(super) fn names(
        self,
        basis: &AdmittedRelationalBranchBasis,
        records: &BTreeSet<Record>,
        names: &BTreeSet<Key>,
    ) -> Result<Names, Denial> {
        let read = self.runtime.with_persistent_names_at_observation(
            self.execution,
            &basis.observation(),
            |view| {
                let mut state = Names::default();
                for record in records {
                    let (name, live) = match view.name_of_record(*record) {
                        PersistentNameOfRecord::Live { name, .. } => (name, true),
                        PersistentNameOfRecord::Ended { name, .. } => (name, false),
                        PersistentNameOfRecord::Unnamed => continue,
                    };
                    state.held.insert(*record, (name, live));
                }
                let keys: BTreeSet<_> = state
                    .held
                    .values()
                    .map(|(key, _)| *key)
                    .chain(names.iter().copied())
                    .collect();
                for key in keys {
                    let Some(parts) = view.birth_of(key) else {
                        continue;
                    };
                    state.births.insert(key, parts.clone());
                    let Some(target) = view.live_binding(key) else {
                        if let Some(successors) = view.successors(key) {
                            state.successors.insert(key, successors.to_vec());
                        }
                        continue;
                    };
                    let record = match target {
                        PersistentNameTarget::Entity { entity, .. } => Record::Entity(entity),
                        PersistentNameTarget::Relation { relation, .. } => {
                            Record::Relation(relation)
                        }
                        PersistentNameTarget::Group { .. } => continue,
                    };
                    state.live.insert(key, record);
                }
                state
            },
        );
        match read {
            Ok(state) => Ok(state),
            Err(RelationalPersistentNameReadDenial::EmptyBranch) => Ok(Names::default()),
            Err(_) => Err(Denial::NamingHistoryUnavailable),
        }
    }

    pub(super) fn deltas(
        self,
        ranges: &[RetainedCommitRange],
    ) -> Result<(BTreeSet<Transition>, GroupTouches), Denial> {
        let mut seen = BTreeSet::new();
        let mut transitions = BTreeSet::new();
        let mut groups = GroupTouches::default();
        for entry in ranges.iter().flat_map(RetainedCommitRange::commits) {
            let commit = entry.commit();
            let basis = commit.basis().relational_basis();
            let observation = basis.observation();
            let Some(commit_id) = observation.commit_id() else {
                continue;
            };
            if !seen.insert(commit_id) {
                continue;
            }
            self.runtime
                .with_commit_naming(
                    self.execution,
                    commit_id,
                    |events, transitions_at_commit| {
                        for group in transitions_at_commit {
                            groups.note(group);
                        }
                        let mut events = events
                            .iter()
                            .filter(|event| {
                                matches!(
                                    event.kind(),
                                    LineageEventKind::Split | LineageEventKind::Merge
                                )
                            })
                            .peekable();
                        if events.peek().is_none() {
                            return Ok(());
                        }
                        self.runtime
                            .with_persistent_names_at_observation(
                                self.execution,
                                &observation,
                                |view| {
                                    for event in events {
                                        let bind = |ids: &[_]| -> Option<Vec<_>> {
                                            let mut bindings: Vec<_> = ids
                                                .iter()
                                                .map(|&id| {
                                                    view.named_holder_of_lineage(id).map(
                                                        |(record, name)| Binding { record, name },
                                                    )
                                                })
                                                .collect::<Option<_>>()?;
                                            bindings.sort_unstable();
                                            Some(bindings)
                                        };
                                        let (Some(parents), Some(successors)) =
                                            (bind(event.sources()), bind(event.targets()))
                                        else {
                                            continue;
                                        };
                                        transitions.insert(Transition {
                                            parents,
                                            successors,
                                        });
                                    }
                                },
                            )
                            .map_err(|_| Denial::NamingHistoryUnavailable)
                    },
                )
                .map_err(|denial| match denial {
                    RelationalPersistentNameReadDenial::Observation(
                        RelationalObservationReadDenial::Execution(cause),
                    ) => cause.into(),
                    _ => Denial::NamingHistoryUnavailable,
                })??;
        }
        Ok((transitions, groups))
    }
}
