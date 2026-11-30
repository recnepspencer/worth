//! Chunked placement courts that reach storage-private seams or test-only
//! controls (Store M4.3a/M4.3c): Lean conformance traces, consolidation
//! invariance and placement hardening. The public-surface placement courts
//! live with durability's residency courts.
mod member_store;

mod consolidation_invariance;
mod lean_conformance_trace;
mod placement_hardening;
mod region_placement;
