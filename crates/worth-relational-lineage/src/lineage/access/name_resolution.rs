//! Held-name resolution over the branch-local derived name index.
//!
//! A live held name answers from its own index entry. A name that is no
//! longer live at the basis is followed forward only along the edges
//! recorded at the commit where it ended, and each reached name repeats the
//! same rule at the same basis. Nothing outside that lineage path is read.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::name_resolution::{
    PersistentNameKey, PersistentNameResolution, PersistentNameResolutionDenial,
    PersistentNameResolutionFootprint, PersistentNameResolutionMetrics,
    PersistentNameResolutionOutcome, PersistentNameSelection, PersistentNameTarget,
};
use worth_foundational::facade::AggregateIdentity;

use crate::lineage::index::{Carriers, NameEntry, NameState, PersistentNameBranchIndex};
use crate::lineage::tiered::NamingReadScope;

/// One live descendant and the birth side it was named with.
pub(super) struct LiveCandidate<'index, Target> {
    pub(super) target: Target,
    pub(super) carriers: Option<&'index Carriers>,
    pub(super) side: Option<&'index [u8]>,
}

pub(super) enum PathState<'index, Target> {
    Live(LiveCandidate<'index, Target>),
    Ended {
        since: CommitId,
        lineage: Option<LineageId>,
        edges: &'index [PersistentNameKey],
    },
}

type Resolution<T> = Result<PersistentNameResolution<T>, PersistentNameResolutionDenial>;

impl PersistentNameBranchIndex {
    /// Resolves `held` at `basis` under `selection`.
    ///
    /// Complexity: O(1) probes for an empty filter, a pruned basis, an unknown
    /// name, or a name live at `basis`; otherwise O(p log p) in the forward lineage path `p`
    /// from `held` to its live or retired frontier at `basis`. Each probe also
    /// pays O(log t) in that one name's own timeline. Total names and
    /// unrelated commits never enter the cost.
    pub fn resolve(
        &self,
        held: PersistentNameKey,
        basis: CommitId,
        selection: &PersistentNameSelection,
    ) -> PersistentNameResolutionOutcome {
        let scope = NamingReadScope::new();
        let outcome = self.resolve_in(held, basis, selection, &scope);
        super::name_of_record::settled(&scope, outcome)
    }

    /// [`Self::resolve`] inside a read boundary's `scope`.
    pub(crate) fn resolve_in(
        &self,
        held: PersistentNameKey,
        basis: CommitId,
        selection: &PersistentNameSelection,
        scope: &NamingReadScope,
    ) -> PersistentNameResolutionOutcome {
        self.resolve_in_with(held, basis, selection, scope, &mut |_, _| {
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {})
    }

    pub(super) fn resolve_in_with<E>(
        &self,
        held: PersistentNameKey,
        basis: CommitId,
        selection: &PersistentNameSelection,
        scope: &NamingReadScope,
        admit: &mut dyn FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<PersistentNameResolutionOutcome, E> {
        resolve_selected(
            held,
            selection,
            basis,
            self.retention_floor(),
            admit,
            |key| committed_state(self.entry_in(key, scope)?, basis, |target| target),
        )
    }
}

pub(super) fn committed_state<T>(
    entry: &NameEntry,
    basis: CommitId,
    map: impl FnOnce(PersistentNameTarget) -> T,
) -> Option<PathState<'_, T>> {
    let (since, state) = entry.state_at(basis)?;
    Some(match state {
        NameState::Live(live) => PathState::Live(LiveCandidate {
            target: map(live.target),
            carriers: Some(&live.carriers),
            side: entry.side(),
        }),
        NameState::Ended => PathState::Ended {
            since,
            lineage: entry.lineage_ended_at(since),
            edges: entry.selected_edges(since, basis),
        },
    })
}

pub(super) fn resolve_selected<'index, E, T: Copy>(
    held: PersistentNameKey,
    selection: &PersistentNameSelection,
    basis: CommitId,
    retention_floor: Option<CommitId>,
    admit: &mut dyn FnMut(u64, u64) -> Result<(), E>,
    lookup: impl Fn(&PersistentNameKey) -> Option<PathState<'index, T>>,
) -> Result<PersistentNameResolutionOutcome<T>, E> {
    let mut metrics = PersistentNameResolutionMetrics::default();
    let mut ended = Ended::default();
    let mut live = Vec::new();
    let walk = ForwardWalk {
        metrics: &mut metrics,
        footprint: &mut ended,
        lookup: &lookup,
        admit,
    };
    let result = resolve_counted(held, selection, basis, retention_floor, walk, &mut live)?;
    Ok(PersistentNameResolutionOutcome {
        result,
        metrics,
        footprint: PersistentNameResolutionFootprint {
            live,
            ended_lineages: ended.lineages.into_iter().collect(),
            ended_groups: ended.groups.into_iter().collect(),
        },
    })
}

