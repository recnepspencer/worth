//! One persistent name's lineage record: who holds it, whether it is live,
//! and the operation and names it came from. Records are branch rows, so a
//! branch's naming forks, rewinds and merges with the rest of its state.

use sha2::{Digest, Sha256};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{PersistentNameId, Value};

use crate::rows::{cell, Cell, RowKey, Scope, SystemCluster};
use crate::Error;

/// How a name came to be, or what last happened to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineageOp {
    Create,
    /// Kept across an edit of its holder, possibly by a new holder.
    Preserve,
    /// Made by splitting a name into parts.
    Split,
    /// Made by merging names into one.
    Merge,
    Retire,
    Restore,
}

impl LineageOp {
    fn tag(self) -> u64 {
        match self {
            Self::Create => 0,
            Self::Preserve => 1,
            Self::Split => 2,
            Self::Merge => 3,
            Self::Retire => 4,
            Self::Restore => 5,
        }
    }

    fn from_tag(tag: u64) -> Result<Self, Error> {
        Ok(match tag {
            0 => Self::Create,
            1 => Self::Preserve,
            2 => Self::Split,
            3 => Self::Merge,
            4 => Self::Retire,
            5 => Self::Restore,
            _ => return Err(Error::Corrupt("lineage operation")),
        })
    }

    /// Whether the operation changes lineage structure (a split, merge,
    /// retirement or restoration) rather than amending the holder.
    pub(crate) fn is_structural(self) -> bool {
        !matches!(self, Self::Preserve)
    }
}

/// One name's lineage record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lineage {
    pub(crate) name: PersistentNameId,
    pub(crate) op: LineageOp,
    pub(crate) live: bool,
    pub(crate) holder: EntityId,
    pub(crate) parents: Vec<PersistentNameId>,
}

impl Lineage {
    pub fn name(&self) -> PersistentNameId {
        self.name
    }

    /// The operation that made or last changed the name.
    pub fn op(&self) -> LineageOp {
        self.op
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    pub fn holder(&self) -> EntityId {
        self.holder
    }

    /// The names it was made from.
    pub fn parents(&self) -> &[PersistentNameId] {
        &self.parents
    }

    pub(crate) fn cell(&self) -> Cell {
        let mut fields = vec![
            Value::Name(self.name),
            Value::UInt(self.op.tag()),
            Value::Bool(self.live),
            Value::Entity(self.holder),
        ];
        fields.extend(self.parents.iter().map(|parent| Value::Name(*parent)));
        cell(fields)
    }

    pub(crate) fn decode(cell: &Cell) -> Result<Self, Error> {
        match &**cell {
            [Value::Name(name), Value::UInt(op), Value::Bool(live), Value::Entity(holder), parents @ ..] => {
                Ok(Self {
                    name: *name,
                    op: LineageOp::from_tag(*op)?,
                    live: *live,
                    holder: *holder,
                    parents: parents
                        .iter()
                        .map(|parent| match parent {
                            Value::Name(parent) => Ok(*parent),
                            _ => Err(Error::Corrupt("lineage parent")),
                        })
                        .collect::<Result<_, _>>()?,
                })
            }
            _ => Err(Error::Corrupt("lineage record")),
        }
    }
}

/// The row holding `name`'s lineage: all 256 bits of the name are key bits.
pub(crate) fn lineage_key(name: PersistentNameId) -> RowKey {
    let bytes = name.to_bytes();
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
    let half = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
    let high = EntityId::new(TableId::new(half(0)), word(4), half(12));
    let low = EntityId::new(TableId::new(half(16)), word(20), half(28));
    RowKey::system(
        Scope::Branch,
        SystemCluster::Names,
        high,
        SchemaAspectId::new(0),
    )
    .with_item(low)
}

/// A name minted from its operation, parents and discriminator: equal
/// inputs mint equal names on every branch and every replay.
pub(crate) fn mint_name(
    op: LineageOp,
    parents: &[PersistentNameId],
    holder: EntityId,
    discriminator: u64,
) -> PersistentNameId {
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.name\0");
    hash.update(op.tag().to_le_bytes());
    hash.update((parents.len() as u64).to_le_bytes());
    for parent in parents {
        hash.update(parent.to_bytes());
    }
    hash.update(holder.to_le_bytes());
    hash.update(discriminator.to_le_bytes());
    PersistentNameId::from_bytes(hash.finalize().into())
}
