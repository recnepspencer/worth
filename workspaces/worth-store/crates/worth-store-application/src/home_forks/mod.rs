//! The Home's durable catalog of its environment forks.
//!
//! A fork shares its origin's physical store. The catalog records what makes
//! it a separate environment: an identity domain, an immutable isolation, the
//! root pin under it, its clock and its lease. A fork's declaration is durable
//! before its branch exists, so no branch of a sandbox is ever ungoverned.

mod candidate_checkpoint;
mod catalog;
mod denial;
mod ledger;
mod manifest;
mod record;

pub use candidate_checkpoint::{select_candidate, CandidateSelection};
pub use catalog::{HomeForkCatalog, HomeForkRetention};
pub use denial::HomeForkDenial;
pub use ledger::{HomeForkEntry, HomeForkId, HomeForkPhase};
pub use manifest::{HomeForkForker, HomeForkManifest};

pub(crate) const HOME_FORKS_JOURNAL: &str = "home.forks";
