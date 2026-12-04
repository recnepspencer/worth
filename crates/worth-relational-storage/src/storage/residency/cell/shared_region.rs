//! A sealed share of the resident region's original allocation.
use super::ResidentRegion;
use worth_relational_contracts::internal_port::ThreadSafeArc;

pub(in crate::internal_port::storage::residency) type SharedResidentRegion =
    ThreadSafeArc<ResidentRegion>;
