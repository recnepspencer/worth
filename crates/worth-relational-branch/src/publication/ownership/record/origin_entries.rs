//! Native-private origin entries. A live claim and its historical receipt have distinct lifecycles.
use crate::history::data::{
    CanonicalOutputMember, CanonicalRequiredOutputOrigin, CanonicalRequiredOutputRelation,
};
use crate::identity::data::record_ids::RecordId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub enum OriginEntry {
    Member(CanonicalOutputMember),
    Relation(CanonicalRequiredOutputRelation),
}

#[derive(Clone, Copy, Serialize)]
pub enum OriginEntryRef<'a> {
    Member(&'a CanonicalOutputMember),
    Relation(&'a CanonicalRequiredOutputRelation),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EntryKey {
    Member(u128),
    Relation(u128),
}

impl OriginEntry {
    pub fn borrowed(&self) -> OriginEntryRef<'_> {
        match self {
            Self::Member(value) => OriginEntryRef::Member(value),
            Self::Relation(value) => OriginEntryRef::Relation(value),
        }
    }
}

impl OriginEntryRef<'_> {
    pub fn key(self) -> EntryKey {
        match self {
            Self::Member(value) => EntryKey::Member(record_key(value.id)),
            Self::Relation(value) => EntryKey::Relation(record_key(value.id)),
        }
    }

    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Member(left), Self::Member(right)) => left == right,
            (Self::Relation(left), Self::Relation(right)) => left == right,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct OriginEntries {
    pub members: Vec<CanonicalOutputMember>,
    pub relations: Vec<CanonicalRequiredOutputRelation>,
}

impl OriginEntries {
    pub fn push(&mut self, entry: OriginEntry) {
        match entry {
            OriginEntry::Member(value) => self.members.push(value),
            OriginEntry::Relation(value) => self.relations.push(value),
        }
    }

    pub(super) fn sort_by_identity(&mut self) {
        self.members.sort_unstable_by_key(|member| member.id);
        self.relations.sort_unstable_by_key(|relation| relation.id);
    }
}

fn record_key<K: Copy>(id: RecordId<K>) -> u128 {
    (u128::from(id.partition_value()) << 96)
        | (u128::from(id.local_slot_value()) << 32)
        | u128::from(id.generation_value())
}

pub fn entries(origin: &CanonicalRequiredOutputOrigin) -> impl Iterator<Item = OriginEntryRef<'_>> {
    origin
        .members
        .iter()
        .map(OriginEntryRef::Member)
        .chain(origin.relations.iter().map(OriginEntryRef::Relation))
}

/// Compare already selected canonical entries in identity order. Only changed
/// entries are projected to the encoding and digest owners.
pub fn changes<'a, E>(
    previous: Option<&CanonicalRequiredOutputOrigin>,
    candidate: &'a CanonicalRequiredOutputOrigin,
    mut visit: impl FnMut(EntryKey, Option<OriginEntryRef<'a>>) -> Result<(), E>,
) -> Result<(), E> {
    let mut previous = previous.into_iter().flat_map(entries).peekable();
    let mut candidate = entries(candidate).peekable();
    while let (Some(old), Some(next)) = (previous.peek().copied(), candidate.peek().copied()) {
        use std::cmp::Ordering::*;
        match old.key().cmp(&next.key()) {
            Less => {
                previous.next();
                visit(old.key(), None)?;
            }
            Greater => {
                candidate.next();
                visit(next.key(), Some(next))?;
            }
            Equal => {
                previous.next();
                candidate.next();
                if !old.same(next) {
                    visit(next.key(), Some(next))?;
                }
            }
        }
    }
    for old in previous {
        visit(old.key(), None)?;
    }
    for next in candidate {
        visit(next.key(), Some(next))?;
    }
    Ok(())
}

impl EntryKey {
    pub const PREFIX: usize = 33;

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let prefix = bytes.get(..Self::PREFIX)?;
        let key = u128::from_str_radix(std::str::from_utf8(&prefix[1..]).ok()?, 16).ok()?;
        match prefix[0] {
            b'm' => Some(Self::Member(key)),
            b'r' => Some(Self::Relation(key)),
            _ => None,
        }
    }

    pub fn write(self, sink: &mut impl std::io::Write) -> std::io::Result<()> {
        let (kind, key) = match self {
            Self::Member(key) => ('m', key),
            Self::Relation(key) => ('r', key),
        };
        write!(sink, "{kind}{key:032x}")
    }
}
