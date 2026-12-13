//! Recording a merge approval. The plan is decided again and the approver
//! judged on the newest root under the writer lock: a target or source
//! that moved since the approver previewed refuses the approval, and an
//! approver who may not approve on the target, read every row the merge
//! touches there, or enter the source and read them there never records
//! one. The approval is a home row, so no rewind of
//! either branch takes it back; it counts only for the exact plan it names.

use worth_authz::{Audience, BranchAuthorization};
use worth_id::{BranchId, EntityId};
use worth_merge::MergePlanDigest;
use worth_value::Timestamp;

use super::merge_inputs::merge_inputs;
use super::publish::Receipt;
use super::Home;
use crate::Error;
use worth_relational::Resolutions;
use worth_relational::RootDelta;
use worth_relational::{admit, RecordApprovalOp};
use worth_relational::{approval_key, Facts};
use worth_relational::{ApprovalRow, LoggedWrite, RowKey};

impl Home {
    /// Records `approver`'s approval of merging `source` into `target` by
    /// the plan `resolutions` make, which must still digest to `expected`.
    /// A fresh approval of the same merge replaces the approver's earlier
    /// one. Refused when the plan changed, when the approver is inactive,
    /// lacks approve on `target`, or cannot read every row the source's
    /// changes touch.
    pub fn record_approval(
        &self,
        (target, source): (BranchId, BranchId),
        approver: EntityId,
        (resolutions, expected): (&Resolutions, MergePlanDigest),
    ) -> Result<Receipt, Error> {
        let pass = admit::<RecordApprovalOp>(&self.shared.admission)?;
        let key = approval_key(target, source, approver)?;
        let authorization = BranchAuthorization::all_from(self.shared.schema.policy().clone());
        self.moved(&pass, &[], |root, limits| {
            let (into, from, (_, bases), digest) = self.plan(root, target, source, resolutions)?;
            if digest != expected {
                return Err(Error::MergePlanChanged);
            }
            let inputs = merge_inputs(root, (into, from), &bases)?;
            let head = &root.commit(into)?.snapshot.rows;
            let touched = inputs.touched(&self.shared.schema, &inputs.source_keys, head, None)?;
            let facts = Facts::new(&root.home_rows, head);
            let at_source = facts.with_branch(&inputs.source);
            let at = self.now()?;
            limits.grant(root, Audience::new(approver, target, at))?;
            limits.grant(root, Audience::new(approver, source, at))?;
            let admitted = authorization.authorize_approval(
                &facts,
                Audience::new(approver, target, at),
                (source, &at_source),
                &touched,
            );
            at_source.settle()?;
            facts.settle()?;
            admitted?;
            Ok(recorded(key, expected.to_bytes(), at))
        })
    }
}

pub(super) fn recorded(key: RowKey, digest: [u8; 32], at: Timestamp) -> RootDelta {
    let row = ApprovalRow { digest, at };
    RootDelta::Home {
        writes: vec![LoggedWrite::authored(key, Some(row.cell()))],
        effects: Vec::new(),
    }
}
