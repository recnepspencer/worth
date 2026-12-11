//! Resolving a held name to what it names now: exactly one target, several
//! under a plural selection, retired, or honestly ambiguous. A live name
//! answers in one lineage read; a split or merged one walks its successors
//! forward, so the cost is its lineage path, never the branch. Candidates
//! the reader may not see are dropped before anything is decided, so a
//! withheld holder never shows through as a candidate, a count or an
//! ambiguity.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_value::PersistentNameId;

use super::name::{Discriminator, NameHolder, NameKind};
use super::record::{NameState, Record};
use crate::Error;

/// Which of a name's live descendants a resolution selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameSelection<'a> {
    /// Exactly one target, or `Ambiguous`.
    Exact,
    /// Every live descendant.
    AllDescendants,
    /// The descendants held by (or, for an edge or a group, touching) one
    /// of the carriers; exactly one, or `Ambiguous`.
    BoundedByCarriers(&'a [EntityId]),
    /// The descendant minted with split discriminator `side`; exactly one,
    /// or `Ambiguous`.
    KeepSide(u64),
    /// Select by the complete declared role, type and column bytes.
    TypedSide(&'a crate::schema::SplitLabel),
}

/// What a held name resolves to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvedName<T> {
    Exact(T),
    Plural(Vec<T>),
    /// No live descendant remains; retired by the commit at branch clock
    /// `at_commit`.
    Retired {
        at_commit: u64,
    },
    /// The selection matches more or fewer than one candidate; every
    /// visible candidate, in name order. Never narrowed to a least member.
    Ambiguous {
        candidates: Vec<T>,
    },
}

/// What resolution reads: lineage records, and whether the reader may see
/// a holder.
pub(crate) trait LineageSource {
    type Fault;
    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Self::Fault>;
    fn visible(&mut self, holder: &Record) -> Result<bool, Self::Fault>;
}

/// One live candidate: its name and holder.
pub(crate) type Candidate = (PersistentNameId, Record);

/// Resolves `held` of kind `kind`; `None` when the name was never born on
/// the branch, is of another kind, names what the reader may not see, or
/// has live descendants of which the reader may see none — so a withheld
/// name reads exactly like an unborn one, and `Retired` means that no
/// live descendant exists at all.
pub(crate) fn resolve_raw<S: LineageSource>(
    source: &mut S,
    kind: u8,
    held: PersistentNameId,
    selection: NameSelection<'_>,
) -> Result<Option<ResolvedName<Candidate>>, S::Fault> {
    let Some(record) = source.record(held)? else {
        return Ok(None);
    };
    if record.kind != kind
        || !source.visible(&record)?
        || matches!(selection, NameSelection::TypedSide(label) if label.scheme != record.scheme)
    {
        return Ok(None);
    }
    if record.state.is_live() {
        if matches!(selection, NameSelection::TypedSide(_)) {
            return select(source, selection, vec![(held, record)]).map(Some);
        }
        return Ok(Some(ResolvedName::Exact((held, record))));
    }
    let retired = record.retired;
    let mut candidates = Vec::new();
    let mut withheld = false;
    let mut seen = BTreeSet::from([held]);
    let mut frontier = record.successors.clone();
    while let Some(next) = frontier.pop() {
        if !seen.insert(next) {
            continue;
        }
        let Some(found) = source.record(next)? else {
            continue;
        };
        if !found.state.is_live() {
            frontier.extend(found.successors.iter().copied());
        } else if source.visible(&found)? {
            candidates.push((next, found));
        } else {
            withheld = true;
        }
    }
    candidates.sort_by_key(|(name, _)| *name);
    if candidates.is_empty() {
        return Ok((!withheld).then_some(ResolvedName::Retired { at_commit: retired }));
    }
    select(source, selection, candidates).map(Some)
}

/// Select only among disclosed candidates. A typed label must match even
/// when the caller already holds a live child's name.
fn select<S: LineageSource>(
    source: &mut S,
    selection: NameSelection<'_>,
    candidates: Vec<Candidate>,
) -> Result<ResolvedName<Candidate>, S::Fault> {
    let mut chosen: Vec<Candidate> = Vec::new();
    for candidate in &candidates {
        let selected = match selection {
            NameSelection::Exact | NameSelection::AllDescendants => true,
            NameSelection::BoundedByCarriers(carriers) => touches(source, &candidate.1, carriers)?,
            NameSelection::KeepSide(side) => {
                candidate.1.discriminator == Discriminator::Finite(side)
            }
            NameSelection::TypedSide(label) => {
                matches!(&candidate.1.discriminator, Discriminator::Typed(actual) if actual == label)
            }
        };
        if selected {
            chosen.push(candidate.clone());
        }
    }
    Ok(match (selection, <[Candidate; 1]>::try_from(chosen)) {
        (_, Ok([only])) => ResolvedName::Exact(only),
        (NameSelection::AllDescendants, Err(chosen)) => ResolvedName::Plural(chosen),
        _ => ResolvedName::Ambiguous { candidates },
    })
}

/// Whether a candidate's holder is, or touches, one of `carriers`: an
/// entity by being one, an edge by an endpoint, a group by a live member
/// the reader may see.
fn touches<S: LineageSource>(
    source: &mut S,
    record: &Record,
    carriers: &[EntityId],
) -> Result<bool, S::Fault> {
    match record.state.holder() {
        NameHolder::Entity(entity) => Ok(carriers.contains(&entity)),
        NameHolder::Relation(edge) => {
            Ok(carriers.contains(&edge.from()) || carriers.contains(&edge.to()))
        }
        NameHolder::Group => {
            for member in &record.members {
                let Some(found) = source.record(*member)? else {
                    continue;
                };
                if let NameState::Live {
                    holder: NameHolder::Entity(entity),
                } = found.state
                    && carriers.contains(&entity)
                    && source.visible(&found)?
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
}

/// The resolution as the typed targets of kind `K`.
pub(crate) fn typed<K: NameKind>(
    resolved: ResolvedName<Candidate>,
) -> Result<ResolvedName<K::Target>, Error> {
    let target = |(name, record): Candidate| {
        K::target(name, record.state.holder()).ok_or(Error::Corrupt("lineage holder kind"))
    };
    let all = |candidates: Vec<Candidate>| -> Result<Vec<K::Target>, Error> {
        candidates.into_iter().map(target).collect()
    };
    Ok(match resolved {
        ResolvedName::Exact(one) => ResolvedName::Exact(target(one)?),
        ResolvedName::Plural(many) => ResolvedName::Plural(all(many)?),
        ResolvedName::Retired { at_commit } => ResolvedName::Retired { at_commit },
        ResolvedName::Ambiguous { candidates } => ResolvedName::Ambiguous {
            candidates: all(candidates)?,
        },
    })
}
