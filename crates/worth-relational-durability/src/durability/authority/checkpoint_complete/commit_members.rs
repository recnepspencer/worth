//! `CHK24` commit-index pages of one complete capture.
//!
//! Pages are built once the regions installed the selected roots, so the
//! inline heads match them. Prior prefix pages the destination already holds
//! are carried; every other page is written with its exact bytes.
use super::permanent_members::PermanentMembers;
use crate::durability::data::*;
use contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial as Denial;
use std::collections::BTreeSet;
use worth_relational_branch::internal_port::history::commit::index_entry::RelationalCommitIndexEntry as Entry;
use worth_relational_contracts::internal_port as contracts;

pub(super) fn install(
    draft: &mut RelationalCheckpointManifestDraft,
    rows: &[Entry],
    prior: Option<&worth_relational_branch::internal_port::history::commit::paged_index::reader::ColdCommitIndex>,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
    members: &mut PermanentMembers<'_, '_, '_, '_>,
) -> Result<(), Denial> {
    let RelationalCheckpointArtifactPolicy::ExternalMembers {
        current_members, ..
    } = placement;
    let held = current_members.iter().copied().collect::<BTreeSet<_>>();
    let roots = draft.roots.iter().map(|root| root.commit_id).collect();
    use crate::durability::log::native_checkpoint_codec::commit_pages;
    let start = commit_pages::carry_start(prior.map(|prior| prior.descriptor().as_ref()));
    let rows = usize::try_from(start - 1)
        .ok()
        .and_then(|skip| rows.get(skip..))
        .ok_or(Denial::OriginalAuthorityUnavailable)?;
    let index = commit_pages::emit_commit_rows(
        prior,
        rows,
        &roots,
        commit_pages::CommitPageCarry::Held(&held),
        members,
    )
    .map_err(Denial::Durability);
    let index = members.page_result(index)?;
    for locator in index.page_members() {
        if held.contains(&locator) {
            members.record(RelationalCheckpointMember::Carried { locator })?;
        }
    }
    draft.commits = index;
    Ok(())
}

/// Seals the frozen branch naming and group state into `CHK24` pages and adds
/// their members to `members`, carrying pages the destination already holds.
pub(super) fn install_naming(
    draft: &mut RelationalCheckpointManifestDraft,
    frozen: &worth_relational_lineage::internal_port::runtime::state::subsystems::lineage::FrozenLineageNaming,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
    members: &mut PermanentMembers<'_, '_, '_, '_>,
) -> Result<(), Denial> {
    let RelationalCheckpointArtifactPolicy::ExternalMembers {
        current_members, ..
    } = placement;
    let held = current_members.iter().copied().collect::<BTreeSet<_>>();
    use crate::durability::log::native_checkpoint_codec::naming_pages;
    let required: Vec<_> = draft
        .branch_cells
        .iter()
        .filter(|cell| {
            matches!(
                cell.observation.target(),
                worth_foundational::FoundationalBranchTarget::Basis(_)
            )
        })
        .map(|cell| cell.branch_id.clone())
        .collect();
    let naming = naming_pages::emit_naming_state(
        frozen,
        &required,
        naming_pages::NamingPageCarry::Held(&held),
        members,
    )
    .map_err(Denial::Durability);
    let naming = members.page_result(naming)?;
    for locator in naming.page_members() {
        if held.contains(&locator) {
            members.record(RelationalCheckpointMember::Carried { locator })?;
        }
    }
    draft.naming = naming;
    Ok(())
}
