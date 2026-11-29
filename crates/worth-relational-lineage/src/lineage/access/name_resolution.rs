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

use crate::lineage::index::{LiveName, NameEntry, NameState, PersistentNameBranchIndex};
use crate::lineage::tiered::NamingReadScope;

/// One live descendant and the birth side it was named with.
struct LiveCandidate<'index> {
    live: &'index LiveName,
    side: Option<&'index [u8]>,
}

type Resolution = Result<PersistentNameResolution, PersistentNameResolutionDenial>;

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
        let mut metrics = PersistentNameResolutionMetrics::default();
        let mut ended = Ended::default();
        let mut live = Vec::new();
        let walk = ForwardWalk {
            basis,
            metrics: &mut metrics,
            footprint: &mut ended,
            scope,
            admit,
        };
        let result = self.resolve_counted(held, selection, walk, &mut live)?;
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

    fn resolve_counted<'s, E>(
        &'s self,
        held: PersistentNameKey,
        selection: &PersistentNameSelection,
        mut walk: ForwardWalk<'_, 's, E>,
        frontier: &mut Vec<PersistentNameTarget>,
    ) -> Result<Resolution, E> {
        (walk.admit)(1, 0)?;
        let basis = walk.basis;
        let empty_filter = match selection {
            PersistentNameSelection::BoundedByCarriers { carriers } => carriers.is_empty(),
            PersistentNameSelection::KeepSide { discriminator } => discriminator.is_empty(),
            PersistentNameSelection::Exact | PersistentNameSelection::AllDescendants => false,
        };
        if empty_filter {
            return Ok(Err(PersistentNameResolutionDenial::EmptySelectionFilter));
        }
        if let Some(retention_floor) = self.retention_floor()
            && basis < retention_floor
        {
            return Ok(Err(PersistentNameResolutionDenial::BasisPruned {
                basis,
                retention_floor,
            }));
        }
        walk.metrics.index_probes += 1;
        let unknown = PersistentNameResolutionDenial::UnknownName { name: held };
        let Some(entry) = self.entry_in(&held, walk.scope) else {
            return Ok(Err(unknown));
        };
        let Some((since, state)) = entry.state_at(basis) else {
            return Ok(Err(unknown));
        };
        (walk.admit)(0, FRONTIER_ENTRY_BYTES)?;
        let mut live = BTreeMap::new();
        let retired_at = match state {
            NameState::Live(name) => {
                live.insert(held, candidate(entry, name));
                since
            }
            NameState::Ended => self.walk_forward(held, entry, since, &mut live, &mut walk)?,
        };
        for candidate in live.values() {
            let units = match selection {
                PersistentNameSelection::BoundedByCarriers { carriers } => (carriers.len() as u64)
                    .saturating_mul(u64::from(
                        usize::BITS - candidate.live.carriers.len().max(1).leading_zeros(),
                    )),
                PersistentNameSelection::KeepSide { discriminator } => discriminator.len() as u64,
                _ => 1,
            };
            (walk.admit)(units, 0)?;
        }
        frontier.extend(live.values().map(|found| found.live.target));
        Ok(select(&live, retired_at, selection))
    }

    /// Breadth-first walk from an ended name, collecting live descendants at
    /// `basis`; returns the latest commit at which a reached name ended.
    fn walk_forward<'index, E>(
        &'index self,
        held: PersistentNameKey,
        entry: &'index NameEntry,
        ended_at: CommitId,
        live: &mut BTreeMap<PersistentNameKey, LiveCandidate<'index>>,
        walk: &mut ForwardWalk<'_, 'index, E>,
    ) -> Result<CommitId, E> {
        let ForwardWalk {
            basis,
            metrics,
            footprint,
            scope,
            admit,
        } = walk;
        let basis = *basis;
        let scope = *scope;
        let mut retired_at = ended_at;
        let mut visited = HashSet::from([held]);
        let mut frontier = VecDeque::from([(held, entry, ended_at)]);
        while let Some((key, entry, ended_at)) = frontier.pop_front() {
            admit(1, 0)?;
            metrics.event_visits += 1;
            footprint.lineages.extend(entry.lineage_ended_at(ended_at));
            if let PersistentNameKey::Group(group) = key {
                footprint.groups.insert(group);
            }
            retired_at = retired_at.max(ended_at);
            for successor in entry.edges_at(ended_at) {
                admit(1, 0)?;
                metrics.edge_visits += 1;
                if visited.contains(successor) {
                    continue;
                }
                admit(1, FRONTIER_ENTRY_BYTES)?;
                visited.insert(*successor);
                metrics.index_probes += 1;
                let Some(next) = self.entry_in(successor, scope) else {
                    continue;
                };
                match next.state_at(basis) {
                    Some((_, NameState::Live(name))) => {
                        live.insert(*successor, candidate(next, name));
                    }
                    Some((since, NameState::Ended)) => {
                        frontier.push_back((*successor, next, since));
                    }
                    None => {}
                }
            }
        }
        Ok(retired_at)
    }
}

