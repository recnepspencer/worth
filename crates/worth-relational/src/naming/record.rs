//! One name's lineage record and where it lives. The record is the name's
//! persisted birth event (every grammar input, so the name can be minted
//! again and checked) plus its current state (live on a holder, or retired
//! keeping its last holder), the operation that last changed it, and the
//! names it came from and went to.
//! Records and the holder index are branch rows of the one row tree, so
//! naming forks, rewinds, checkpoints and merges with the branch.

use std::collections::{BTreeMap, BTreeSet};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, ScopeKey};
use worth_value::{InlineBytes, PersistentNameId, Value};

use super::name::{Discriminator, Grammar, NameHolder, RelationEdge};
use crate::rows::{cell, key_entities, RowKey, Scope, StoredCell, SystemCluster};
use crate::Error;
use worth_schema::SplitKey;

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

    /// The op's position in [`Self::ALL`], its persisted tag.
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

    /// Whether the operation changes lineage structure rather than
    /// amending the holder.
    pub(super) fn is_structural(self) -> bool {
        !matches!(self, Self::Preserve)
    }
}

/// Whether a name is live, and on what holder. A retired name keeps the
/// holder it last had: a restore returns it there, and an audience's sight
/// of it is decided by where that holder was last placed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameState {
    Live { holder: NameHolder },
    Retired { last_holder: NameHolder },
}

impl NameState {
    /// The holder the name has now, or last had if retired.
    pub fn holder(self) -> NameHolder {
        match self {
            Self::Live { holder }
            | Self::Retired {
                last_holder: holder,
            } => holder,
        }
    }

    pub(crate) fn is_live(self) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Retired { .. } => false,
        }
    }
}

/// The exact prior pool slot a producer named when it split this child.
/// Subject identity is deliberately absent. Sides may live on other subjects.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SplitOrigin {
    pub(crate) output: SchemaAspectId,
    pub(crate) parent: InlineBytes,
}

/// The key that selected each parent at mint. A later plan can restate
/// those slots after the parent rows themselves have gone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MergeOrigin {
    pub(crate) output: SchemaAspectId,
    pub(crate) parents: BTreeMap<PersistentNameId, InlineBytes>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EmittedOrigin {
    Split(SplitOrigin),
    Merge(MergeOrigin),
}

/// One name's lineage record.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Record {
    pub name: PersistentNameId,
    pub(crate) kind: u8,
    pub(crate) op: LineageOp,
    pub state: NameState,
    pub(crate) scheme: u32,
    pub(crate) occurrence: [u8; 32],
    pub(crate) roles: Vec<u32>,
    pub(crate) discriminator: Discriminator,
    /// Sorted, distinct.
    pub(crate) parents: Vec<PersistentNameId>,
    /// The names it split or merged into; a live name keeps those of a
    /// split it survived, and a restored name those of its earlier life.
    pub successors: Vec<PersistentNameId>,
    /// The branch clock of the commit that last retired it; 0 if never. A
    /// restored live name keeps it.
    pub(crate) retired: u64,
    /// A group's member entity names, sorted; empty otherwise.
    pub(crate) members: Vec<PersistentNameId>,
    pub(crate) anchor: Option<PersistentNameId>,
    /// The scopes the holder's entities were last placed in (an edge's
    /// source, then its target), by which an audience's sight of a name
    /// is decided once its holder is gone.
    pub(crate) scopes: Vec<ScopeKey>,
    /// A class child can lose its inheritance edge at retirement.
    pub(crate) owner: Option<EntityId>,
    pub(crate) origin: Option<EmittedOrigin>,
}

impl Record {
    pub fn owner(&self) -> Option<EntityId> {
        self.owner
    }

    pub(crate) fn split_origin(&self) -> Option<&SplitOrigin> {
        match &self.origin {
            Some(EmittedOrigin::Split(origin)) => Some(origin),
            Some(EmittedOrigin::Merge(_)) | None => None,
        }
    }

