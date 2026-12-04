use serde::{Deserialize, Serialize};

use crate::execution::denial_cause::RelationalExecutionDenialCause;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncomingRelationAggregateOp {
    SumI64,
    Count,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomingRelationAggregate {
    pub value: i64,
    pub source_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncomingRelationAggregateDenial {
    SnapshotUnavailable,
    IndexUnavailable,
    AmbiguousSourceRelation,
    InvalidScalar,
    ArithmeticOverflow,
    ProjectionWorkLimit,
    SourceCountOverflow,
    Execution(RelationalExecutionDenialCause),
}

/// The reversible exact total and refusal counts for one target. Keeping the
/// total exact allows a previously overflowing target to recover by delta.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingRelationAggregateState {
    pub sum: i128,
    pub sources: u64,
    pub ambiguous: u64,
    pub invalid: u64,
}

impl IncomingRelationAggregateState {
    pub fn push_signed(&mut self, value: i64) -> Option<()> {
        let sources = self.sources.checked_add(1)?;
        self.sum = self.sum.checked_add(i128::from(value))?;
        self.sources = sources;
        Some(())
    }

    pub fn evaluate(
        self,
        op: IncomingRelationAggregateOp,
    ) -> Result<IncomingRelationAggregate, IncomingRelationAggregateDenial> {
        use IncomingRelationAggregateDenial as Denial;
        if self.ambiguous != 0 {
            return Err(Denial::AmbiguousSourceRelation);
        }
        if self.invalid != 0 {
            return Err(Denial::InvalidScalar);
        }
        let total = match op {
            IncomingRelationAggregateOp::SumI64 => self.sum,
            IncomingRelationAggregateOp::Count => i128::from(self.sources),
        };
        Ok(IncomingRelationAggregate {
            value: i64::try_from(total).map_err(|_| Denial::ArithmeticOverflow)?,
            source_count: self.sources,
        })
    }
}
