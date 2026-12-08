//! Typed refusals of the staged-member door. Every one has no effect.

/// Why a staging session, or a publication naming staged members, was
/// refused before any effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnchoredRecordStagingRefusal {
    /// The staging ledger's anchor is Store-owned: no ordinary publication or
    /// session may name it, and a home whose journal registry reserves it
    /// cannot stage.
    ReservedLedger,
    /// Another staging session of this runtime is still open.
    SessionOpen,
    /// The session belongs to another runtime or an earlier incarnation of
    /// this one.
    ForeignSession,
    /// The finalized publication names another anchor or generation than the
    /// session was opened for.
    SessionMismatch,
    /// The ledger no longer records this session: it was reclaimed, finalized
    /// or advanced by another session.
    Superseded,
    /// A staged chunk must be new content, not a carried or staged member.
    NotNewContent,
    /// A staging batch must contain at least one member.
    EmptyBatch,
    /// More than one member in this staging batch names the same content.
    DuplicateContent,
    /// The staged member at `index` was not staged by the session finalizing
    /// this publication, or its ledger no longer lists it.
    StagedMemberNotAdmitted { index: usize },
}
