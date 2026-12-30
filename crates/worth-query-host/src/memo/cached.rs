//! An encoded answer with everything needed to tell whether it still stands.
use super::stored::{Demand, Input};
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::{CommitId, EntityId};
use worth_relational::RecordedReads;
use worth_value::Value;

/// The producing commit distinguishes reuse after a footprint advance.
pub(crate) struct Cached {
    pub(crate) direct: Option<Arc<worth_relational::DirectDisclosure>>,
    /// Identity of this admission, distinct even for a fork sharing all its data.
    pub(crate) identity: Arc<worth_home::MemoResidency>,
    pub(crate) outside: std::sync::OnceLock<super::resident::Outside>,
    /// Its number on the store's clock when it was computed here. An answer
    /// read back from a durable memo has none.
    pub(crate) publication: Option<u64>,
    pub(crate) from: CommitId,
    pub(crate) value: Arc<Value>,
    pub(crate) reads: Arc<RecordedReads>,
    pub(crate) witnesses: Arc<BTreeSet<Witness>>,
    pub(crate) deadline_rows: Arc<BTreeSet<EntityId>>,
    pub(crate) inputs: Arc<BTreeSet<Input>>,
    pub(crate) demand: Demand,
    pub(crate) demands: Demands,
}

/// What an answer demanded itself. It may be saved only along with all of it.
#[derive(Clone)]
pub(crate) enum Demands {
    /// Each by name, to be found again. A leaf has none.
    Named(Arc<BTreeSet<Demand>>),
    /// Some, for the slot it was read back from or for another branch's.
    /// Only running it again names them for the slot it is wanted in.
    Unnamed,
}

impl Demands {
    pub(crate) fn unnamed_if(any: bool) -> Self {
        match any {
            true => Self::Unnamed,
            false => Self::Named(Default::default()),
        }
    }
    pub(crate) fn any(&self) -> bool {
        self.named().is_none_or(|named| !named.is_empty())
    }
    pub(crate) fn named(&self) -> Option<&BTreeSet<Demand>> {
        match self {
            Self::Named(named) => Some(named),
            Self::Unnamed => None,
        }
    }
}
pub(crate) use worth_relational::MemoWitness as Witness;
impl Cached {
    /// This answer admitted at `commit`, whose rows were found to give it.
    pub(crate) fn at(&self, commit: CommitId) -> Self {
        Self {
            identity: Default::default(),
            direct: self.direct.clone(),
            outside: Default::default(),
            publication: None,
            from: commit,
            value: self.value.clone(),
            reads: self.reads.clone(),
            witnesses: self.witnesses.clone(),
            deadline_rows: self.deadline_rows.clone(),
            inputs: self.inputs.clone(),
            demand: self.demand,
            demands: self.demands.clone(),
        }
    }
    /// Charge each admission the full shared atomic encoding. Forks may
    /// outlive one another, so neither depends on the other's reservation.
    pub(crate) fn answer_bytes(&self) -> usize {
        let Value::Bytes(bytes) = self.value.as_ref() else {
            return usize::MAX;
        };
        bytes.as_bytes().len()
    }
    pub(crate) fn units(&self) -> usize {
        self.reads.units()
            + self.direct.as_ref().map_or(0, |own| {
                own.deadlines.len() + own.witnesses.iter().map(Witness::units).sum::<usize>()
            })
            + self.deadline_rows.len()
            + self.witnesses.iter().map(Witness::units).sum::<usize>()
            + Input::units(self.inputs.len())
            + Demand::units(self.demands.named().map_or(0, BTreeSet::len))
    }
}
