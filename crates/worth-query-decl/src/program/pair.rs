//! The declaration of a producer that joins two indexes.

use crate::decl::WorthIndex;
use crate::program::WorthSettledRow;
use crate::{
    decl::IndexDecl, decl::LinkedInput, program::EndRef, program::JoinEnd, program::SettledDecl,
    row::FieldId,
};

/// Two entries meet when their boxes overlap inside one equal partition, or
/// when the keys of two ordered indexes are equal. Joining an index to
/// itself settles each unordered pair once.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairDecl {
    name: &'static str,
    /// Changing it settles every pair again, in a new home.
    pub version: u32,
    /// Boxes closer than this also meet. The box of the left end grows by it
    /// on every side, rounded outward.
    pub pad: Option<f64>,
    pub left: IndexDecl,
    pub right: IndexDecl,
    pub row: SettledDecl,
    /// The open fields `decide` and `detail` may read.
    pub reads: &'static [FieldId],
    pub labels: &'static [FieldId],
    /// The restricted fields only `detail` may read.
    pub detail_reads: &'static [FieldId],
    pub linked: &'static [LinkedInput],
}

impl PairDecl {
    pub const fn new<W>() -> Self
    where
        W: WorthPairProducer,
        W::Row: WorthSettledRow<Key = (EndRef<W::Left>, EndRef<W::Right>)>,
    {
        Self {
            name: W::NAME,
            version: 1,
            pad: None,
            left: W::LeftIndex::INDEX,
            right: W::RightIndex::INDEX,
            row: W::Row::SETTLED,
            reads: &[],
            labels: &[],
            detail_reads: &[],
            linked: &[],
        }
    }
    pub const fn name(&self) -> &'static str {
        self.name
    }
    pub const fn with_version(self, version: u32) -> Self {
        Self { version, ..self }
    }
    pub const fn padded(self, pad: f64) -> Self {
        Self {
            pad: Some(pad),
            ..self
        }
    }
    pub const fn reads(self, reads: &'static [FieldId]) -> Self {
        Self { reads, ..self }
    }
    pub const fn detail_reads(self, detail_reads: &'static [FieldId]) -> Self {
        Self {
            detail_reads,
            ..self
        }
    }
    pub const fn labels(self, labels: &'static [FieldId]) -> Self {
        Self { labels, ..self }
    }
    pub const fn linked(self, linked: &'static [LinkedInput]) -> Self {
        Self { linked, ..self }
    }
    /// Whether both ends come from the same rows, so neither side is
    /// meaningfully the left one.
    pub fn joins_itself(&self) -> bool {
        self.left.on() == self.right.on()
    }
}

// v2-guard: law-trait
pub trait WorthPairProducer:
    super::settled::WitnessedProducer + crate::program::WorthReadSet + Sized
{
    const PAIRS: PairDecl;
    type Detail: crate::program::WorthReadSet;
    type Left: JoinEnd;
    type Right: JoinEnd;
    type LeftIndex: WorthIndex<On = Self::Left>;
    type RightIndex: WorthIndex<On = Self::Right>;
    type Row: WorthSettledRow;
}
