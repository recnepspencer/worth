//! A recursive relation's maintained reachability closure declaration.
//!
//! `#[worth_query(relation, recursive(index = "folder_closure", max_depth = 64,
//! max_pairs = 1_000_000))]` installs a closure of the relation over its one
//! endpoint kind, kept in each commit that writes the relation. Authorization
//! steps that recurse over the relation read the closure instead of walking.
//! A commit that would make a shortest path longer than `max_depth`, or the
//! closure larger than `max_pairs`, is refused.

/// Transitive authorization steps deeper than this must recurse over a
/// relation that declares a closure; shallower ones may walk live.
pub const UNINDEXED_TRANSITIVE_DEPTH_CEILING: u32 = 8;

/// Authored, const form of a closure declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationRelationRecursion {
    /// The closure's name, unique among the schema's closures.
    pub index: &'static str,
    /// Longest shortest path the relation may hold.
    pub max_depth: u32,
    /// Most (ancestor, descendant) pairs the closure may hold.
    pub max_pairs: u64,
}

/// Owned form after erasure or archive decoding.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationRelationRecursionRecord {
    pub index: String,
    pub max_depth: u32,
    pub max_pairs: u64,
}

impl From<ApplicationRelationRecursion> for ApplicationRelationRecursionRecord {
    fn from(authored: ApplicationRelationRecursion) -> Self {
        Self {
            index: authored.index.to_owned(),
            max_depth: authored.max_depth,
            max_pairs: authored.max_pairs,
        }
    }
}

impl ApplicationRelationRecursionRecord {
    /// A closure recurses over one endpoint kind, names itself with an
    /// identifier, and admits at least one hop and one pair. Its depth may
    /// not exceed the platform's transitive ceiling.
    pub(crate) fn is_valid(&self, from: &str, to: &str) -> bool {
        from == to
            && !self.index.is_empty()
            && self
                .index
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
            && (1..=super::super::ApplicationAuthorizationTransitiveDepth::PLATFORM_MAXIMUM)
                .contains(&self.max_depth)
            && self.max_pairs >= 1
    }
}
