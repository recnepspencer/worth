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
    Versions,
};
pub use lww::{reconcile_lww, LwwWrite, Winner};
pub use prefer_richer::{reconcile_prefer_richer, FieldPresence, RicherOutcome};
pub use set_member::{ConcurrentRule, TagPresence};

/// No field at all: every part absent, empty or zero, and no comparator
/// verdict. A caller fills in the part its policy reads.
#[cfg(not(verus_keep_ghost))]
impl Default for FieldSides {
    fn default() -> Self {
        let zero = crate::SignedDelta::from_i64(0);
        let unwritten = || LwwWrite {
            stamp: 0,
            rank: 0,
            value: Vec::new(),
        };
        Self {
            base: None,
            target: None,
            source: None,
            base_count: zero,
            target_events: Vec::new(),
            source_events: Vec::new(),
            minimum: zero,
            maximum: zero,
            tags: Vec::new(),
            verdict: ComparatorVerdict::Conflict,
            exchanged_verdict: ComparatorVerdict::Conflict,
            writes: Versions {
                base: unwritten(),
                target: unwritten(),
                source: unwritten(),
            },
            presence: Versions {
                base: FieldPresence::Absent,
                target: FieldPresence::Absent,
                source: FieldPresence::Absent,
            },
            entries: Versions {
                base: Vec::new(),
                target: Vec::new(),
                source: Vec::new(),
            },
        }
    }
}
