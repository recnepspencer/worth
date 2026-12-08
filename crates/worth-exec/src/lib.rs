#![forbid(unsafe_code)]

//! Budgeted, cancellable work whose answer never depends on how many threads
//! ran it.
//!
//! A [`Work`] carries an [`ExecutionRequestPolicy`], an [`ExecutionBudget`]
//! and a [`CancellationToken`]. Its ordered operations return, under
//! `Automatic(N)`, exactly the results, first error and [`WorkLedger`] a
//! `Serial` run returns.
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

mod budget;
mod cancellation;
mod error;
mod ordered;
mod work;

pub use budget::{ChargedBytes, ExecutionBudget, ExecutionRequestPolicy, WorkLedger};
pub use cancellation::{CancellationSource, CancellationToken};
pub use error::Error;
pub use work::Work;
