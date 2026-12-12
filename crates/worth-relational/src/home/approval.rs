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
use super::receipt::Receipt;
use super::Home;
use crate::commit::RootDelta;
use crate::constraints::{approval_key, Facts};
use crate::git::Resolutions;
use crate::lifecycle::{admit, RecordApprovalOp};
use crate::rows::{ApprovalRow, LoggedWrite, RowKey};
use crate::Error;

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
        // Application code must never run under the publication lock.
        let reviewed = if self.shared.graphs.get().is_some() {
            let root = self.root()?;
            let review = self.graph_review(
                &root,
                (target, source),
                resolutions,
                crate::Reader::new(approver),
            )?;
            if review.plan.2 != expected || !review.landing.preview.conflicts.is_empty() {
                return Err(Error::MergePlanChanged);
            }
            Some((root, review))
        } else {
            None
        };
        let at = self.now()?;
        let key = approval_key(target, source, approver)?;
        let authorization = BranchAuthorization::all_from(self.shared.schema.policy().clone());
        self.moved(&pass, &[], |root| {
            let (into, from, (_, bases), digest) = self.plan(root, target, source, resolutions)?;
            if reviewed.as_ref().map_or(digest != expected, |(seen, _)| {
                !std::ptr::eq(seen.as_ref(), root)
            }) {
                return Err(Error::MergePlanChanged);
            }
            let inputs = merge_inputs(root, (into, from), &bases)?;
            let head = &root.commit(into)?.snapshot.rows;
            let mut touched =
                inputs.touched(&self.shared.schema, &inputs.source_keys, head, None)?;
            if let Some((_, review)) = &reviewed
                && let Some((_, draft)) = &review.draft
                && let Some(candidate) = &review.landing.candidate
            {
                touched.extend(super::merge_gate::touched_rows(
                    &draft.written().into_iter().collect(),
                    [head, candidate.view().rows()],
                )?);
                touched.sort();
                touched.dedup();
            }
            let facts = Facts::new(&root.home_rows, head);
            let at_source = facts.with_branch(&inputs.source);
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
