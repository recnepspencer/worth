//! Staged members: publishing an anchored value whose new members are made
//! durable one bounded batch at a time, so peak memory is one batch, never
//! the whole value.
//!
//! A session is bound to its runtime incarnation, its target anchor and the
//! generation it will replace. A stage writes ordinary member batches and
//! advances a Store-owned staging ledger once. Each ledger frame names the
//! new members and links to the previous frame. Once staging returns, the
//! members are durable and ledgered, and each returned handle names one of
//! them for this session only.
//! A full WAL barrier makes the ledger recoverable without materializing
//! each intermediate staging root. Store checkpoints materialize the
//! committed chain before reclaiming its redo.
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
//! new chunk is staged. A batch whose data writes completed but whose ledger
//! step did not can leave the same bounded unreferenced residue as an
//! interrupted ordinary publication.

mod finalize;
mod ledger;
mod member;
mod reclamation;
mod refusal;
mod role;
mod session;

pub(in crate::physical_runtime::anchored_records) use ledger::ledger_name;
pub use member::AnchoredRecordStagedMember;
pub use reclamation::AnchoredRecordStagingReclamation;
pub use refusal::AnchoredRecordStagingRefusal;
pub(in crate::physical_runtime::anchored_records) use role::{LedgerAdvance, StagingRole};
pub use session::AnchoredRecordStagingSession;
pub(in crate::physical_runtime::anchored_records) use session::OpenStaging;

#[cfg(test)]
mod tests;
