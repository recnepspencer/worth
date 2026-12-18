//! Recorded approvals as home rows: one row per subject and
//! approver, holding the plan it approves. They are home rows, so no undo,
//! redo or checkout of either branch takes one back, and a merge reads
//! them through its tracked home draft, so an approval recorded or replaced
//! while it seals refuses it at the fence rather than going unseen.

use worth_id::{derive, Domain, EntityId, SchemaAspectId, SystemTable, TableId};
use worth_merge::ApprovalDigest;

use super::authority::Facts;
use crate::rows::{key_entities, ApprovalRow, RowKey, RowRead, SystemCluster};
use crate::Error;

/// The table approval keys name their target branch in.
const APPROVAL_TARGETS: TableId = SystemTable::ApprovalTargets.table();

/// One vote per principal and stable subject. Revision, intent, home and
/// choices are checked by full digest, never by bucket equality.
pub fn approval_key(subject: worth_authz::ApprovalSubject, action: &str) -> RowKey {
    use worth_authz::ApprovalSubject;
    let branch = subject.target().get().to_le_bytes();
    let digest = match subject {
        ApprovalSubject::Entity { entity, .. } => derive(
            Domain::ActionPlan,
            &[b"entity", &branch, action.as_bytes(), &entity.to_le_bytes()],
        ),
        ApprovalSubject::BranchSource { source, .. } => derive(
            Domain::ActionPlan,
            &[b"branch", &branch, &source.get().to_le_bytes()],
        ),
    };
    let (bucket, _) = key_entities(digest);
    RowKey::system(
        SystemCluster::Approvals,
        EntityId::new(APPROVAL_TARGETS, bucket.slot(), 0),
        SchemaAspectId::new(bucket.generation()),
    )
}

/// Aspect zero is principal-bound fresh authentication. Aspect one
/// spends every bit of the action digest, independent of the executor.
pub(crate) fn action_nonce_key(digest: [u8; 32]) -> RowKey {
    let (entity, item) = key_entities(digest);
    RowKey::system(SystemCluster::SpentNonces, entity, SchemaAspectId::new(1)).with_item(item)
}

/// Aspect two holds a program's spend-once digests, apart from the
/// step-up proofs of aspect zero and the action plans of aspect one.
pub fn program_nonce_key(space: &str, digest: &[u8]) -> RowKey {
    let (entity, item) = key_entities(derive(Domain::ProgramNonce, &[space.as_bytes(), digest]));
    RowKey::system(SystemCluster::SpentNonces, entity, SchemaAspectId::new(2)).with_item(item)
}

pub(crate) fn approvals_at<R: RowRead + ?Sized>(
    home: &R,
    base: RowKey,
    digest: [u8; 32],
) -> Result<(Vec<EntityId>, Vec<EntityId>), Error> {
    let range = base.items_range();
    let (mut approvers, mut stale, mut corrupt) = (Vec::new(), Vec::new(), None);
    home.rows(
        &range,
        &mut |key, fields| match ApprovalRow::decode(fields) {
            Ok(row) if row.digest == digest => approvers.push(key.item()),
            Ok(_) => stale.push(key.item()),
            Err(error) => corrupt = Some(error),
        },
    )?;
    corrupt.map_or(Ok((approvers, stale)), Err)
}

impl<H: RowRead + ?Sized, B: RowRead + ?Sized> Facts<'_, H, B> {
    /// Every principal whose recorded approval of `merge` (target, then
    /// source) approves exactly the plan `digest`, in id order.
    pub fn approvers(
        &self,
        subject: worth_authz::ApprovalSubject,
        digest: ApprovalDigest,
    ) -> Result<Vec<EntityId>, Error> {
        Ok(approvals_at(
            self.home_rows(),
            approval_key(subject, ""),
            digest.to_bytes(),
        )?
        .0)
    }
}
