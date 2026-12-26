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
//! use std::num::{NonZeroU64, NonZeroUsize};
//! use worth_exec::{issue_root_work, uncancellable_token, ChargedBytes, Error, ExecutionBudget};
//! use worth_exec::ExecutionRequestPolicy::{Automatic, Serial};
//!
//! let budget = ExecutionBudget::bounded(NonZeroU64::new(100).unwrap(), NonZeroU64::MIN);
//! let squares = |policy| {
//!     let work = issue_root_work(policy, budget, uncancellable_token());
//!     let items: Vec<u64> = (1..=10).collect();
//!     let squares = work.map_ordered(&items, |work, &item| {
//!         work.charge(item, ChargedBytes::ZERO)?;
//!         Ok::<_, Error>(item * item)
//!     });
//!     (squares, work.ledger())
//! };
//! let parallel = Automatic(NonZeroUsize::new(4).unwrap());
//! assert_eq!(squares(Serial), squares(parallel));
//! assert_eq!(squares(parallel).1.work_units(), 55);
//! ```

mod allowance;
mod budget;
mod cancellation;
mod error;
mod fork;
mod helping;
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

pub use budget::{unbounded_budget, ExecutionBudget, ExecutionRequestPolicy};
pub use cancellation::{uncancellable_token, CancellationSource, CancellationToken};
pub use error::{Error, ExecutionStop, NestedBudgetStop};
pub use helping::HelperThreads;
pub use ledger::{ChargedBytes, WorkLedger};
pub use pool::ExecPool;
pub use reduction::{
    CanonicalBytes, DensityAdaptive, PartitionId, Reduce, ReductionTree, Rereduced,
};
pub use work::{budget_of, issue_root_work, Work};
pub use worker::BackgroundWorker;
