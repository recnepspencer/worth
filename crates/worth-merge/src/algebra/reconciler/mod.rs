//! Policy-first reconciliation of one subject against a merge base.

mod all_bases;
mod counter;
mod counter_events;
mod exact_sum;
mod field;
mod set_member;

pub use all_bases::check_all_bases_agree;
pub use counter::reconcile_counter;
pub use counter_events::CounterEvent;
pub use field::{
    reconcile_field, ComparatorVerdict, CustomPolicyLaws, FieldOutcome, FieldSides, MergePolicy,
};
pub use set_member::{ConcurrentRule, TagPresence};
