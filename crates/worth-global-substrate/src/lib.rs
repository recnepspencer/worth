#![forbid(unsafe_code)]
//! Revision and admission contracts for application-wide relational data.

mod admission;
mod revision;

pub use admission::{SubstrateDenial, SubstrateWritePosture};
pub use revision::{ExpectedSubstrateRev, SubstrateReadLoan, SubstrateSeq};
