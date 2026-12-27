//! Policy-first reconciliation of one subject against a merge base.

mod additive_set;
#[cfg(verus_keep_ghost)]
mod additive_set_laws;
mod all_bases;
mod bytes_order;
mod counter;
mod field;
mod lww;
#[cfg(verus_keep_ghost)]
mod lww_laws;
mod prefer_richer;

pub use additive_set::{reconcile_additive_set, SetEntry};
pub use all_bases::check_all_bases_agree;
pub use counter::shared_weight;
pub use field::{reconcile_field, FieldOutcome, FieldSides, MergePolicy, Versions};
pub use lww::{reconcile_lww, LwwWrite, Winner};
pub use prefer_richer::{reconcile_prefer_richer, FieldPresence, RicherOutcome};

/// No field at all: every part absent, empty or zero. A caller fills in
/// the part its policy reads.
#[cfg(not(verus_keep_ghost))]
impl Default for FieldSides {
    fn default() -> Self {
        let unwritten = || LwwWrite {
            stamp: 0,
            rank: 0,
            value: Vec::new(),
        };
        Self {
            base: None,
            target: None,
            source: None,
            counts: Versions {
                base: 0,
                target: 0,
                source: 0,
            },
            overlap: 0,
            minimum: 0,
            maximum: 0,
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
