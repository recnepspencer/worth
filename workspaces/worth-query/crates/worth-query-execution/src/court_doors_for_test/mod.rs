//! Sealed test doors: the only external path to these library items.
#[path = "domain_computation/mod.rs"]
pub mod domain_computation;
pub mod equality_type_id {
    pub use crate::equality_type_id::EqualityTypeId;
}
pub mod execution_digest {
    pub use crate::execution_digest::test_hash_parts_call_count;
    pub use crate::execution_digest::test_hash_parts_domains_since;
}
pub mod relational_snapshot_release {
    pub use crate::relational_snapshot_release::release_query_snapshot;
}
