//! A refused commit leaves no branch obligation behind: the diverged branch it
//! was refused on previews and merges at once, with no later commit to clear it.
use super::handler::CLASSIFIED;
use super::*;

/// Diverge `main` from a side branch, so a preview has work to compare.
fn diverged(room: &Stockroom) -> (Branch, Branch) {
    let main = room.main();
    room.edit(main, "bolt", Edit::Receive(5));
    let side = room.cut(main, "replanned");
    room.edit(side, "nut", Edit::Receive(3));
    room.edit(main, "bolt", Edit::Receive(2));
    (main, side)
}

fn refuse(room: &Stockroom, branch: Branch, sku: &str, edit: Edit) {
    let session = room.session();
    let at = room.revision(branch);
    let shown = format!("{edit:?}");
    session
        .on_branch(branch)
        .run(EditStock {
            sku: sku.to_owned(),
            by: 900,
            edit,
        })
        .expect_err(&shown);
    assert_eq!(room.revision(branch), at, "{shown} commits nothing");
}

/// Both directions preview at once, and the branch reports no obligation.
fn previews_clear(room: &Stockroom, main: Branch, side: Branch) {
    let session = room.session();
    let branches = session.branches();
    for branch in [main, side] {
        assert!(!branches.has_open_obligations(branch).unwrap());
    }
    for (into, from) in [(main, side), (side, main)] {
        let preview = branches.preview_merge(into, from);
        assert!(
            matches!(preview, Ok(PreviewOutcome::Preview(_))),
            "the refused commit leaves custody clear: {preview:?}",
        );
    }
}

#[test]
fn an_invariant_refused_commit_leaves_the_diverged_branch_mergeable() {
    on_each_medium("refused-invariant", |room| {
        let (main, side) = diverged(&room);
        refuse(&room, main, "bolt", Edit::Receive(-1_000));
        previews_clear(&room, main, side);
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "nut"), room.on_hand(side, "nut"));
    });
}

#[test]
fn a_body_refused_commit_leaves_the_diverged_branch_mergeable() {
    on_each_medium("refused-body", |room| {
        let (main, side) = diverged(&room);
        let classified = format!("{CLASSIFIED}7");
        refuse(&room, main, "bolt", Edit::Retitle(classified));
        refuse(&room, main, "bolt", Edit::Retitle(String::new()));
        previews_clear(&room, main, side);
        room.merged(main, side);
    });
}

#[test]
fn a_uniqueness_refused_commit_leaves_the_diverged_branch_mergeable() {
    on_each_medium("refused-unique", |room| {
        let (main, side) = diverged(&room);
        let barcode = || "0042".to_owned();
        room.edit(main, "gear", Edit::StockUnder { barcode: barcode() });
        refuse(&room, main, "cog", Edit::StockUnder { barcode: barcode() });
        previews_clear(&room, main, side);
        room.merged(main, side);
    });
}

#[test]
fn a_refused_commit_on_the_side_leaves_both_branches_mergeable() {
    on_each_medium("refused-side", |room| {
        let (main, side) = diverged(&room);
        refuse(&room, side, "nut", Edit::Receive(-1_000));
        previews_clear(&room, main, side);
        room.merged(main, side);
    });
}
