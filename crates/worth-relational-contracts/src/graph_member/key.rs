//! Semantic member coordinates; logical keys cannot become writable entities.
use crate::identity::data::EntityId;
use crate::internal_port::projected_member_domain::definition::ProjectedMemberDomainIdentityOwnerPort as _;
use crate::projected_member_domain::ProjectedMemberDomainIdentity;
use serde::{Deserialize, Serialize};
pub mod projected_storage;
pub use projected_storage::ProjectedMemberStorage;

/// Shared immutable descriptive coordinates keep evaluator navigation from
/// copying semantic names. Allocation itself is admitted by the source owner.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub struct ProjectedMemberCoordinate {
    pub domain: ProjectedMemberDomainIdentity,
    pub carrier: EntityId,
    pub case: String,
}

/// A complete graph-member coordinate. Projected identity includes the actual
/// carrier generation and semantic case; routing ordinals are never identity.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub enum NativeMemberKey {
    Entity(EntityId),
    Projected(ProjectedMemberStorage),
}

impl From<EntityId> for NativeMemberKey {
    fn from(entity: EntityId) -> Self {
        Self::Entity(entity)
    }
}

impl NativeMemberKey {
    /// Bytes retained by a projected coordinate, including both shared allocations.
    pub fn projected_storage_bytes(
        domain: &ProjectedMemberDomainIdentity,
        case: &str,
    ) -> Option<u64> {
        use projected_storage::ProjectedMemberStorageOwnerPort as _;
        let coordinate =
            worth_foundational::allocation_layout::arc_bytes::<ProjectedMemberCoordinate>()
                .expect("sized Arc layout");
        let bytes = domain
            .owned_bytes()
            .checked_add(case.len())?
            .checked_add(coordinate)?;
        u64::try_from(bytes)
            .ok()?
            .checked_add(ProjectedMemberStorage::control_bytes()?)
    }

    /// Construct a descriptive key from already-admitted storage. The key grants no observation authority.
    pub fn projected_key(
        domain: &ProjectedMemberDomainIdentity,
        carrier: EntityId,
        case: &str,
    ) -> Self {
        Self::Projected(
            std::sync::Arc::new(ProjectedMemberCoordinate {
                domain: domain.clone(),
                carrier,
                case: case.to_owned(),
            })
            .into(),
        )
    }

    pub const fn entity(&self) -> Option<EntityId> {
        match self {
            Self::Entity(entity) => Some(*entity),
            Self::Projected(_) => None,
        }
    }

    /// The physical record whose lifecycle controls this member's existence.
    pub fn carrier(&self) -> EntityId {
        match self {
            Self::Entity(entity) => *entity,
            Self::Projected(member) => member.carrier,
        }
    }
}

/// Operations used by the Relational owners.
pub trait NativeMemberKeyOwnerPort: Sized {
    fn name_bytes(&self) -> Option<usize>;
    /// Conservative B-tree comparison work for this semantic query key. The
    /// physical representation adds no name-byte cost to its existing policy.
    fn comparison_work(&self, count: usize) -> Option<usize>;
    fn owned_bytes(&self) -> Option<usize>;
}

impl NativeMemberKeyOwnerPort for NativeMemberKey {
    fn name_bytes(&self) -> Option<usize> {
        match self {
            Self::Entity(_) => Some(0),
            Self::Projected(member) => member.domain.name_bytes()?.checked_add(member.case.len()),
        }
    }

    fn comparison_work(&self, count: usize) -> Option<usize> {
        let levels = (usize::BITS - count.max(1).leading_zeros()) as usize;
        self.name_bytes()?.checked_mul(11)?.checked_mul(levels)
    }

    fn owned_bytes(&self) -> Option<usize> {
        match self {
            Self::Entity(_) => Some(0),
            Self::Projected(member) => member
                .domain
                .owned_bytes()
                .checked_add(member.case.capacity()),
        }
    }
}
