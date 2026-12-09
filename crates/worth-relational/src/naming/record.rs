//! One name's lineage record and where it lives. The record is the name's
//! persisted birth event (every grammar input, so the name can be minted
//! again and checked) plus its current state: holder, liveness, the
//! operation that last changed it, and the names it came from and went to.
//! Records and the holder index are branch rows of the one row tree, so
//! naming forks, rewinds, checkpoints and merges with the branch.

use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::{InlineBytes, PersistentNameId, Value};

use super::name::{Grammar, NameHolder, RelationEdge};
use crate::rows::{cell, Cell, RowKey, Scope, SystemCluster};
use crate::Error;

/// How a name came to be, or what last happened to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineageOp {
    Create,
    /// Kept across an edit of its holder, possibly by a new holder, or
    /// reminted in the commit that retired it.
    Preserve,
    /// Made by splitting a name into parts, or kept by one part.
    Split,
    /// Made by merging names into one, or kept as the merge's keeper.
    Merge,
    Retire,
    /// Reminted after an earlier commit retired it.
    Restore,
}

impl LineageOp {
    const ALL: [Self; 6] = [
        Self::Create,
        Self::Preserve,
        Self::Split,
        Self::Merge,
        Self::Retire,
        Self::Restore,
    ];

    fn tag(self) -> u64 {
        Self::ALL.iter().position(|op| *op == self).unwrap_or(0) as u64
    }

    /// Whether the operation changes lineage structure rather than
    /// amending the holder.
    pub(crate) fn is_structural(self) -> bool {
        !matches!(self, Self::Preserve)
    }
}

/// One name's lineage record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Record {
    pub(crate) name: PersistentNameId,
    pub(crate) kind: u8,
    pub(crate) op: LineageOp,
    pub(crate) live: bool,
    pub(crate) holder: NameHolder,
    pub(crate) scheme: u32,
    pub(crate) occurrence: [u8; 32],
    pub(crate) roles: Vec<u32>,
    pub(crate) discriminator: u64,
    /// Sorted, distinct.
    pub(crate) parents: Vec<PersistentNameId>,
    pub(crate) successors: Vec<PersistentNameId>,
    /// The branch clock of the commit that last retired it; 0 if never.
    pub(crate) retired: u64,
    /// A group's member entity names, sorted; empty otherwise.
    pub(crate) members: Vec<PersistentNameId>,
    pub(crate) anchor: Option<PersistentNameId>,
    /// The scopes the holder's entities were last placed in (an edge's
    /// source, then its target), by which an audience's sight of a name
    /// is decided once its holder is gone.
    pub(crate) scopes: Vec<ScopeKey>,
}

impl Record {
    /// Whether the persisted birth inputs mint exactly this name.
    pub(crate) fn is_born(&self) -> bool {
        Grammar {
            kind: self.kind,
            scheme: self.scheme,
            occurrence: &self.occurrence,
            roles: &self.roles,
            parents: &self.parents,
            discriminator: self.discriminator,
        }
        .mint()
            == self.name
    }

    /// The producer role a group was born with: its role path's last role.
    pub(crate) fn role(&self) -> u32 {
        self.roles.last().copied().unwrap_or(0)
    }

    pub(crate) fn cell(&self) -> Cell {
        let mut out = vec![
            Value::Name(self.name),
            Value::UInt(u64::from(self.kind)),
            Value::UInt(self.op.tag()),
            Value::Bool(self.live),
        ];
        match self.holder {
            NameHolder::Entity(entity) => out.extend([Value::UInt(0), Value::Entity(entity)]),
            NameHolder::Relation(edge) => out.extend([
                Value::UInt(1),
                Value::UInt(u64::from(edge.relation())),
                Value::Entity(edge.from()),
                Value::Entity(edge.to()),
            ]),
            NameHolder::Group => out.push(Value::UInt(2)),
        }
        out.extend([
            Value::UInt(u64::from(self.scheme)),
            Value::Bytes(InlineBytes::from_array(&self.occurrence)),
            Value::UInt(self.discriminator),
            Value::UInt(self.retired),
        ]);
        out.push(Value::UInt(self.roles.len() as u64));
        out.extend(self.roles.iter().map(|role| Value::UInt(u64::from(*role))));
        for list in [&self.parents, &self.successors, &self.members] {
            out.push(Value::UInt(list.len() as u64));
            out.extend(list.iter().map(|name| Value::Name(*name)));
        }
        out.push(self.anchor.map_or(Value::Bool(false), Value::Name));
        out.push(Value::UInt(self.scopes.len() as u64));
        out.extend(self.scopes.iter().map(|scope| Value::UInt(scope.get())));
        cell(out)
    }

