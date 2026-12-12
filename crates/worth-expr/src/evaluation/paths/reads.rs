//! What one evaluation read: read kinds ordered by strength, steps below an
//! operand, and the sorted reads an evaluation reports.

use std::cmp::Ordering;

use super::super::value::{key_order, ExpressionValue};

/// What an evaluation learned about one operand path.
///
/// Kinds are ordered by strength; a stronger read covers a weaker one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExpressionReadKind {
    /// Whether an optional value, or a map key, is present.
    Presence,
    /// The membership and order of a list's first `n` elements, which
    /// exist: a short-circuited scan examined only that prefix.
    Prefix(u64),
    /// The complete membership and order of a list or a map's key set.
    Length,
    /// The whole value.
    Value,
}

/// One step below an operand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExpressionPathStep {
    /// A record field, by index in schema order.
    Field(u32),
    /// A list element, by position.
    Element(u64),
    /// A map entry, by key.
    Key(ExpressionValue),
}

impl ExpressionPathStep {
    fn rank(&self) -> u8 {
        match self {
            Self::Field(_) => 0,
            Self::Element(_) => 1,
            Self::Key(_) => 2,
        }
    }
}

impl Ord for ExpressionPathStep {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Field(a), Self::Field(b)) => a.cmp(b),
            (Self::Element(a), Self::Element(b)) => a.cmp(b),
            (Self::Key(a), Self::Key(b)) => key_order(a, b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

impl PartialOrd for ExpressionPathStep {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One consumed operand path and the strongest kind of read it received.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpressionRead {
    pub(super) operand: Box<str>,
    pub(super) path: Box<[ExpressionPathStep]>,
    pub(super) kind: ExpressionReadKind,
}

impl ExpressionRead {
    pub fn operand(&self) -> &str {
        &self.operand
    }

    pub fn path(&self) -> &[ExpressionPathStep] {
        &self.path
    }

    pub fn kind(&self) -> ExpressionReadKind {
        self.kind
    }
}

/// What one evaluation actually read, sorted by operand then path.
///
/// Descriptive evidence of the reads, not an owner receipt: owners decide
/// what it proves about their snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpressionConsumption {
    pub(super) reads: std::sync::Arc<[ExpressionRead]>,
}

impl ExpressionConsumption {
    pub fn reads(&self) -> &[ExpressionRead] {
        &self.reads
    }
}
