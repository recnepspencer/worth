use crate::correction_source_member::WorthQueryCorrectionSourceMember;
use worth_foundational::facade::WorldOwnerCoordinate;
use worth_relational::facade::history::RelationalCommitReceipt;

/// Untrusted historical coordinates. Possession grants no disclosure or correction authority.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorthQueryCorrectionSourceCoordinates {
    world_owner: WorldOwnerCoordinate,
    world_commit: u64,
    relational: RelationalCommitReceipt,
    member: WorthQueryCorrectionSourceMember,
}

impl WorthQueryCorrectionSourceCoordinates {
    /// Describes one recorded occurrence an application transport carried,
    /// from typed World and Relational coordinates. Possession grants no
    /// authority: selection resolves every field against retained native
    /// evidence and refuses coordinates that do not name one.
    pub fn new(
        world_owner: WorldOwnerCoordinate,
        world_commit: u64,
        relational: RelationalCommitReceipt,
        member: WorthQueryCorrectionSourceMember,
    ) -> Self {
        Self {
            world_owner,
            world_commit,
            relational,
            member,
        }
    }
    pub fn relational(&self) -> &RelationalCommitReceipt {
        &self.relational
    }
    pub const fn world_owner(&self) -> WorldOwnerCoordinate {
        self.world_owner
    }
    pub const fn world_commit(&self) -> u64 {
        self.world_commit
    }
    pub const fn member(&self) -> WorthQueryCorrectionSourceMember {
        self.member
    }
}
