//! Read-only merge drafting entry points.
use super::*;

/// Whether a preview also reads the target's changes from the comparison base.
#[derive(Clone, Copy)]
pub enum WorthQueryMergePreviewDetail {
    Settlement,
    WithTargetChanges,
}

/// What merging `source` into `target` would do.
pub fn preview_branch_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    disclosed: &WorthQueryAdmittedDisclosure,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    detail: WorthQueryMergePreviewDetail,
) -> Result<WorthQueryPreviewOutcome, Denial> {
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &disclosed.0,
        resolutions: &WorthQueryMergeResolutions::NONE,
        purpose: match detail {
            WorthQueryMergePreviewDetail::Settlement => DraftPurpose::Preview,
            WorthQueryMergePreviewDetail::WithTargetChanges => {
                DraftPurpose::PreviewWithTargetChanges
            }
        },
    };
    Ok(match decide(application, phase, policies, drafting)? {
        Decided::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
        Decided::Conflicted(preview) | Decided::Shown(preview) | Decided::Clean(preview, _) => {
            WorthQueryPreviewOutcome::Preview(preview)
        }
    })
}

/// What merging `source` into `target` makes of the whole product once the
/// conflicts `resolutions` names are settled by the sides it chose. Nothing moves.
pub fn preview_resolved_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    resolutions: &WorthQueryMergeResolutions,
) -> Result<WorthQueryPreviewOutcome, Denial> {
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &Projection::Whole,
        resolutions,
        purpose: DraftPurpose::Preview,
    };
    Ok(match decide(application, phase, policies, drafting)? {
        Decided::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
        Decided::Conflicted(preview) | Decided::Shown(preview) | Decided::Clean(preview, _) => {
            WorthQueryPreviewOutcome::Preview(preview)
        }
    })
}