    pub(crate) fn decode(cell: &Cell) -> Result<Self, Error> {
        let mut at = Reader {
            fields: cell,
            at: 0,
        };
        let name = at.name()?;
        let kind = u8::try_from(at.uint()?).map_err(|_| corrupt())?;
        let op = *LineageOp::ALL
            .get(at.uint()? as usize)
            .ok_or_else(corrupt)?;
        let live = matches!(at.next()?, Value::Bool(true));
        let holder = match at.uint()? {
            0 => NameHolder::Entity(at.entity()?),
            1 => {
                let relation = u32::try_from(at.uint()?).map_err(|_| corrupt())?;
                NameHolder::Relation(RelationEdge::new(relation, at.entity()?, at.entity()?))
            }
            2 => NameHolder::Group,
            _ => return Err(corrupt()),
        };
        let scheme = u32::try_from(at.uint()?).map_err(|_| corrupt())?;
        let occurrence = match at.next()? {
            Value::Bytes(bytes) => bytes.as_bytes().try_into().map_err(|_| corrupt())?,
            _ => return Err(corrupt()),
        };
        let (discriminator, retired) = (at.uint()?, at.uint()?);
        let roles = (0..at.uint()?)
            .map(|_| u32::try_from(at.uint()?).map_err(|_| corrupt()))
            .collect::<Result<_, _>>()?;
        let mut lists = [Vec::new(), Vec::new(), Vec::new()];
        for list in &mut lists {
            *list = (0..at.uint()?)
                .map(|_| at.name())
                .collect::<Result<_, _>>()?;
        }
        let anchor = match at.next()? {
            Value::Name(anchor) => Some(*anchor),
            _ => None,
        };
        let scopes = (0..at.uint()?)
            .map(|_| at.uint().map(ScopeKey::new))
            .collect::<Result<_, _>>()?;
        let [parents, successors, members] = lists;
        Ok(Self {
            name,
            kind,
            op,
            live,
            holder,
            scheme,
            occurrence,
            roles,
            discriminator,
            parents,
            successors,
            retired,
            members,
            anchor,
            scopes,
        })
    }
}

fn corrupt() -> Error {
    Error::Corrupt("lineage record")
}

struct Reader<'a> {
    fields: &'a [Value],
    at: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<&Value, Error> {
        let value = self.fields.get(self.at).ok_or_else(corrupt)?;
        self.at += 1;
        Ok(value)
    }

    fn uint(&mut self) -> Result<u64, Error> {
        match self.next()? {
            Value::UInt(value) => Ok(*value),
            _ => Err(corrupt()),
        }
    }

    fn name(&mut self) -> Result<PersistentNameId, Error> {
        match self.next()? {
            Value::Name(name) => Ok(*name),
            _ => Err(corrupt()),
        }
    }

    fn entity(&mut self) -> Result<EntityId, Error> {
        match self.next()? {
            Value::Entity(entity) => Ok(*entity),
            _ => Err(corrupt()),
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

/// The holder-index row of `holder`, naming the live name it holds; a
/// group has none.
pub(crate) fn holder_key(holder: NameHolder) -> Option<RowKey> {
    match holder {
        NameHolder::Entity(entity) => Some(RowKey::system(
            Scope::Branch,
            SystemCluster::NameHolders,
            entity,
            SchemaAspectId::new(0),
        )),
        NameHolder::Relation(edge) => Some(
            RowKey::system(
                Scope::Branch,
                SystemCluster::EdgeNames,
                edge.from(),
                SchemaAspectId::new(edge.relation()),
            )
            .with_item(edge.to()),
        ),
        NameHolder::Group => None,
    }
}

/// The name a holder-index row points at.
pub(crate) fn held_name(cell: &Cell) -> Result<PersistentNameId, Error> {
    match &**cell {
        [Value::Name(name)] => Ok(*name),
        _ => Err(Error::Corrupt("holder index row")),
    }
}

pub(crate) fn holder_cell(name: PersistentNameId) -> Cell {
    cell(vec![Value::Name(name)])
}

/// Whether `key` holds a lineage record.
pub(crate) fn is_lineage_row(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Names.id()
}
