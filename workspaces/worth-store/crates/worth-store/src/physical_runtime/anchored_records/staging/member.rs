//! The unforgeable handle a staging session returns for one durable member.

use super::super::AnchoredRecordMemberLocator;

/// The identity of one staging session: the SHA-256 of the ledger payload
/// that names it (runtime incarnation, session ordinal, target anchor and
/// expected generation). Two sessions never share a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::anchored_records) struct StagingToken(pub(super) [u8; 32]);

/// One member a staging session made durable and recorded in its ledger.
///
/// Only `AnchoredRecordStagingSession::stage` mints it. It names its member
/// only for the session that staged it: the publication another session,
/// another runtime incarnation or an ordinary publication submits refuses it,
/// and so does its own session once its ledger no longer lists the member.
/// A locator decoded from bytes cannot become one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredRecordStagedMember {
    session: StagingToken,
    locator: AnchoredRecordMemberLocator,
}

impl AnchoredRecordStagedMember {
    pub(super) const fn new(session: StagingToken, locator: AnchoredRecordMemberLocator) -> Self {
        Self { session, locator }
    }

    /// Where the staged member lives and what it hashes to. Descriptive: a
    /// locator alone never admits the member to any value.
    pub const fn locator(&self) -> AnchoredRecordMemberLocator {
        self.locator
    }

    pub(in crate::physical_runtime::anchored_records) const fn session(&self) -> StagingToken {
        self.session
    }
}
