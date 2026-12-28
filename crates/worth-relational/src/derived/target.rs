//! Derived target identity: a declaration number, a subject entity, and an
//! optional dynamic keyed child slot (`NO_ITEM` for root targets).
use std::ops::RangeInclusive;

use worth_id::{Derivation, Domain, EntityId, TableId};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use crate::pages::{Incoming, Outgoing, PageCodec};
use crate::rows::NO_ITEM;
use crate::Error;

const FIRST_CHILD: EntityId = EntityId::new(TableId::new(1), 0, 0);
const LAST_CHILD: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

/// One derived target: `(decl, subject, child)` where `child == NO_ITEM` for
/// root targets and carries the 1-based depth in its `TableId` for dynamic
/// keyed child nodes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Target(pub(crate) u32, pub(crate) EntityId, pub(crate) EntityId);

impl Target {
    pub(crate) const fn root(decl: u32, entity: EntityId) -> Self {
        Self(decl, entity, NO_ITEM)
    }

    pub(crate) const fn child(decl: u32, entity: EntityId, child: EntityId) -> Self {
        Self(decl, entity, child)
    }

    /// Deterministically derives the child target for `(decl, entity, depth, key)`.
    pub(crate) fn slot(decl: u32, entity: EntityId, depth: u16, key: &[u8]) -> Self {
        let digest = Derivation::new(Domain::Slot)
            .fixed(b"derived-child")
            .fixed(&decl.to_le_bytes())
            .fixed(&entity.to_le_bytes())
            .fixed(&depth.to_le_bytes())
            .framed(key)
            .finish();
        let lo = u64::from_le_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ]);
        let hi = u32::from_le_bytes([digest[8], digest[9], digest[10], digest[11]]);
        let level = u32::from(depth.max(1));
        Self(decl, entity, EntityId::new(TableId::new(level), lo, hi))
    }

    pub(crate) const fn is_child(self) -> bool {
        self.2.table().get() != 0
    }

    pub(crate) fn depth(self) -> u16 {
        u16::try_from(self.2.table().get()).unwrap_or(u16::MAX)
    }

    pub(crate) const fn subtree_range(decl: u32, entity: EntityId) -> RangeInclusive<Self> {
        Self(decl, entity, NO_ITEM)..=Self(decl, entity, LAST_CHILD)
    }

    pub(crate) const fn children_range(decl: u32, entity: EntityId) -> RangeInclusive<Self> {
        Self(decl, entity, FIRST_CHILD)..=Self(decl, entity, LAST_CHILD)
    }
}

/// The targets one commit gathers. Every speculative chain forks the set and
/// it grows with the commit, so a fork shares it whole.
#[derive(Clone)]
pub(crate) struct TargetSet(PTree<Target, (), Count, HeapNodeStore>);

impl Default for TargetSet {
    fn default() -> Self {
        Self(PTree::new(HeapNodeStore::new()))
    }
}

impl TargetSet {
    pub(crate) fn contains(&self, target: &Target) -> bool {
        let Ok(found) = self.0.get(target);
        found.is_some()
    }

    pub(crate) fn insert(&mut self, target: Target) {
        // A target is touched when it wakes and again when it settles.
        if !self.contains(&target) {
            let Ok(next) = std::mem::take(&mut self.0).edit_owned([Edit::Put(target, ())]);
            self.0 = next;
        }
    }

    pub(crate) fn remove(&mut self, target: &Target) {
        if self.contains(target) {
            let Ok(next) = std::mem::take(&mut self.0).edit_owned([Edit::Remove(*target)]);
            self.0 = next;
        }
    }

    /// Every target, least first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = Target> + '_ {
        self.0.iter().map(|entry| {
            let Ok((target, ())) = entry;
            target
        })
    }
}

impl WorthBinaryValue for Target {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.target", 2)
            .__derived_field("decl", u32::FINGERPRINT)
            .__derived_field("entity", EntityId::FINGERPRINT)
            .__derived_field("child", EntityId::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4 + EntityId::WIRE_BYTES * 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.0)?;
        out.write(&self.1)?;
        out.write(&self.2)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(Self(input.read()?, input.read()?, input.read()?))
    }
}

impl PageCodec for Target {
    type Wire = Target;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(*self)
    }

    fn unwire(wire: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(wire)
    }
}
