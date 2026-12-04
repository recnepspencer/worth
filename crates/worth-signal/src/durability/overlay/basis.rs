//! The branch head and schema version shared by every page in an overlay.
use super::key::SchemaVersionDigest;
use worth_foundational::facade::{DurableCompositeCommitIdentity, DurableProductBranchIncarnation};

pub(super) const BASIS_BYTES: usize = 72;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignalOverlayBasis {
    branch_id: DurableProductBranchIncarnation,
    branch_head_commit: DurableCompositeCommitIdentity,
    schema_version_digest: SchemaVersionDigest,
}

impl SignalOverlayBasis {
    /// Describes a cache address. Only an owner's admitted head can justify reuse.
    pub fn new(
        branch_id: DurableProductBranchIncarnation,
        branch_head_commit: DurableCompositeCommitIdentity,
        schema_version_digest: SchemaVersionDigest,
    ) -> Option<Self> {
        (branch_id.owner() == branch_head_commit.owner()).then_some(Self {
            branch_id,
            branch_head_commit,
            schema_version_digest,
        })
    }

    pub const fn branch(self) -> DurableProductBranchIncarnation {
        self.branch_id
    }

    pub const fn head_commit(self) -> DurableCompositeCommitIdentity {
        self.branch_head_commit
    }

    pub(super) fn encode(self) -> [u8; BASIS_BYTES] {
        let Self {
            branch_id,
            branch_head_commit,
            schema_version_digest,
        } = self;
        let owner = branch_id.owner();
        let mut bytes = [0; BASIS_BYTES];
        bytes[..16].copy_from_slice(&owner.home().bytes());
        bytes[16..24].copy_from_slice(&owner.slot().get().to_be_bytes());
        bytes[24..32].copy_from_slice(&branch_id.ordinal().to_be_bytes());
        bytes[32..40].copy_from_slice(&branch_head_commit.ordinal().to_be_bytes());
        bytes[40..72].copy_from_slice(schema_version_digest.0.bytes());
        bytes
    }

    pub const fn schema_version(self) -> SchemaVersionDigest {
        self.schema_version_digest
    }
}