    /// Check the requested identity and kind against the persisted birth.
    pub(crate) fn verifies(&self, kind: u8, name: PersistentNameId) -> bool {
        if self.kind != kind || self.name != name {
            return false;
        }
        Grammar {
            kind: self.kind,
            scheme: self.scheme,
            occurrence: &self.occurrence,
            roles: &self.roles,
            parents: &self.parents,
            discriminator: self.discriminator.clone(),
        }
        .mint()
            == self.name
    }

    /// Retires the name by `op` at branch clock `clock`, keeping the holder
    /// it last had.
    pub(crate) fn retire(&mut self, op: LineageOp, clock: u64) {
        self.state = NameState::Retired {
            last_holder: self.state.holder(),
        };
        (self.op, self.retired) = (op, clock);
    }

    /// The producer role a group was born with: its role path's last role.
    pub(crate) fn role(&self) -> u32 {
        self.roles.last().copied().unwrap_or(0)
    }

    pub(crate) fn cell(&self) -> StoredCell {
        let (live, holder) = match self.state {
            NameState::Live { holder } => (true, holder),
            NameState::Retired { last_holder } => (false, last_holder),
        };
        let mut out = vec![
            Value::name(self.name),
            Value::UInt(u64::from(self.kind)),
            Value::UInt(self.op.tag()),
            Value::Bool(live),
        ];
        match holder {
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
        ]);
        match &self.discriminator {
            Discriminator::Finite(word) => out.push(Value::UInt(*word)),
            Discriminator::Typed(side) => out.extend([
                Value::Bytes(side.context.clone()),
                Value::Bytes(side.column.clone()),
            ]),
        }
        out.push(Value::UInt(self.retired));
        out.push(Value::UInt(usize_to_u64(self.roles.len())));
        out.extend(self.roles.iter().map(|role| Value::UInt(u64::from(*role))));
        for list in [&self.parents, &self.successors, &self.members] {
            out.push(Value::UInt(usize_to_u64(list.len())));
            out.extend(list.iter().map(|name| Value::name(*name)));
        }
        out.push(self.anchor.map_or(Value::Bool(false), Value::name));
        out.push(Value::UInt(usize_to_u64(self.scopes.len())));
        out.extend(self.scopes.iter().map(|scope| Value::UInt(scope.get())));
        out.extend(self.owner.map(Value::Entity));
        // One key per parent in the same order as the grammar's name IDs.
        match &self.origin {
            Some(EmittedOrigin::Split(origin)) => out.extend([
                Value::UInt(u64::from(origin.output.get())),
                Value::Bytes(origin.parent.clone()),
            ]),
            Some(EmittedOrigin::Merge(origin)) => {
                out.push(Value::UInt(u64::from(origin.output.get())));
                out.extend(origin.parents.values().cloned().map(Value::Bytes));
            }
            None => {}
        }
        cell(out)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let mut at = Reader {
            fields: cell.fields()?,
            at: 0,
        };
        let name = at.name()?;
        let kind = u8::try_from(at.uint()?).map_err(|_| corrupt())?;
        let op = usize::try_from(at.uint()?)
            .ok()
            .and_then(|tag| LineageOp::ALL.get(tag).copied())
            .ok_or_else(corrupt)?;
        let live = matches!(at.next()?, Value::Bool(true));
        let holder = match at.uint()? {
            0 => NameHolder::Entity(at.entity()?),
            1 => {
                let relation = at.word()?;
                NameHolder::Relation(RelationEdge::new(relation, at.entity()?, at.entity()?))
            }
            2 => NameHolder::Group,
            _ => return Err(corrupt()),
        };
        let state = if live {
            NameState::Live { holder }
        } else {
            NameState::Retired {
                last_holder: holder,
            }
        };
        let scheme = at.word()?;
        let Value::Bytes(occurrence) = at.next()? else {
            return Err(corrupt());
        };
        let occurrence = occurrence.as_bytes().try_into().map_err(|_| corrupt())?;
        let discriminator = at.discriminator(scheme)?;
        let retired = at.uint()?;
        let roles = at.list(Reader::word)?;
        let parents = at.list(Reader::name)?;
        // Fields are read in the order they are stored.
        Ok(Self {
            name,
            kind,
            op,
            state,
            scheme,
            occurrence,
            discriminator,
            retired,
            roles,
            successors: at.list(Reader::name)?,
            members: at.list(Reader::name)?,
            anchor: if let Value::Name(anchor) = at.next()? {
                Some(**anchor)
            } else {
                None
            },
            scopes: at.list(|at| at.uint().map(ScopeKey::__from_raw_storage))?,
            owner: matches!(at.fields.get(at.at), Some(Value::Entity(_)))
                .then(|| at.entity())
                .transpose()?,
            origin: at.origin(&parents)?,
            parents,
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
        let Value::UInt(value) = self.next()? else {
            return Err(corrupt());
        };
        Ok(*value)
    }

    fn word(&mut self) -> Result<u32, Error> {
        u32::try_from(self.uint()?).map_err(|_| corrupt())
    }

    fn list<T>(&mut self, read: impl Fn(&mut Self) -> Result<T, Error>) -> Result<Vec<T>, Error> {
        (0..self.uint()?).map(|_| read(self)).collect()
    }

    fn origin(&mut self, names: &[PersistentNameId]) -> Result<Option<EmittedOrigin>, Error> {
        if self.at == self.fields.len() {
            return Ok(None);
        }
        let output = SchemaAspectId::new(self.word()?);
        let keys = self.fields.get(self.at..).ok_or_else(corrupt)?;
        if keys.len() != names.len() || names.is_empty() {
            return Err(corrupt());
        }
        if let [Value::Bytes(parent)] = keys {
            return Ok(Some(EmittedOrigin::Split(SplitOrigin {
                output,
                parent: parent.clone(),
            })));
        }
        let mut parents = BTreeMap::new();
        let mut distinct = BTreeSet::new();
        for (&name, key) in names.iter().zip(keys) {
            let Value::Bytes(key) = key else {
                return Err(corrupt());
            };
            if !distinct.insert(key) || parents.insert(name, key.clone()).is_some() {
                return Err(corrupt());
            }
        }
        Ok(Some(EmittedOrigin::Merge(MergeOrigin { output, parents })))
    }

    fn discriminator(&mut self, scheme: u32) -> Result<Discriminator, Error> {
        let field = self.next()?;
        if let Value::UInt(word) = field {
            return Ok(Discriminator::Finite(*word));
        }
        let Value::Bytes(context) = field else {
            return Err(corrupt());
        };
        let context = context.clone();
        let Value::Bytes(column) = self.next()? else {
            return Err(corrupt());
        };
        if !(9..=crate::SplitLabel::MAX_COLUMN).contains(&column.len()) {
            return Err(corrupt());
        }
        Ok(Discriminator::Typed(SplitKey {
            scheme,
            context,
            column: column.clone(),
        }))
    }

    fn name(&mut self) -> Result<PersistentNameId, Error> {
        let Value::Name(name) = self.next()? else {
            return Err(corrupt());
        };
        Ok(**name)
    }

    fn entity(&mut self) -> Result<EntityId, Error> {
        let Value::Entity(entity) = self.next()? else {
            return Err(corrupt());
        };
        Ok(*entity)
    }
}

/// The row holding `name`'s lineage: all 256 bits of the name are key bits.
pub fn lineage_key(name: PersistentNameId) -> RowKey {
    let (high, low) = key_entities(name.to_bytes());
    RowKey::system(SystemCluster::Names, high, SchemaAspectId::new(0)).with_item(low)
}

/// The holder-index row of `holder`, naming the live name it holds; a
/// group has none.
pub(crate) fn holder_key(holder: NameHolder) -> Option<RowKey> {
    match holder {
        NameHolder::Entity(entity) => Some(RowKey::system(
            SystemCluster::NameHolders,
            entity,
            SchemaAspectId::new(0),
        )),
        NameHolder::Relation(edge) => Some(
            RowKey::system(
                SystemCluster::EdgeNames,
                edge.from(),
                SchemaAspectId::new(edge.relation()),
            )
            .with_item(edge.to()),
        ),
        NameHolder::Group => None,
    }
}

/// Whether `key` holds a lineage record.
pub fn is_lineage_row(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Names.id()
}
