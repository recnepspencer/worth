//! Staged members: publishing an anchored value whose new members are made
//! durable one bounded chunk at a time, so peak memory is one chunk, never
//! the whole value.
//!
//! A session is bound to its runtime incarnation, its target anchor and the
//! generation it will replace. Each `stage` writes one chunk as an ordinary
//! member batch and then advances a Store-owned staging ledger whose value
//! lists every record staging wrote: the chunks and the ledger's own
//! superseded frames. Once `stage` returns, the chunk is durable and
//! ledgered, its bytes and their reservation are the caller's to drop, and
//! the returned `AnchoredRecordStagedMember` names it for this session only.
//!
//! Finalizing submits the value as an ordinary publication whose staged
//! members are adopted: its anchor step selects the value and an emptied
//! ledger in one root decision, releasing every ledgered record the value
//! does not adopt. The target's anchor advance is still the single commit
//! point. Until it, the target's value is untouched.
//!
//! Reclamation. Every record the ledger lists is listed by no other value
//! (members are anchor-local and the ledger name is reserved), so releasing
//! them never releases a live member. `abort` releases the whole ledger at
//! once. A session dropped without either, or a runtime that crashed or
//! was reopened mid-session, leaves its ledger durable: the next
//! `begin_staging` (or `reclaim_abandoned_staging`) releases it before any
//! new chunk is staged. The one record no ledger names is a chunk whose
//! member batch completed but whose ledger step did not: the same bounded,
//! unreferenced residue an interrupted ordinary publication leaves, at most
//! one chunk per interrupted stage.

mod finalize;
mod ledger;
mod member;
mod reclamation;
mod refusal;
mod role;
mod session;

pub(in crate::physical_runtime::anchored_records) use ledger::ledger_name;
pub(in crate::physical_runtime) fn is_staging_ledger(
    name: worth_store_physical_format::RecordAnchorName,
) -> bool {
    ledger_name().anchor() == name
}
pub use member::AnchoredRecordStagedMember;
pub use reclamation::AnchoredRecordStagingReclamation;
pub use refusal::AnchoredRecordStagingRefusal;
pub(in crate::physical_runtime::anchored_records) use role::{LedgerAdvance, StagingRole};
pub use session::AnchoredRecordStagingSession;
pub(in crate::physical_runtime::anchored_records) use session::OpenStaging;

#[cfg(test)]
mod tests;