// Upper bound for a discovered key's hash entry, queue entry, live or ended
// map entry and result slots, including geometric collection growth.
const FRONTIER_ENTRY_BYTES: u64 = (8 * std::mem::size_of::<PersistentNameKey>()
    + 4 * std::mem::size_of::<PersistentNameTarget>()
    + 24 * std::mem::size_of::<usize>()) as u64;

/// What a forward walk reads at and records into.
struct ForwardWalk<'walk, 's, E> {
    basis: CommitId,
    metrics: &'walk mut PersistentNameResolutionMetrics,
    footprint: &'walk mut Ended,
    scope: &'s NamingReadScope,
    admit: &'walk mut dyn FnMut(u64, u64) -> Result<(), E>,
}

/// What ended along a walked path: record lineages and group names.
#[derive(Default)]
struct Ended {
    lineages: BTreeSet<LineageId>,
    groups: BTreeSet<AggregateIdentity>,
}

fn candidate<'index>(entry: &'index NameEntry, live: &'index LiveName) -> LiveCandidate<'index> {
    LiveCandidate {
        live,
        side: entry.side(),
    }
}

/// Applies `selection` to the live descendants, in canonical key order.
fn select(
    live: &BTreeMap<PersistentNameKey, LiveCandidate<'_>>,
    retired_at: CommitId,
    selection: &PersistentNameSelection,
) -> Resolution {
    if live.is_empty() {
        return Ok(PersistentNameResolution::Retired {
            at_commit: retired_at,
        });
    }
    let matches: Vec<(&PersistentNameKey, &LiveCandidate<'_>)> = match selection {
        PersistentNameSelection::Exact => {
            return single_or(live.iter().collect(), |keys| {
                PersistentNameResolutionDenial::Ambiguous { candidates: keys }
            });
        }
        PersistentNameSelection::AllDescendants => {
            let mut targets: Vec<_> = live.values().map(|found| found.live.target).collect();
            return Ok(match targets.len() {
                1 => PersistentNameResolution::Exact(targets.remove(0)),
                _ => PersistentNameResolution::Plural(targets),
            });
        }
        PersistentNameSelection::BoundedByCarriers { carriers } => live
            .iter()
            .filter(|(_, found)| carriers.iter().all(|c| found.live.carriers.contains(c)))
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
fn single_or(
    matches: Vec<(&PersistentNameKey, &LiveCandidate<'_>)>,
    refuse: impl FnOnce(Vec<PersistentNameKey>) -> PersistentNameResolutionDenial,
) -> Resolution {
    match matches.as_slice() {
        [(_, only)] => Ok(PersistentNameResolution::Exact(only.live.target)),
        _ => Err(refuse(matches.iter().map(|(key, _)| **key).collect())),
    }
}
