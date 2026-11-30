//! Project the native receipt's descriptive source into the HTTP protocol.
use super::super::protocol::{
    BankHttpCorrectionCommit, BankHttpCorrectionSource, BankHttpCorrectionSourceMember,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryCorrectionSourceCoordinates, WorthQueryCorrectionSourceMember,
};

impl From<WorthQueryCorrectionSourceCoordinates> for BankHttpCorrectionSource {
    fn from(source: WorthQueryCorrectionSourceCoordinates) -> Self {
        Self {
            world_owner: source.world_owner(),
            world_commit: source.world_commit(),
            relational: BankHttpCorrectionCommit {
                commit_id: source.relational().commit_id.0,
                version_id: source.relational().version_id.0,
                branch_id: source.relational().branch_id.0.clone(),
                parents: source.relational().parents.iter().map(|id| id.0).collect(),
            },
            member: match source.member() {
                WorthQueryCorrectionSourceMember::Primary => {
                    BankHttpCorrectionSourceMember::Primary
                }
                WorthQueryCorrectionSourceMember::AuthoredStage { ordinal, identity } => {
                    BankHttpCorrectionSourceMember::AuthoredStage { ordinal, identity }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correction_wire_fields_keep_their_native_coordinate_meaning() {
        let identity = vec![7_u8; 32];
        let wire = serde_json::json!({
            "world_owner": 7, "world_commit": 19,
            "relational": {
                "branch_id": "product:fork", "commit_id": 23,
                "version_id": 29, "parents": [17]
            },
            "member": {"AuthoredStage": {"ordinal": 2, "identity": identity}}
        });
        let native = WorthQueryCorrectionSourceCoordinates::new(
            worth_foundational::WorldOwnerCoordinate::MemoryOnly { observation: 7 },
            19,
            worth_query_host::facade::primary_graph::RelationalCommitReceipt {
                branch_id: worth_query_host::facade::primary_graph::BranchId("product:fork".into()),
                commit_id: worth_query_host::facade::primary_graph::CommitId(23),
                version_id: worth_query_host::facade::primary_graph::VersionId(29),
                parents: vec![worth_query_host::facade::primary_graph::CommitId(17)]
                    .try_into()
                    .unwrap(),
            },
            WorthQueryCorrectionSourceMember::AuthoredStage {
                ordinal: 2,
                identity: [7; 32],
            },
        );
        assert_eq!(
            serde_json::to_value(BankHttpCorrectionSource::from(native)).unwrap(),
            wire
        );
    }
}
