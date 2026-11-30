//! Policy-first reconciliation of one subject against one merge base.

mod all_bases;
mod counter;
mod counter_events;
mod exact_sum;
mod field;
mod set_member;
mod unique_key;

pub use all_bases::check_all_bases_agree;
pub use counter::{counter_delta, history_accounts_for, reconcile_counter, CounterDenial};
pub use counter_events::CounterEvent;
pub use field::{
    reconcile_field, ComparatorVerdict, CustomPolicyLaws, FieldOutcome, FieldSides, MergePolicy,
};
pub use set_member::{
    admit_union_only, reconcile_member, ConcurrentRule, MemberOutcome, RemovalForbidden,
    TagPresence,
};
pub use unique_key::{corresponding_key, KeyedCandidate};
