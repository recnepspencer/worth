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
use worth_relational::facade::publication::{CommitTouchRange, CommitTouchRangeOutcome};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::RetainedCommitRange;

use super::super::derived_touches::DerivedTouches;
use super::super::regions::{TouchedRecords, WALKED_COMMITS};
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
        self.bindings().map(|binding| binding.record)
    }

    pub(super) fn bindings(&self) -> impl Iterator<Item = &Binding> {
        self.parents.iter().chain(&self.successors)
    }
}

#[derive(Default)]
pub(super) struct Names {
    pub(super) live: BTreeMap<Key, Record>,
    pub(super) held: BTreeMap<Record, (Key, bool)>,
    pub(super) births: BTreeMap<Key, PersistentNameBirthParts>,
    pub(super) successors: BTreeMap<Key, Vec<Key>>,
}

#[derive(PartialEq, Eq)]
pub(super) enum NameBinding<'a> {
    Live(Record),
    Ended(&'a [Key]),
}

impl Names {
    pub(super) fn binding(&self, name: Key) -> Option<NameBinding<'_>> {
        self.live
            .get(&name)
            .copied()
            .map(NameBinding::Live)
            .or_else(|| {
                self.successors
                    .get(&name)
                    .map(|keys| NameBinding::Ended(keys))
            })
    }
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
    /// The producer commits the region walk sets aside. The merge carries
    /// nothing of them, their naming included.
    pub(super) derived: DerivedTouches<'a>,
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
            Err(denial) => Err(Denial::from(denial)),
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
            let observed = entry.commit().basis().relational_basis().observation();
            let before = entry.mainline().basis().relational_basis().observation();
            let (Some(after), Some(through)) = (before.commit_id(), observed.commit_id()) else {
                return Err(Denial::NamingHistoryUnavailable);
            };
            // World can splice out intermediate positions. Read the canonical
            // Relational mainline those positions still contribute to the edge.
            let mut commits = Vec::new();
            let span = CommitTouchRange {
                after,
                through,
                maximum_commits: WALKED_COMMITS.get(),
            };
            let outcome = self.runtime.publication().commit_touches().read_span(
                self.execution,
                span,
                &mut |read| {
                    let aside = self.derived.sets_aside(read.produced);
                    if !aside && seen.insert(read.commit) {
                        commits.push(read.commit);
                    }
                },
            )?;
            if outcome == CommitTouchRangeOutcome::Unretained {
                return Err(Denial::NamingHistoryUnavailable);
            }
            for commit in commits {
                self.record_delta(commit, &observed, &mut transitions, &mut groups)?;
            }
        }
        Ok((transitions, groups))
    }

    fn record_delta(
        self,
        commit: worth_relational::facade::history::CommitId,
        observation: &worth_relational::facade::mvcc::RelationalBranchObservation,
        transitions: &mut BTreeSet<Transition>,
        groups: &mut GroupTouches,
    ) -> Result<(), Denial> {
        self.runtime
            .with_commit_naming(self.execution, commit, |events, transitions_at_commit| {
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
                    .with_persistent_names_at_observation(self.execution, observation, |view| {
                        let bind = |ids: &[_]| -> Result<Vec<_>, Denial> {
                            let mut bindings = ids
                                .iter()
                                .map(|&id| {
                                    view.named_holder_of_lineage(id)
                                        .map(|(record, name)| Binding { record, name })
                                        .ok_or(Denial::NamingHistoryUnavailable)
                                })
                                .collect::<Result<Vec<_>, _>>()?;
                            bindings.sort_unstable();
                            Ok(bindings)
                        };
                        for event in events {
                            transitions.insert(Transition {
                                parents: bind(event.sources())?,
                                successors: bind(event.targets())?,
                            });
                        }
                        Ok(())
                    })
                    .map_err(Denial::from)?
            })
            .map_err(Denial::from)?
    }
}

impl From<RelationalPersistentNameReadDenial> for Denial {
    /// Empty branches are handled by reads for which absence is a valid answer.
    fn from(denial: RelationalPersistentNameReadDenial) -> Self {
        use RelationalObservationReadDenial as Observation;
        use RelationalPersistentNameReadDenial as Read;
        match denial {
            Read::Observation(Observation::Execution(cause)) => cause.into(),
            Read::SettlementInFlight { basis } => Self::SettlementInFlight { basis },
            Read::Observation(Observation::ForeignObservation)
            | Read::EmptyBranch
            | Read::IndexUnavailable(_)
            | Read::GroupStateUnavailable
            | Read::NamingHistoryUnavailable => Self::NamingHistoryUnavailable,
        }
    }
}