fn resolve_counted<'index, E, T: Copy>(
    held: PersistentNameKey,
    selection: &PersistentNameSelection,
    basis: CommitId,
    retention_floor: Option<CommitId>,
    mut walk: ForwardWalk<'_, 'index, E, T>,
    frontier: &mut Vec<T>,
) -> Result<Resolution<T>, E> {
    (walk.admit)(1, 0)?;
    let empty_filter = match selection {
        PersistentNameSelection::BoundedByCarriers { carriers } => carriers.is_empty(),
        PersistentNameSelection::KeepSide { discriminator } => discriminator.is_empty(),
        PersistentNameSelection::Exact | PersistentNameSelection::AllDescendants => false,
    };
    if empty_filter {
        return Ok(Err(PersistentNameResolutionDenial::EmptySelectionFilter));
    }
    if let Some(retention_floor) = retention_floor
        && basis < retention_floor
    {
        return Ok(Err(PersistentNameResolutionDenial::BasisPruned {
            basis,
            retention_floor,
        }));
    }
    walk.metrics.index_probes += 1;
    let Some(state) = (walk.lookup)(&held) else {
        return Ok(Err(PersistentNameResolutionDenial::UnknownName {
            name: held,
        }));
    };
    (walk.admit)(0, FRONTIER_ENTRY_BYTES)?;
    let mut live = BTreeMap::new();
    let retired_at = match state {
        PathState::Live(candidate) => {
            live.insert(held, candidate);
            basis
        }
        PathState::Ended {
            since,
            lineage,
            edges,
        } => walk_forward(held, (since, lineage, edges), &mut live, &mut walk)?,
    };
    for candidate in live.values() {
        let units = match selection {
            PersistentNameSelection::BoundedByCarriers { carriers } => (carriers.len() as u64)
                .saturating_mul(u64::from(
                    usize::BITS
                        - candidate
                            .carriers
                            .map_or(1, |c| c.len().max(1))
                            .leading_zeros(),
                )),
            PersistentNameSelection::KeepSide { discriminator } => discriminator.len() as u64,
            _ => 1,
        };
        (walk.admit)(units, 0)?;
    }
    frontier.extend(live.values().map(|found| found.target));
    Ok(select(&live, retired_at, selection))
}

type Ending<'index> = (CommitId, Option<LineageId>, &'index [PersistentNameKey]);

/// Breadth-first walk from an ended name, collecting live descendants at
/// the selected basis and the latest commit at which a reached name ended.
fn walk_forward<'index, E, T>(
    held: PersistentNameKey,
    ending: Ending<'index>,
    live: &mut BTreeMap<PersistentNameKey, LiveCandidate<'index, T>>,
    walk: &mut ForwardWalk<'_, 'index, E, T>,
) -> Result<CommitId, E> {
    let ForwardWalk {
        metrics,
        footprint,
        lookup,
        admit,
    } = walk;
    let mut retired_at = ending.0;
    let mut visited = HashSet::from([held]);
    let mut frontier = VecDeque::from([(held, ending)]);
    while let Some((key, (ended_at, lineage, edges))) = frontier.pop_front() {
        admit(1, 0)?;
        metrics.event_visits += 1;
        footprint.lineages.extend(lineage);
        if let PersistentNameKey::Group(group) = key {
            footprint.groups.insert(group);
        }
        retired_at = retired_at.max(ended_at);
        for successor in edges {
            admit(1, 0)?;
            metrics.edge_visits += 1;
            if visited.contains(successor) {
                continue;
            }
            admit(1, FRONTIER_ENTRY_BYTES)?;
            visited.insert(*successor);
            metrics.index_probes += 1;
            match lookup(successor) {
                Some(PathState::Live(candidate)) => {
                    live.insert(*successor, candidate);
                }
                Some(PathState::Ended {
                    since,
                    lineage,
                    edges,
                }) => {
                    frontier.push_back((*successor, (since, lineage, edges)));
                }
                None => {}
            }
        }
    }
    Ok(retired_at)
}

