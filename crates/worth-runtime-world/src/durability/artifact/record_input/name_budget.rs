//! Retained text budget of World artifact input.
use super::*;

impl WorldArtifactInput<'_> {
    pub(in crate::durability::artifact) fn name_bytes(&self) -> Result<usize, Denial> {
        match self {
            Self::Branch { head, .. }
            | Self::BranchClosed { head, .. }
            | Self::ReferencePolicy { head, .. } => Ok(head.name.len()),
            Self::RootAdopted {
                expected,
                selected,
                group_label,
                ..
            } => movement_name_bytes(
                expected,
                selected,
                group_label.as_ref().map_or(0, |label| label.len()),
            ),
            Self::Navigated {
                expected,
                selected,
                principal,
                group_label,
                ..
            } => movement_name_bytes(
                expected,
                selected,
                principal.as_ref().map_or(0, |principal| {
                    principal.issuer().len() + principal.subject().len()
                }) + group_label.as_ref().map_or(0, |label| label.len()),
            ),
            Self::HistoryRetired { commits, .. } => commits
                .len()
                .checked_mul(std::mem::size_of::<DurableCompositeCommitIdentity>())
                .ok_or(WorldDurableFrameDenial::SizeLimit.into()),
            Self::OpenAttempt(open) => open.name_bytes(),
            Self::CreationIntent(intent) | Self::BranchCreated { intent, .. } => {
                intent.name_bytes()
            }
            Self::CreationReleased { association, .. } => Ok(association.branch().name().len()),
            Self::Released { association, .. }
            | Self::Continued { association, .. }
            | Self::PlannedSignalLeg { association, .. } => Ok(association.branch().name().len()),
        }
    }
}

fn movement_name_bytes(
    expected: &WorldHeadInput<'_>,
    selected: &WorldHeadInput<'_>,
    metadata: usize,
) -> Result<usize, Denial> {
    expected
        .name
        .len()
        .checked_add(selected.name.len())
        .and_then(|names| names.checked_add(metadata))
        .ok_or(WorldDurableFrameDenial::SizeLimit.into())
}
