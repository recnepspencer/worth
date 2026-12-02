//! Read-only Semantic Git catalog reads for any installed program: branches,
//! protection, open obligations, semantic merge previews and raw branch diffs.
use std::num::NonZeroUsize;

use worth_query_host::facade::branches::{BranchEntry, BranchName, PreviewOutcome, RefSpec};
use worth_query_host::{InstallableProgram, Session};

use super::dto::{BranchInfo, BranchRow, MergePreviewView, RawDiffView};
use super::summary::{branch_info, fold_changes, summarize_preview};
use super::values::format_denial;

/// Every branch with its protection and obligations, serving branch first.
pub fn rows<P: InstallableProgram>(session: &Session<'_, P>) -> Result<Vec<BranchRow>, String> {
    list_branches(session)?
        .into_iter()
        .map(|info| branch_row(session, info))
        .collect()
}

/// Every branch the session may read, serving branch first.
pub fn list_branches<P: InstallableProgram>(
    session: &Session<'_, P>,
) -> Result<Vec<BranchInfo>, String> {
    let page_size = NonZeroUsize::new(64).unwrap_or(NonZeroUsize::MIN);
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let page = session
            .branches()
            .list_branches(after.as_deref(), page_size)
            .map_err(format_denial)?;
        out.extend(page.branches().iter().map(branch_info));
        after = page.next_after().map(str::to_owned);
        if after.is_none() {
            break;
        }
    }
    out.sort_by_key(|b| (!b.serving, b.name.clone()));
    Ok(out)
}

/// The catalog entry named `named`, refused when the session cannot find it.
pub fn find_branch<P: InstallableProgram>(
    session: &Session<'_, P>,
    named: &str,
) -> Result<BranchEntry, String> {
    let name = BranchName::new(named).map_err(format_denial)?;
    session
        .branches()
        .branch(&name)
        .map_err(format_denial)?
        .ok_or_else(|| format!("Branch '{named}' was not found."))
}

/// One branch with its protection rules and whether Query work must settle on it.
fn branch_row<P: InstallableProgram>(
    session: &Session<'_, P>,
    info: BranchInfo,
) -> Result<BranchRow, String> {
    let entry = find_branch(session, &info.name)?;
    let catalog = session.branches();
    let protection = catalog.protection(entry.branch()).map_err(format_denial)?;
    let rules = protection.rules;
    let open_obligations = catalog
        .has_open_obligations(entry.branch())
        .map_err(format_denial)?;
    Ok(BranchRow {
        info,
        protected: rules.forbids_direct_writes() || rules.forbids_delete(),
        forbids_direct_writes: rules.forbids_direct_writes(),
        forbids_delete: rules.forbids_delete(),
        requires_merge_ability: rules.requires_merge_ability(),
        requires_review_packet: rules.requires_bound_review_packet(),
        protection_epoch: protection.epoch,
        open_obligations,
    })
}

/// The public `preview_merge` of `source` into `target`, summarized.
pub fn preview_merge<P: InstallableProgram>(
    session: &Session<'_, P>,
    target_name: &str,
    source_name: &str,
) -> Result<MergePreviewView, String> {
    let target = find_branch(session, target_name)?;
    let source = find_branch(session, source_name)?;
    let outcome = session
        .branches()
        .preview_merge(target.branch(), source.branch())
        .map_err(format_denial)?;
    Ok(match outcome {
        PreviewOutcome::AlreadyCurrent => MergePreviewView {
            target: target_name.to_owned(),
            target_rev: target.revision().get(),
            source: source_name.to_owned(),
            source_rev: source.revision().get(),
            already_current: true,
            entities: Vec::new(),
            edges: Vec::new(),
            conflicts: Vec::new(),
            review_token: None,
        },
        PreviewOutcome::Preview(preview) => {
            summarize_preview(target_name, &target, source_name, &source, &preview)
        }
    })
}

/// The public net `diff` from `from_name`'s head to `to_name`'s, folded per record.
pub fn raw_diff<P: InstallableProgram>(
    session: &Session<'_, P>,
    from_name: &str,
    to_name: &str,
) -> Result<RawDiffView, String> {
    let from = find_branch(session, from_name)?;
    let to = find_branch(session, to_name)?;
    let diff = session
        .branches()
        .diff(&RefSpec::Head(from.branch()), &RefSpec::Head(to.branch()))
        .map_err(format_denial)?;
    let (entities, edges) = fold_changes(diff.changes());
    Ok(RawDiffView {
        from: from_name.to_owned(),
        from_rev: from.revision().get(),
        to: to_name.to_owned(),
        to_rev: to.revision().get(),
        entities,
        edges,
    })
}
