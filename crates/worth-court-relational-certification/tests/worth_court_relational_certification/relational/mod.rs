mod augmented_index;
mod authored_retirement;
mod authorization_deny_paths;
mod authorization_reachability;
mod authorization_reachability_oracle;
mod point_check;
mod reachability_index;

mod authored_write_history;
mod branch_basis_admission;
mod cold_index_refresh;
mod commit_touch_feed;
mod commit_touch_span;
pub(crate) mod durable_publication;
mod historical_fork_names;
mod incoming_relation_aggregates;
#[path = "leased_preparation/mod.rs"]
pub(crate) mod leased_preparation;
mod lineage_checkpoint;
mod memory_close;
mod navigated_branch_names;
#[path = "relational_certification/mod.rs"]
pub(crate) mod relational_certification;
mod retained_observation_retirement;

pub(crate) mod managed_source;

mod derived_relation_changes;
mod exact_entity_aspect_projection;

mod compound_publication;

mod materialization;
mod validated_proposal_admission;
mod validated_proposal_memory;

mod predecessor_basis;

mod bulk_work_account;
mod carried_identity;
mod checkpoint_inspection;
mod checkpoint_versions;

mod coupled_producers;
mod restoration_header;

mod transaction_staging;

mod request_owned_retention;
mod required_output_continuity;

mod snapshot_retention;

mod same_commit_relation_endpoints;

mod commit_result_publication;
mod pinned_query_collections;
mod pinned_read_custody;
mod pinned_read_publication;
mod pinned_relation_aspects;
mod pinned_walk_custody;
mod pinned_walk_long_chain;
mod public_cache_publication;
mod receipt_parents;

mod snapshot_registry_composition;

mod split_publication_refusals;

mod proposal_footprints;
mod proposal_records;
mod proposal_touches;
mod proposed_structural_walk;

mod connectivity_publication;
mod custom_invariant_receipts;
mod invariant_narrowing_commit;

mod aspect_exclusion;
