//! Home-scoped identities and the invariant-carrying leaf types every other
//! WORTH package builds on.
//!
//! Handles are opaque: an [`EntityId`] is compared and stored, never unpacked
//! into a bare integer. Stamps order commits across recovery epochs, and a
//! [`HomeIncarnationFence`] refuses work from a superseded process.
//!
//! ```
//! use worth_id::{
//!     CanonicalUniqueVec, EntityId, Error, HomeId, HomeIncarnation, HomeIncarnationFence,
//!     NonEmpty, Stamp, TableId,
//! };
//!
//! let part = EntityId::new(TableId::new(3), 42, 0);
//! let reborn = part.next_generation().expect("generation available");
//! assert_ne!(part, reborn);
//!
//! let first = Stamp::ZERO.next_commit()?;
//! assert!(first.first_of_next_epoch()? > first.next_commit()?);
//!
//! let fence = HomeIncarnationFence::new(HomeId::from_bytes([7; 16]), HomeIncarnation::new(1));
//! let restarted = fence.successor()?;
//! assert!(matches!(restarted.admit(fence), Err(Error::StaleIncarnation { .. })));
//!
//! let tags = CanonicalUniqueVec::from_unsorted(vec![3, 1, 3, 2]);
//! assert_eq!(tags.as_slice(), &[1, 2, 3]);
//! assert_eq!(NonEmpty::new(part, vec![reborn]).len(), 2);
//! # Ok::<(), Error>(())
//! ```

#![forbid(unsafe_code)]

mod audit;
mod band;
mod collections;
mod derive;
mod digest;
mod entity;
pub use digest::{encode_hex, fmt_digest, parse_digest};
mod error;
mod error_spec;
mod extent;
mod linear;
mod names;
mod stamp;
mod system_table;
mod width;

pub use audit::AuditStream;
pub use band::package_in_band;
pub use collections::{CanonicalUniqueVec, NonEmpty, NonEmptyIter};
pub use derive::{derive, is_persisted_name, name_id, Derivation, Domain};
pub use entity::{EntityId, TableId};
pub use error::Error;
pub use error_spec::{ErrorSpec, RefusalKind};
pub use extent::closed_extents_meet;
pub use linear::{LinearResource, TerminalReceipt, TerminalState};
pub use names::{
    BranchId, BranchMergePair, BranchTransition, CommitId, HomeId, SchemaAspectId, ScopeKey,
};
pub use stamp::{CommitSeq, HomeIncarnation, HomeIncarnationFence, RecoveryEpoch, Stamp};
pub use system_table::SystemTable;
pub use width::{u32_to_usize, usize_to_u64};
