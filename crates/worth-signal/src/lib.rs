#![forbid(unsafe_code)]

//! A pure, zero-I/O reactive kernel: derived values that track exactly what
//! they read, settle glitch-free, and stay cheap to keep current. Async
//! nodes live in the same graph: the graph tells the host what to start and
//! cancel, and the host reports results back as commits.
//!
//! ```
//! use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
//! use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
//! use worth_signal::{AsyncNode, AsyncPolicy, Batch, Command, Completion, FreshNode, Graph, Serving};
//!
//! let work = Work::new(ExecutionRequestPolicy::Serial, ExecutionBudget::new(None, None), CancellationSource::new().token());
//! let mut graph: Graph<u64, i64> = Graph::new();
//! let price = graph.add_input(10)?;
//! let quote = graph.add(AsyncNode::new(AsyncPolicy::once(), move |reads| Ok(reads.get(price)? * 2)))?;
//! let shown = graph.add(FreshNode::new(move |reads| match reads.serving(quote)? {
//!     Serving::Ready(quoted) => Ok(*quoted),
//!     _ => Ok(-1),
//! }))?;
//! let [Command::Start { attempt, request: 20, .. }] = *graph.settle_eager(&work)?.commands() else { panic!() };
//!
//! let mut batch = Batch::new();
//! batch.complete(quote, attempt, Completion::Succeeded(25));
//! graph.commit(Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1)), batch)?;
//! assert_eq!(graph.settle_eager(&work)?.changed(), [quote, shown]);
//! assert_eq!(graph.peek(shown)?, Some(&25));
//! # Ok::<(), worth_signal::Error>(())
//! ```

mod delivery;
mod error;
mod graph;
mod kernel;
mod time;

pub use delivery::{Delivery, DeliveryWindow, DirtySignal, SubscriberId, Wakes};
pub use error::Error;
pub use graph::{
    AsyncNode, AsyncPolicy, AttemptId, Backoff, Batch, CausalBudget, Cause, Command, Completion,
    Condition, EvaluationMode, Explanation, FreshNode, Graph, GraphKey, GraphRow, GraphStore,
    GraphValue, HistoryNode, Impact, ImpactSeed, Invalidation, InvalidationCost, NodeId, NodeSpec,
    ObligationParts, Pending, Phase, Reading, Reads, RetryPolicy, RowChange, Serving, SettleReport,
    SettledNode, SettledParts, SettledRead, SettledShape, Settlement, SourceId, SourceLayout,
    Supersede,
};
pub use time::{Decision, Gate, MissedTicks, Temporal, TemporalState, Tick, TickSpan};
