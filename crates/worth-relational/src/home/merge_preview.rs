//! The law probe of a merge preview: a three-way merge whose rows merge
//! cleanly is checked against the graph laws and row rules exactly as its
//! merge commit would be, so the preview reports as a conflict each
//! refusal the merge itself would meet, and a clean preview is a merge the
//! laws admit.

use worth_id::BranchId;

use super::merging::MergeInputs;
use super::Home;
use crate::git::{ConflictKind, MergeConflict, Resolutions};
use crate::lifecycle::{GatePass, PreviewMergeOp};
use crate::rows::directory_key;
use crate::Error;

impl Home {
    /// The conflicts a three-way merge of `inputs` into `target` would
    /// meet: its row conflicts, else the law or row rule its merged rows
    /// break — the unique claims the merge moves included — as one
    /// [`ConflictKind::Law`] conflict at the entity refused.
    pub(super) fn previewed_conflicts(
        &self,
        pass: &GatePass<PreviewMergeOp>,
        target: BranchId,
        inputs: &MergeInputs,
        resolutions: &Resolutions,
    ) -> Result<Vec<MergeConflict>, Error> {
        let rows = (&inputs.bases[..], &inputs.source);
        match self.three_way(pass, target, rows, &inputs.keys, resolutions) {
            Ok((mut tx, conflicts)) => match conflicts.is_empty() {
                true => law_conflicts(tx.check()),
                false => Ok(conflicts),
            },
            Err(refused) => law_conflicts(Err(refused)),
        }
    }
}

/// A law or row-rule refusal of the merged rows as the one conflict it
/// stands for; any other refusal is the preview's own.
fn law_conflicts(checked: Result<(), Error>) -> Result<Vec<MergeConflict>, Error> {
    let entity = match checked {
        Ok(()) => return Ok(Vec::new()),
        Err(
            Error::Law { entity, .. } | Error::OneOf { entity } | Error::Invariant { entity, .. },
        ) => entity,
        Err(other) => return Err(other),
    };
    Ok(vec![MergeConflict {
        key: directory_key(entity),
        kind: ConflictKind::Law,
    }])
}
