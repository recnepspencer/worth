use crate::identity::CompositeCommitIdentity;
use worth_foundational::facade::HomeIncarnationDomain;

/// One authored delta, named by where it was authored.
///
/// A commit names its Home's domain, which no other Home or fork shares, so two
/// branches that submit one intent under one key author two events. A merge
/// carries an event by its name and never renames it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventId {
    /// The Home's domain. Its incarnation only counts reopenings and starts
    /// over in every Home, so it could not tell two Homes apart.
    pub origin_home: HomeIncarnationDomain,
    pub origin_commit: CompositeCommitIdentity,
    pub op_index: u32,
}
