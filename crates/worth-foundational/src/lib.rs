//! Shared WORTH boundary vocabulary.
//!
//! `worth-foundational` standardizes the meaning exchanged between WORTH
//! crates. It is not a hot-path storage runtime, mutation engine, planner, or
//! proof kernel. Domain crates may keep local optimized representations, then
//! materialize foundational boundary forms when they cross crate or artifact
//! boundaries.
//!
//! Milestone 1 begins with the crate boundary itself: all public vocabulary is
//! curated through the facade, while responsibility-shaped internal homes are
//! named before semantic value, aspect, identity, locator, compatibility, and
//! canonicalization types land.
//!
//! Crate documentation entrypoints live under `docs/README.md`.
//! Capability-specific docs currently include:
//! - `docs/aspect-contracts-values-and-authoritative-state/README.md`
//! - `docs/canonical-basis-and-reproducible-identity/README.md`
//! - `docs/profiles-and-policy-vocabulary/README.md`
//! - `docs/boundary-artifact-taxonomy-and-materialization-contracts/README.md`
//! - `docs/branching-merging-and-commit-vocabulary/README.md`
//! - `docs/diagnostics-and-explanation-ontology/README.md`
//! - `docs/lineage-provenance-receipts-and-support-truth/README.md`
//! - `docs/performance/README.md`
//! - `docs/budget-limits/README.md`: exhausted limits minted only by the
//!   budget that owns them.
//! - [`physical_integrity_observation`]: portable physical facts without media,
//!   decoder, recovery, or repair authority.

#![forbid(unsafe_code)]

#[cfg(test)]
mod allocation_observation;

mod aggregate_continuity_rule;
mod aggregate_member_role;
pub mod allocation_layout;
mod application_build_identity;
mod aspect_exclusion_group_spec;
mod aspects;
mod boundary;
mod boundary_artifacts;
mod boundary_evidence;
pub mod boundary_evidence_api;
mod boundary_protocol;
mod budget_limits;
mod canonicalization;
pub mod canonicalization_api;
mod compatibility;
mod conditional_contract;
mod cross_context_policy;
mod diagnostics;
mod discriminator_scan;
mod durability;
mod durable_publication;
mod execution;
pub mod expression_api;
mod expressions;
pub mod facade;
mod finite_canonical_f64;
pub mod geometry_api;
mod identifiers;
mod identities;
mod invariant_cost_class;
mod locators;
mod managed_access;
mod managed_index_source;
mod performance;
pub mod performance_api;
mod persistent_name_subject_kind;
pub mod physical_integrity_observation;
mod producer_publication_ownership;
mod profiles;
pub mod profiles_api;
mod relation_cardinality;
mod relations;
mod resident_value;
pub mod resource_policy;
mod responsibilities;
pub mod time;
mod transitions;
mod uniqueness_scope;
mod value_shape;
mod values;

#[doc(hidden)]
pub use budget_limits::__limit_authority;
pub use facade::*;
pub use physical_integrity_observation::*;

mod projected_candidate_content;

mod sha256_digest;
pub use sha256_digest::Sha256Digest;

mod dag_reachability;
pub use dag_reachability::{
    DagDirtyEdit, DagDirtyLinks, DagDirtyList, DagReachability, DagReferenceCount,
    DagReferenceOverflow,
};
