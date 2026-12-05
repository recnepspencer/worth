//! Whether a fact moved between the basis that read it and a later snapshot.
//!
//! Only this module says a fact did not move: the source comparison of
//! `source_currentness_in`, or the content comparison of a retained fact
//! with the one the partitioned computation's comparator observed for its
//! key. No other code compares observed facts to decide it.

/// Whether a fresh observation differs from its retained fact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactMovement(Movement);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Movement {
    Unmoved,
    Moved,
}

impl FactMovement {
    pub(crate) const fn from_equal(equal: bool) -> Self {
        Self(if equal {
            Movement::Unmoved
        } else {
            Movement::Moved
        })
    }

    pub const fn movement(self) -> Movement {
        self.0
    }
}

mod court_doors_for_test;
