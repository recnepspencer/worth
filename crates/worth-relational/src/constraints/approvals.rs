//! Recorded approvals as home rows: one row per subject and
//! approver, holding the plan it approves. They are home rows, so no undo,
//! redo or checkout of either branch takes one back, and a merge reads
//! them through its tracked home draft, so an approval recorded or replaced
//! while it seals refuses it at the fence rather than going unseen.

use worth_id::{derive, BranchId, Domain, EntityId, SchemaAspectId, SystemTable, TableId};
use worth_merge::MergePlanDigest;

use super::authority::Facts;
use crate::rows::{key_entities, ApprovalRow, RowKey, RowRead, SystemCluster, NO_ITEM};
use crate::Error;

/// The table approval keys name their target branch in.
const APPROVAL_TARGETS: TableId = SystemTable::ApprovalTargets.table();

/// The key of `approver`'s approval of merging `source` into `target`.
pub fn approval_key(
    target: BranchId,
    source: BranchId,
    approver: EntityId,
) -> Result<RowKey, Error> {
    let source = u32::try_from(source.get())
        .map_err(|_| Error::Schema("a merge source past branch 2^32 records no approval"))?;
    let base = RowKey::system(
        SystemCluster::Approvals,
        EntityId::new(APPROVAL_TARGETS, target.get(), 0),
        SchemaAspectId::new(source),
    );
    Ok(base.with_item(approver))
}

/// Every principal with a recorded approval of merging `source` into
/// `target`: those approving exactly the plan `digest`, then those
/// approving another plan of it, each in id order.
pub fn approvals_of<R: RowRead + ?Sized>(
    home: &R,
    (target, source): (BranchId, BranchId),
    digest: MergePlanDigest,
) -> Result<(Vec<EntityId>, Vec<EntityId>), Error> {
    approvals_at(
        home,
        approval_key(target, source, NO_ITEM)?,
        digest.to_bytes(),
    )
}

/// Merge targets have generation zero. Action subjects have generation
/// one, with a bucket over the branch, action and entity. Only the full
/// plan digest stored in each row can match.
pub(crate) fn action_approval_key(branch: BranchId, name: &str, subject: EntityId) -> RowKey {
    let (bucket, _) = key_entities(derive(
        Domain::ActionPlan,
        &[
            b"approval",
            &branch.get().to_le_bytes(),
            name.as_bytes(),
            &subject.to_le_bytes(),
        ],
    ));
    RowKey::system(
        SystemCluster::Approvals,
        EntityId::new(APPROVAL_TARGETS, bucket.slot(), 1),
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
        merge: (BranchId, BranchId),
        digest: MergePlanDigest,
    ) -> Result<Vec<EntityId>, Error> {
        Ok(approvals_of(self.home_rows(), merge, digest)?.0)
    }
}
