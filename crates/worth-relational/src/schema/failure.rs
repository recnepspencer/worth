//! Platform failures are disjoint from a producer's domain refusal.
use worth_exec::ExecutionStop;
use worth_id::EntityId;

use super::Refusal;

/// A producer or its declaration violated a platform contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProducerDefect {
    Undeclared,
    OutOfOrder,
    OutsideClass,
    MissingRow,
    InvalidEmission,
    RefusalTooLarge { bytes: usize },
    LocalStopEscaped,
    Codec,
}

/// An attempt interrupted before producing an answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop {
    Execution(ExecutionStop),
    Storage,
}

/// Where a derived output is declared: its producer, or the row and field a
/// formula computes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
// v2-guard: plain-data
pub struct ProducerLabel {
    pub producer: &'static str,
    pub field: Option<&'static str>,
}

/// The domain refusal of one output, under the producer that made it.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct RefusedProducer {
    pub label: ProducerLabel,
    pub version: u16,
    pub subject: EntityId,
    pub refusal: Refusal,
    /// Only populated for the reader whose author check succeeded.
    pub shown: Option<String>,
}
