//! Descriptive occurrence coordinates carried by correction commands and results.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BankHttpCorrectionSource {
    pub world_owner: worth_foundational::WorldOwnerCoordinate,
    pub world_commit: u64,
    pub relational: BankHttpCorrectionCommit,
    pub member: BankHttpCorrectionSourceMember,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub enum BankHttpCorrectionSourceMember {
    Primary,
    AuthoredStage { ordinal: u64, identity: [u8; 32] },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BankHttpCorrectionCommit {
    pub commit_id: u64,
    pub version_id: u64,
    pub branch_id: String,
    pub parents: Vec<u64>,
}
