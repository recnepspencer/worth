//! An encoded answer with everything needed to tell whether it still stands.
use super::stored::{Demand, Input};
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::CommitId;
use worth_relational::RecordedReads;
use worth_value::Value;

/// The producing commit distinguishes reuse after a footprint advance.
pub(crate) struct Cached {
    /// Identity of this admission, distinct even for a fork sharing all its data.
    pub(crate) identity: Arc<()>,
    pub(crate) outside: std::sync::OnceLock<super::resident::Outside>,
    /// Its number on the store's clock when it was computed here. An answer
    /// read back from a durable memo has none.
    pub(crate) publication: Option<u64>,
    pub(crate) from: CommitId,
    pub(crate) value: Arc<Value>,
    pub(crate) reads: Arc<RecordedReads>,
    pub(crate) witnesses: Arc<BTreeSet<Witness>>,
    pub(crate) inputs: Arc<BTreeSet<Input>>,
    pub(crate) demand: Demand,
    /// What it demanded itself. One read back from its slot names none: they
    /// were saved with it.
    pub(crate) demands: Arc<BTreeSet<Demand>>,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Witness {
    pub entity: worth_id::EntityId,
    pub scope: worth_id::ScopeKey,
    pub needed: (u64, Vec<u64>),
}
impl Witness {
    pub(crate) fn units(&self) -> usize {
        (40 + 8 * self.needed.1.len()).div_ceil(64)
    }
}
impl Cached {
    /// This answer admitted at `commit`, whose rows were found to give it.
    pub(crate) fn at(&self, commit: CommitId) -> Self {
        Self {
            identity: Default::default(),
            outside: Default::default(),
            publication: None,
            from: commit,
            value: self.value.clone(),
            reads: self.reads.clone(),
            witnesses: self.witnesses.clone(),
            inputs: self.inputs.clone(),
            demand: self.demand,
            demands: self.demands.clone(),
        }
    }
    pub(crate) fn units(&self) -> usize {
        self.reads.units()
            + self.witnesses.iter().map(Witness::units).sum::<usize>()
            + Input::units(self.inputs.len())
            + Demand::units(self.demands.len())
    }
}
