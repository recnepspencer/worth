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

use super::name::{NameHolder, NameKind};
use super::record::Record;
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
/// the branch, is of another kind, or names nothing the reader may see.
pub(crate) fn resolve_raw<S: LineageSource>(
    source: &mut S,
    kind: u8,
    held: PersistentNameId,
    selection: NameSelection<'_>,
) -> Result<Option<ResolvedName<Candidate>>, S::Fault> {
    let Some(record) = source.record(held)? else {
        return Ok(None);
    };
    if record.kind != kind {
        return Ok(None);
    }
    if record.live {
        return Ok(source
            .visible(&record)?
            .then_some(ResolvedName::Exact((held, record))));
    }
    let retired = record.retired;
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::from([held]);
    let mut frontier = record.successors.clone();
    while let Some(next) = frontier.pop() {
        if !seen.insert(next) {
            continue;
        }
        let Some(found) = source.record(next)? else {
            continue;
        };
        if found.live {
            if source.visible(&found)? {
                candidates.push((next, found));
            }
        } else {
            frontier.extend(found.successors.iter().copied());
        }
    }
    candidates.sort_by_key(|(name, _)| *name);
    if candidates.is_empty() {
        return Ok(Some(ResolvedName::Retired { at_commit: retired }));
    }
    let chosen: Vec<Candidate> = match selection {
        NameSelection::Exact | NameSelection::AllDescendants => candidates.clone(),
        NameSelection::BoundedByCarriers(carriers) => candidates
            .iter()
            .filter(|(_, record)| touches(record, carriers))
            .cloned()
            .collect(),
        NameSelection::KeepSide(side) => candidates
            .iter()
            .filter(|(_, record)| record.discriminator == side)
            .cloned()
            .collect(),
    };
    Ok(Some(match (selection, chosen.len()) {
        (_, 1) => ResolvedName::Exact(chosen.into_iter().next().expect("one candidate")),
        (NameSelection::AllDescendants, _) => ResolvedName::Plural(chosen),
        _ => ResolvedName::Ambiguous { candidates },
    }))
}

/// Whether a candidate's holder is, or touches, one of `carriers`.
fn touches(record: &Record, carriers: &[EntityId]) -> bool {
    match record.holder {
        NameHolder::Entity(entity) => carriers.contains(&entity),
        NameHolder::Relation(edge) => {
            carriers.contains(&edge.from()) || carriers.contains(&edge.to())
        }
        NameHolder::Group => false,
    }
}

/// The resolution as the typed targets of kind `K`.
pub(crate) fn typed<K: NameKind>(
    resolved: ResolvedName<Candidate>,
) -> Result<ResolvedName<K::Target>, Error> {
    let target = |(name, record): Candidate| {
        K::target(name, record.holder).ok_or(Error::Corrupt("lineage holder kind"))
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
