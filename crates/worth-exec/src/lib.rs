#![forbid(unsafe_code)]

//! Budgeted, cancellable work whose answer never depends on how many threads
//! ran it.
//!
//! A [`Work`] carries an [`ExecutionRequestPolicy`], an [`ExecutionBudget`]
//! and a [`CancellationToken`]. Its ordered operations return, under
//! `Automatic(N)`, exactly the results, least-indexed error and
//! [`WorkLedger`] (work and critical-path span) a `Serial` run returns;
//! nested operations share the request's worker lease and run inline when it
//! is full. Every refusal is an [`ExecutionStop`], apart from any domain
//! refusal: request stops are latched past callbacks that ignore them, and a
//! [`nested`](Work::nested) scope's [`NestedBudgetStop`] stays local. A
//! [`ReductionTree`] keeps a reduction over keyed partitions current in
//! `O(log P)` per edit, bit-identical whatever the edit order or policy.
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_exec::{
//!     CancellationToken, ChargedBytes, Error, ExecutionBudget, ExecutionRequestPolicy, Work,
//! };
//!
//! let squares = |policy| {
//!     let work = Work::new(policy, ExecutionBudget::new(Some(100), None), CancellationToken::never());
//!     let items: Vec<u64> = (1..=10).collect();
//!     let squares = work.map_ordered(&items, |work, &item| {
//!         work.charge(item, ChargedBytes::ZERO)?;
//!         Ok::<_, Error>(item * item)
//!     });
//!     (squares, work.ledger())
//! };
//! let parallel = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(4).unwrap());
//! assert_eq!(squares(ExecutionRequestPolicy::Serial), squares(parallel));
//! assert_eq!(squares(parallel).1.work_units(), 55);
//! ```

mod allowance;
mod budget;
mod cancellation;
mod error;
mod fork;
mod kernel;
mod lease;
mod ledger;
mod nested;
mod ordered;
mod pool;
mod reduction;
mod speculate;
mod work;
mod worker;

pub use budget::{ExecutionBudget, ExecutionRequestPolicy};
pub use cancellation::{CancellationSource, CancellationToken};
pub use error::{Error, ExecutionStop, NestedBudgetStop};
pub use ledger::{ChargedBytes, WorkLedger};
pub use pool::ExecPool;
pub use reduction::{
    CanonicalBytes, DensityAdaptive, PartitionId, Reduce, ReductionTree, Rereduced,
};
pub use work::Work;
pub use worker::BackgroundWorker;
