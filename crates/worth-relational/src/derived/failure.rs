//! Platform failures are disjoint from a producer's domain refusal.
use worth_exec::ExecutionStop;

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
