//! Resolving a held name to what it names now: exactly one target, several
//! under a plural selection, retired, or honestly ambiguous. A live name
//! answers in one lineage read; a split or merged one walks its successors
//! forward, so the cost is its lineage path, never the branch. Candidates
//! the reader may not see are omitted. Filtering cannot make a choice of
//! one live descendant exact when another live possibility was withheld.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_value::{InlineBytes, PersistentNameId};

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
    /// Select one direct child by its role, type and complete column,
    /// then resolve within that child's lineage.
    TypedSide(&'a crate::schema::SplitLabel),
}

/// Operands for the same resolver, borrowed for immediate reads and owned
/// for durable comparisons. A stored side cannot mint a checked split label.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ResolutionSelection<C = Vec<EntityId>> {
    Exact,
    AllDescendants,
    BoundedByCarriers(C),
    KeepSide(u64),
    TypedSide {
        scheme: u32,
        context: InlineBytes,
        column: InlineBytes,
    },
}

impl<'a, C: From<&'a [EntityId]>> From<NameSelection<'a>> for ResolutionSelection<C> {
    fn from(selection: NameSelection<'a>) -> Self {
        match selection {
            NameSelection::Exact => Self::Exact,
            NameSelection::AllDescendants => Self::AllDescendants,
            NameSelection::BoundedByCarriers(ids) => Self::BoundedByCarriers(ids.into()),
            NameSelection::KeepSide(side) => Self::KeepSide(side),
            NameSelection::TypedSide(label) => {
                let key = label.key();
                Self::TypedSide {
                    scheme: key.scheme,
                    context: key.context.clone(),
                    column: key.column.clone(),
                }
            }
        }
    }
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
/// a holder. A source may answer only the records its reader may see,
/// reading every other as one never born; it then answers what a
/// successor a visible record lists is, when it answers no record of it.
pub(crate) trait LineageSource {
    type Fault;
    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Self::Fault>;
    fn visible(&mut self, holder: &Record) -> Result<bool, Self::Fault>;

    fn hidden(&mut self, _successor: PersistentNameId) -> Result<Hidden, Self::Fault> {
        Ok(Hidden::Gone)
    }
}

/// A successor of a visible record whose own record the source withholds.
pub(crate) enum Hidden {
    /// No such name.
    Gone,
    /// Live, and withheld from the reader.
    Live,
    /// Retired: resolution goes on through its successors.
    Retired(Vec<PersistentNameId>),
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
    resolve_selected(
        source,
        kind,
        held,
        &ResolutionSelection::<&[EntityId]>::from(selection),
    )
}

pub(crate) fn resolve_selected<S: LineageSource>(
    source: &mut S,
    kind: u8,
    held: PersistentNameId,
    selection: &ResolutionSelection<impl AsRef<[EntityId]>>,
) -> Result<Option<ResolvedName<Candidate>>, S::Fault> {
    let Some(record) = source.record(held)? else {
        return Ok(None);
    };
    // A stored identifier carries no authority. Check its persisted birth
    // on the same root read used by resolution and memo comparison.
    if !record.verifies(kind, held)
        || !source.visible(&record)?
        || matches!(selection, ResolutionSelection::TypedSide {scheme, ..} if *scheme != record.scheme)
    {
        return Ok(None);
    }
    // A label distinguishes siblings. Never search a grandchild for a
    // matching label, or substitute a visible sibling for a withheld one.
    if let ResolutionSelection::TypedSide {
        scheme,
        context,
        column,
    } = selection
    {
        for child in &record.successors {
            if let Some(found) = source.record(*child)?
                && matches!(&found.discriminator, Discriminator::Typed(actual) if actual.scheme == *scheme && actual.context == *context && actual.column == *column)
                && source.visible(&found)?
            {
                return descendants(source, found, &ResolutionSelection::<&[EntityId]>::Exact);
            }
        }
    }
    descendants(source, record, selection)
}

fn descendants<S: LineageSource>(
    source: &mut S,
    record: Record,
    selection: &ResolutionSelection<impl AsRef<[EntityId]>>,
) -> Result<Option<ResolvedName<Candidate>>, S::Fault> {
    if record.state.is_live() {
        let found = (record.name, record);
        return Ok(Some(match selection {
            ResolutionSelection::TypedSide { .. } => ResolvedName::Ambiguous {
                candidates: vec![found],
            },
            ResolutionSelection::Exact
            | ResolutionSelection::AllDescendants
            | ResolutionSelection::BoundedByCarriers(_)
            | ResolutionSelection::KeepSide(_) => ResolvedName::Exact(found),
        }));
    }
    let retired = record.retired;
    let mut candidates = Vec::new();
    let mut withheld = false;
    let mut seen = BTreeSet::from([record.name]);
    let mut frontier = record.successors.clone();
    while let Some(next) = frontier.pop() {
        if !seen.insert(next) {
            continue;
        }
        let Some(found) = source.record(next)? else {
            match source.hidden(next)? {
                Hidden::Gone => {}
                Hidden::Live => withheld = true,
                Hidden::Retired(successors) => frontier.extend(successors),
            }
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
    // Hiding all but one live holder cannot make a split unambiguous.
    if withheld && matches!(selection, ResolutionSelection::Exact) {
        return Ok(Some(ResolvedName::Ambiguous { candidates }));
    }
    select(source, selection, candidates).map(Some)
}

/// An unmatched typed selection can only report disclosed candidates.
fn select<S: LineageSource>(
    source: &mut S,
    selection: &ResolutionSelection<impl AsRef<[EntityId]>>,
    candidates: Vec<Candidate>,
) -> Result<ResolvedName<Candidate>, S::Fault> {
    let mut chosen: Vec<Candidate> = Vec::new();
    for candidate in &candidates {
        let selected = match selection {
            ResolutionSelection::Exact | ResolutionSelection::AllDescendants => true,
            ResolutionSelection::BoundedByCarriers(carriers) => {
                touches(source, &candidate.1, carriers.as_ref())?
            }
            ResolutionSelection::KeepSide(side) => {
                candidate.1.discriminator == Discriminator::Finite(*side)
            }
            ResolutionSelection::TypedSide { .. } => false,
        };
        if selected {
            chosen.push(candidate.clone());
        }
    }
    Ok(match (selection, <[Candidate; 1]>::try_from(chosen)) {
        (_, Ok([only])) => ResolvedName::Exact(only),
        (ResolutionSelection::AllDescendants, Err(chosen)) => ResolvedName::Plural(chosen),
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
