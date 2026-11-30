//! Policy-first reconciliation of one subject: against a merge base, or by one
//! commit's directed change.

mod all_bases;
mod compensation;
#[cfg(verus_keep_ghost)]
mod compensation_cases;
mod counter;
mod counter_events;
mod directed_patch;
mod exact_sum;
mod field;
mod set_member;
mod unique_key;

pub use all_bases::check_all_bases_agree;
pub use compensation::{compensate_patch, compensating_events, Compensation};
pub use counter::{counter_delta, history_accounts_for, reconcile_counter, CounterDenial};
pub use counter_events::CounterEvent;
pub use directed_patch::{apply_directed_patch, patched_presence, PatchedCount, PatchedTag};
pub use field::{
    reconcile_field, ComparatorVerdict, CustomPolicyLaws, FieldOutcome, FieldSides, MergePolicy,
};
pub use set_member::{
    admit_union_only, reconcile_member, ConcurrentRule, MemberOutcome, RemovalForbidden,
    TagPresence,
};
pub use unique_key::{corresponding_key, KeyedCandidate};
