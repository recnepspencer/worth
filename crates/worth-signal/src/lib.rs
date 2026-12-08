#![forbid(unsafe_code)]

//! A pure, zero-I/O reactive kernel: derived values that track exactly what
//! they read, settle glitch-free, and stay cheap to keep current.
//!
//! ```
//! use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
//! use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
//! use worth_signal::{Batch, FreshNode, Graph};
//!
//! let work = Work::new(ExecutionRequestPolicy::Serial, ExecutionBudget::new(None, None), CancellationSource::new().token());
//! let stamp = |seq| Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq));
//! let mut graph: Graph<u64, i64> = Graph::new();
//! let price = graph.add_input(10)?;
//! let doubled = graph.add(FreshNode::new(move |reads| Ok(reads.get(price)? * 2)))?;
//! graph.settle_eager(&work)?;
//!
//! let mut batch = Batch::new();
//! batch.set(price, 21);
//! graph.commit(stamp(1), batch)?;
//! assert_eq!(graph.settle_eager(&work)?.changed(), [doubled]);
//! assert_eq!(graph.peek(doubled)?, Some(&42));
//! # Ok::<(), worth_signal::Error>(())
//! ```

mod delivery;
mod error;
mod graph;
mod kernel;
mod obligation;
mod time;

pub use delivery::{Delivery, DeliveryWindow, SubscriberId, Wakes};
pub use error::Error;
pub use graph::{
    AspectMask, Batch, Cause, Condition, EvaluationMode, Explanation, FreshNode, Graph,
    HistoryNode, Invalidation, InvalidationCost, NodeId, NodeSpec, Pending, Reading, Reads,
    RecipeId, SettleReport, Settlement, SourceId, TierTwoCache,
};
pub use obligation::{
    AsyncPolicy, AttemptId, Backoff, Command, Event, ObligationId, ObligationParts,
    ObligationTable, Outcome, Phase, RetryPolicy, Serving, Supersede, WaiterId,
};
pub use time::{Decision, Gate, MissedTicks, Temporal, TemporalState, Tick, TickSpan};
