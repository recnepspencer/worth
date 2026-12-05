//! Current observation issued for the comparator's retained fact key.
use super::Comparator;
use crate::domain_computation::primary_graph::application_attempt::{
    FactMovement, WorthQueryApplicationObservedFact,
};

#[derive(Debug)]
pub(crate) struct ObservedRetained(WorthQueryApplicationObservedFact);

impl ObservedRetained {
    pub(crate) const fn new(_: &Comparator, observed: WorthQueryApplicationObservedFact) -> Self {
        Self(observed)
    }

    pub(super) fn movement_against(
        &self,
        retained: &WorthQueryApplicationObservedFact,
    ) -> FactMovement {
        FactMovement::from_equal(*retained == self.0)
    }
}
