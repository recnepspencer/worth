//! Chunked placement courts (Store M4.3a/M4.3c: `S2`, `M3`).
#[path = "chunked_courts/member_store.rs"]
mod member_store;

#[path = "chunked_courts/chunk_partition.rs"]
mod chunk_partition;
#[path = "chunked_courts/paged_directory_reopen.rs"]
mod paged_directory_reopen;
#[path = "chunked_courts/placement_hardening.rs"]
mod placement_hardening;
#[path = "chunked_courts/region_placement.rs"]
mod region_placement;
#[path = "chunked_courts/sealing_refusals.rs"]
mod sealing_refusals;
#[path = "chunked_courts/single_slot_fanout.rs"]
mod single_slot_fanout;
#[path = "chunked_courts/summary_pruning.rs"]
mod summary_pruning;
#[path = "chunked_courts/value_streaming.rs"]
mod value_streaming;