// Upper bound for a discovered key's hash entry, queue entry, live or ended
// map entry and result slots, including geometric collection growth.
const FRONTIER_ENTRY_BYTES: u64 = (8 * std::mem::size_of::<PersistentNameKey>()
    + 4 * std::mem::size_of::<PersistentNameTarget>()
    + 24 * std::mem::size_of::<usize>()) as u64;

/// What a forward walk reads at and records into.
struct ForwardWalk<'walk, 'index, E, T> {
    metrics: &'walk mut PersistentNameResolutionMetrics,
    footprint: &'walk mut Ended,
    lookup: &'walk dyn Fn(&PersistentNameKey) -> Option<PathState<'index, T>>,
    admit: &'walk mut dyn FnMut(u64, u64) -> Result<(), E>,
}

/// What ended along a walked path: record lineages and group names.
#[derive(Default)]
struct Ended {
    lineages: BTreeSet<LineageId>,
    groups: BTreeSet<AggregateIdentity>,
}

/// Applies `selection` to the live descendants, in canonical key order.
fn select<T: Copy>(
    live: &BTreeMap<PersistentNameKey, LiveCandidate<'_, T>>,
    retired_at: CommitId,
    selection: &PersistentNameSelection,
) -> Resolution<T> {
    if live.is_empty() {
        return Ok(PersistentNameResolution::Retired {
            at_commit: retired_at,
        });
    }
    let matches: Vec<(&PersistentNameKey, &LiveCandidate<'_, T>)> = match selection {
        PersistentNameSelection::Exact => {
            return single_or(live.iter().collect(), |keys| {
                PersistentNameResolutionDenial::Ambiguous { candidates: keys }
            });
        }
        PersistentNameSelection::AllDescendants => {
            let mut targets: Vec<_> = live.values().map(|found| found.target).collect();
            return Ok(match targets.len() {
                1 => PersistentNameResolution::Exact(targets.remove(0)),
                _ => PersistentNameResolution::Plural(targets),
            });
        }
        PersistentNameSelection::BoundedByCarriers { carriers } => live
            .iter()
            .filter(|(_, found)| {
                found
                    .carriers
                    .is_some_and(|carried| carriers.iter().all(|c| carried.contains(c)))
            })
            .collect(),
        PersistentNameSelection::KeepSide { discriminator } => live
            .iter()
            .filter(|(_, found)| found.side == Some(discriminator.as_slice()))
            .collect(),
    };
    if matches.is_empty() {
        return Err(PersistentNameResolutionDenial::NoMatchingCandidate {
            live_candidates: live.keys().copied().collect(),
        });
    }
    single_or(matches, |keys| PersistentNameResolutionDenial::Ambiguous {
        candidates: keys,
    })
}

/// One match resolves `Exact`; several refuse with every candidate.
fn single_or<T: Copy>(
    matches: Vec<(&PersistentNameKey, &LiveCandidate<'_, T>)>,
    refuse: impl FnOnce(Vec<PersistentNameKey>) -> PersistentNameResolutionDenial,
) -> Resolution<T> {
    match matches.as_slice() {
        [(_, only)] => Ok(PersistentNameResolution::Exact(only.target)),
        _ => Err(refuse(matches.iter().map(|(key, _)| **key).collect())),
    }
}
