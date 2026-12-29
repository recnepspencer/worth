#![forbid(unsafe_code)]

//! A pure, zero-I/O reactive kernel: derived values that track exactly what
//! they read, settle glitch-free, and stay cheap to keep current. Async
//! nodes live in the same graph: the graph tells the host what to start and
//! cancel, and the host reports results back as commits.
//!
//! ```
//! use worth_exec::{issue_root_work, unbounded_budget, CancellationSource, ExecutionRequestPolicy};
//! use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
//! use worth_signal::{Signal, AsyncPolicy, Batch, Command, Completion, Graph, Serving};
//!
//! let work = issue_root_work(ExecutionRequestPolicy::Serial, unbounded_budget(), CancellationSource::new().token());
//! let mut graph: Graph<u64, i64> = Graph::new();
//! let price = graph.add_input(10)?;
//! let quote = graph.add(Signal::request(AsyncPolicy::once(), move |reads| Ok(reads.get(price)? * 2)))?;
//! let shown = graph.add(Signal::derive(move |reads| match reads.serving(quote)? {
//!     Serving::Ready(quoted) => Ok(*quoted),
//!     _ => Ok(-1),
//! }))?;
//! let report = graph.settle_eager(&work)?;
//! let [Command::Start { token, request: 20, .. }] = report.commands() else { panic!() };
//! let mut batch = Batch::new();
//! batch.complete(quote, token.clone(), Completion::Succeeded(25));
//! graph.commit(Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1)), batch)?;
//! assert_eq!(graph.settle_eager(&work)?.changed(), [quote, shown]);
//! assert_eq!(graph.peek(shown)?, Some(&25));
//! # Ok::<(), worth_signal::Error>(())
//! ```

mod delivery;
mod edge;
mod error;
mod graph;
mod ids;
mod kernel;
mod time;

pub use delivery::{
    Delivery, DeliveryCursor, DeliveryWindow, DirtySignal, SharedWindow, SubscriberId, Wakes,
};
pub use edge::{
    EdgeGraph, FlightLook, FlightPolicy, FlightTable, FlightTicket, JobEnd, JobStanding, JobTicket,
    Joined, Landing, LatestJob, Lineage, Obligation, ObligationPool, ObligationTicket,
    OnceFlightTable, OnceFlightTicket,
};
pub use error::{Error, StoreFault};
pub use graph::{
    extend_cone_with_store, AsyncPolicy, AttemptId, Backoff, Batch, CausalBudget, Cause, Command,
    Completion, CompletionToken, EdgeDelta, EdgeSeed, EdgeStore, EvaluatedWave, EvaluationMode,
    Explanation, External, Graph, GraphKey, GraphRow, GraphStore, GraphValue, History, Impact,
    ImpactSeed, Invalidation, InvalidationCost, NoRegions, NodeSpec, ObligationParts, OutsidePhase,
    Pending, Phase, Pure, RangeKeys, ReadRole, Reading, Reads, ReadsClear, RetryLimit, RetryPolicy,
    RowChange, Serving, SettleReport, SettledNode, SettledOutput, SettledParts, SettledRead,
    SettledShape, Settlement, Signal, SignalFamily, SourceLayout, Supersede,
};
pub use ids::{NodeId, SourceId};
pub use time::{Decision, Gate, MissedTicks, Temporal, TemporalState, Tick, TickSpan};
