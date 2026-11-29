//! Time and Home custody boundaries.
//!
//! Execution issues each recorded sample.
//!
//! ```
//! use std::sync::Arc;
//! use worth_query_host::facade::runtime::time::{ControlledTime, TimeSampler};
//! let sampler = TimeSampler::new(Arc::new(ControlledTime::at_unix_secs(42)));
//! let sample = sampler.sample().unwrap();
//! assert_eq!(sample.at().unix_nanos(), 42_000_000_000);
//! ```
//!
//! ```compile_fail,E0451
//! use std::sync::Arc;
//! use worth_query_host::facade::runtime::time::{ControlledTime, RecordedTimeSample, TimeSampler};
//! let sampler = TimeSampler::new(Arc::new(ControlledTime::at_unix_secs(42)));
//! let sample = sampler.sample().unwrap();
//! let _ = RecordedTimeSample { at: sample.at(), seq: sample.seq(), source: sample.source() };
//! ```
//!
//! Wall evidence has its own ordering. Elapsed time uses boot-local coordinates.
//!
//! ```no_run
//! use worth_foundational::time::{AttestedTime, MonotonicInstant};
//! fn compare(at: AttestedTime, then: AttestedTime, tick: MonotonicInstant) {
//!     let _ = at < then;
//!     let _ = tick.cmp_same_epoch(tick);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use worth_foundational::time::{AttestedTime, MonotonicInstant};
//! fn compare(at: AttestedTime, tick: MonotonicInstant) {
//!     let _ = at < tick;
//! }
//! ```
//!
//! Closing transfers ownership after the final use of a Home loan.
//!
//! ```no_run
//! use worth_query_host::{Home, InstallableProgram};
//! use worth_query_host::facade::WorthQueryHomeCloseOptions;
//!
//! fn close<P: InstallableProgram + 'static>(home: Home<P>) {
//!     let storage = home.storage();
//!     drop(storage);
//!     let _ = home.close_with(WorthQueryHomeCloseOptions::DEFAULT);
//! }
//! ```
//!
//! ```compile_fail,E0505
//! use worth_query_host::{Home, InstallableProgram};
//! use worth_query_host::facade::WorthQueryHomeCloseOptions;
//!
//! fn close<P: InstallableProgram + 'static>(home: Home<P>) {
//!     let storage = home.storage();
//!     let _ = home.close_with(WorthQueryHomeCloseOptions::DEFAULT);
//!     drop(storage);
//! }
//! ```
