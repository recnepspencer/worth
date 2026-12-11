//! Recorded merge approvals as home rows: one row per target, source and
//! approver, holding the plan it approves. They are home rows, so no undo,
//! redo or checkout of either branch takes one back, and a merge reads
//! them through its tracked home draft, so an approval recorded or replaced
//! while it seals refuses it at the fence rather than going unseen.

use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_merge::MergePlanDigest;

use super::authority::Facts;
use crate::rows::{ApprovalRow, RowKey, RowRead, SystemCluster, NO_ITEM};
use crate::Error;

/// The table approval keys name their target branch in.
const APPROVAL_TARGETS: TableId = TableId::new(u32::MAX - 6);

/// The key of `approver`'s approval of merging `source` into `target`.
pub(crate) fn approval_key(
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

/// Every principal whose recorded approval of merging `source` into
/// `target` approves exactly the plan `digest`, in id order.
pub(crate) fn approvers_of<R: RowRead + ?Sized>(
    home: &R,
    merge: (BranchId, BranchId),
    digest: MergePlanDigest,
) -> Result<Vec<EntityId>, Error> {
    Ok(approvals_of(home, merge, digest)?.0)
}

/// Every principal with a recorded approval of merging `source` into
/// `target`: those approving exactly the plan `digest`, then those
/// approving another plan of it, each in id order.
pub(crate) fn approvals_of<R: RowRead + ?Sized>(
    home: &R,
    (target, source): (BranchId, BranchId),
    digest: MergePlanDigest,
) -> Result<(Vec<EntityId>, Vec<EntityId>), Error> {
    let range = approval_key(target, source, NO_ITEM)?.items_range();
    let (mut approvers, mut stale, mut corrupt) = (Vec::new(), Vec::new(), None);
    home.rows(
        &range,
        &mut |key, fields| match ApprovalRow::decode(fields) {
            Ok(row) if row.digest == digest.to_bytes() => approvers.push(key.item()),
            Ok(_) => stale.push(key.item()),
            Err(error) => corrupt = Some(error),
        },
    )?;
    corrupt.map_or(Ok((approvers, stale)), Err)
}

impl<H: RowRead + ?Sized, B: RowRead + ?Sized> Facts<'_, H, B> {
    /// [`approvers_of`] read through these facts' home rows.
    pub(crate) fn approvers(
        &self,
        merge: (BranchId, BranchId),
        digest: MergePlanDigest,
    ) -> Result<Vec<EntityId>, Error> {
        approvers_of(self.home_rows(), merge, digest)
    }
}
