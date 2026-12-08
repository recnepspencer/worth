//! Anchored records: named "current value" records that a Store home replaces
//! whole, one generation at a time, each value with an optional set of
//! content-addressed member records.
//!
//! Each name is a root anchor selecting exactly one record. A publication
//! writes one framed record and advances the anchor from the generation the
//! caller observed to the next one in the same root generation, so the value
//! is current exactly when that root is durably selected. Store treats the
//! payload and member bytes as opaque owner bytes; the frame binds the payload
//! and the member table to the anchor name and generation.
//!
//! Members. A value lists its members' locators in its frame. New members are
//! written as ordinary unanchored records in root generations before the
//! anchored record's, in as many batches as the batch capacity needs; carried
//! members are members of the current value and are not rewritten. The
//! anchor advance is the single commit point: a member batch is acknowledged
//! only once its root generation is durably selected, so every new member is
//! durable before the anchored record's batch starts, and until that batch's
//! root is selected no anchor lists the new members. A crash therefore leaves
//! the old value with its members, or the new value with its members.
//!
//! Residue and reachability. New member records of a publication that never
//! committed, and members a replacement dropped, stay routed and
//! unreferenced: Store never reads them as current, because a member is read
//! or carried only through the table of the value its anchor selects. Before
//! Milestone 4 reclamation nothing removes such a record: manifest routing
//! carries every published record into every successor root; maintenance
//! rewrites and displaced-artifact retirement move placements without
//! changing record identities; the only record removal, blob reclamation
//! (which recovery may complete), names blob records only; and recovery rolls
//! back only an unselected pending append. A member of a current value was
//! selected in a generation before its anchor's, so it stays reachable.
//!
//! Staging. A value too large to hold in memory at once is published through
//! an `AnchoredRecordStagingSession` (see `staging`): each chunk is made
//! durable and recorded in a Store-owned ledger before the caller serializes
//! the next, and the final value adopts the staged chunks in the same root
//! step that empties the ledger. The anchor advance stays the single commit
//! point; an aborted or abandoned session's ledgered records are released.
//!
//! The ordered journals are also anchored, but they keep their own door:
//! every ordered-journal name is reserved and cannot be named here, so the
//! two doors share the anchor table but never an anchor.

use std::collections::BTreeSet;

use worth_store_physical_format::RecordAnchorName;

use crate::physical_runtime::ServingPhysicalRuntime;

mod failure;
mod frame;
mod member;
mod member_read;
mod member_stream;
pub use member_stream::AnchoredRecordMemberStream;
mod payload_stream;
pub use payload_stream::AnchoredRecordPayloadStream;
mod read_membership;
pub use read_membership::{
    encode_anchored_extent_descriptor, AnchoredRecordReadMembership, AnchoredRecordReadRetirement,
    AnchoredRecordReadRetirementDenial, AnchoredRecordReadRetirementProgress,
    RetiredAnchoredRecordReadMembership, ANCHORED_RECORD_EXTENT_BYTES,
};
mod protected_membership;
pub use protected_membership::AnchoredRecordProtectedMembership;
mod membership;
pub(in crate::physical_runtime) mod publication;
mod read;
mod staging;
pub(super) use staging::is_staging_ledger;
pub use staging::{
    AnchoredRecordStagedMember, AnchoredRecordStagingReclamation, AnchoredRecordStagingRefusal,
    AnchoredRecordStagingSession,
};
mod value;
mod verified_value;

pub use failure::{
    AnchoredRecordDamage, AnchoredRecordMemberDamage, AnchoredRecordMemberReadFailure,
    AnchoredRecordMemberWriteFailure, AnchoredRecordPublicationFailure, AnchoredRecordReadFailure,
    AnchoredRecordsDenial,
};
pub use member::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, ANCHORED_RECORD_MEMBER_LOCATOR_BYTES,
    MAXIMUM_ANCHORED_RECORD_MEMBERS,
};
pub(in crate::physical_runtime) use membership::AnchoredMembershipCache;
pub use publication::operation::*;
pub use publication::step_custody::*;
pub use publication::{AnchoredRecordPublication, AnchoredRecordPublished};
pub use value::{AnchoredRecord, AnchoredRecordMembership, AnchoredRecordVersion};

/// A well-formed anchored-record name. Publications check the bound runtime's
/// registry so a journal name cannot become an anchored record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnchoredRecordName(RecordAnchorName);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnchoredRecordNameDenial {
    /// Not 1 to 32 bytes of `[a-z0-9.-]`.
    Malformed,
    /// The named blob engine owns this Store anchor.
    ReservedForBlobs,
}

impl AnchoredRecordName {
    pub fn new(name: &str) -> Result<Self, AnchoredRecordNameDenial> {
        let anchor = RecordAnchorName::new(name).ok_or(AnchoredRecordNameDenial::Malformed)?;
        if crate::physical_runtime::blob::catalog::is_named_blob_anchor(anchor) {
            return Err(AnchoredRecordNameDenial::ReservedForBlobs);
        }
        Ok(Self(anchor))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(in crate::physical_runtime) const fn anchor(self) -> RecordAnchorName {
        self.0
    }
}

/// Serializes anchored-record publications and remembers, per name, those
/// whose fate is indeterminate until the runtime is reopened. Other names
/// stay publishable: an unresolved value never orders another name's value.
#[derive(Debug, Default)]
pub(in crate::physical_runtime) struct AnchoredRecordState {
    unresolved: BTreeSet<RecordAnchorName>,
    admitting: bool,
    /// Whether a staging session of this runtime is open.
    staging_open: bool,
    /// Sessions this runtime incarnation opened; each session's ordinal.
    staging_sessions: u64,
    active: Option<std::sync::Weak<publication::operation::PublicationShared>>,
}

/// Borrowed access to the home's anchored records.
pub struct AnchoredRecords<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
}

impl<'runtime> AnchoredRecords<'runtime> {
    pub(in crate::physical_runtime) const fn new(
        runtime: &'runtime ServingPhysicalRuntime,
    ) -> Self {
        Self { runtime }
    }
}
