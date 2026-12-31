//! An encoded answer with everything needed to tell whether it still stands.
use super::stored::{Demand, Input};
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::{CommitId, Derivation, Domain};
use worth_relational::RecordedReads;
use worth_value::Value;

/// The producing commit distinguishes reuse after a footprint advance.
// v2-guard: plain-data
pub struct Cached {
    /// What it answers for itself, where it also answers for those it asked.
    pub direct: Option<Arc<worth_relational::DirectDisclosure>>,
    /// Identity of this admission, distinct even for a fork sharing all its data.
    pub identity: Arc<()>,
    pub outside: std::sync::OnceLock<super::resident::Outside>,
    pub from: CommitId,
    pub value: Arc<Value>,
    pub reads: Arc<RecordedReads>,
    pub witnesses: Arc<BTreeSet<Witness>>,
    pub deadline_sources: Arc<BTreeSet<worth_relational::MemoDeadline>>,
    pub inputs: Arc<BTreeSet<Input>>,
    pub demand: Demand,
}

pub use worth_relational::MemoWitness as Witness;
impl Cached {
    /// Names the answer alone, whatever it was computed from.
    pub fn digest(&self) -> [u8; 32] {
        let answer = if let Value::Bytes(bytes) = self.value.as_ref() {
            bytes.as_bytes()
        } else {
            &[]
        };
        Derivation::new(Domain::Memo).framed(answer).finish()
    }
    /// Whether it was given answers of its own.
    pub fn asks(&self) -> bool {
        self.direct.is_some()
    }
    /// This answer admitted at `commit`, whose rows were found to give it.
    pub fn at(&self, commit: CommitId) -> Self {
        Self {
            identity: Default::default(),
            direct: self.direct.clone(),
            outside: Default::default(),
            from: commit,
            value: self.value.clone(),
            reads: self.reads.clone(),
            witnesses: self.witnesses.clone(),
            deadline_sources: self.deadline_sources.clone(),
            inputs: self.inputs.clone(),
            demand: self.demand,
        }
    }
    /// Charge each admission the full shared atomic encoding. Forks may
    /// outlive one another, so neither depends on the other's reservation.
    pub fn answer_bytes(&self) -> usize {
        let Value::Bytes(bytes) = self.value.as_ref() else {
            return usize::MAX;
        };
        bytes.as_bytes().len()
    }
    pub fn units(&self) -> usize {
        self.reads.units()
            + self.direct.as_ref().map_or(0, |own| {
                own.deadlines
                    .iter()
                    .map(worth_relational::MemoDeadline::units)
                    .sum::<usize>()
                    + own.witnesses.iter().map(Witness::units).sum::<usize>()
            })
            + self
                .deadline_sources
                .iter()
                .map(worth_relational::MemoDeadline::units)
                .sum::<usize>()
            + self.witnesses.iter().map(Witness::units).sum::<usize>()
            + Input::units(self.inputs.len())
    }
}
