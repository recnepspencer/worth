//! Policy-first reconciliation of one subject against a merge base.

mod additive_set;
#[cfg(verus_keep_ghost)]
mod additive_set_laws;
mod all_bases;
mod bytes_order;
mod counter;
mod counter_events;
mod exact_sum;
mod field;
mod lww;
#[cfg(verus_keep_ghost)]
mod lww_laws;
mod prefer_richer;
mod set_member;

pub use additive_set::{reconcile_additive_set, SetEntry};
pub use all_bases::check_all_bases_agree;
pub use counter::reconcile_counter;
pub use counter_events::CounterEvent;
pub use field::{
    reconcile_field, ComparatorVerdict, CustomPolicyLaws, FieldOutcome, FieldSides, MergePolicy,
};
pub use lww::{reconcile_lww, LwwWrite, Winner};
pub use prefer_richer::{reconcile_prefer_richer, FieldPresence, RicherOutcome};
pub use set_member::{ConcurrentRule, TagPresence};
