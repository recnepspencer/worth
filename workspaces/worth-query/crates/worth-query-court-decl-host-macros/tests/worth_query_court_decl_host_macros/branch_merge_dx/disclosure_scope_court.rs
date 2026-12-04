//! S16: a scope beyond what counsel is granted is refused alike in both worlds
//! of a pair, before anything is read, and part of the product never settles a
//! change, on each medium.
use worth_query_host::facade::branches::{
    BranchAbility, CherryPickOptions, CherryPickParent, DisclosureScope,
};

use super::disclosure_court::{
    hidden_edits, on_each_medium_worlds, reference, shown_edits, transcript, Pair, ASKED,
};
use super::program::reviewable;
use super::*;

/// M6b: a scope beyond the grant is refused alike, whether or not anything hidden
/// changed, and before anything is looked up.
#[test]
fn a_scope_beyond_the_grant_is_refused_alike_and_before_any_read() {
    on_each_medium_worlds("wider-scope", shown_edits, hidden_in_source, refused_alike);
}

fn hidden_in_source(room: &Stockroom) {
    hidden_edits(room, "source");
}

fn refused_alike(pair: &Pair) {
    let wider = || reviewable().column(ItemRow::COL.shelf);
    let pinned = DisclosureScope::new().relation(Pinned::reference());
    for scope in [&wider(), &pinned] {
        let [seen, other] = pair.each_ref().map(|room| transcript(room, scope));
        assert_eq!(seen, other);
        let refused = seen.matches("DisclosureInsufficient").count();
        assert_eq!(refused, 2 * ASKED.len(), "{seen}");
    }
    for room in pair {
        let session = room.session_of("counsel");
        let missing = reference("no-such-branch");
        let refused = session.branches().diff_within(&wider(), &missing, &missing);
        assert!(
            matches!(refused, Err(BranchDenial::DisclosureInsufficient)),
            "the scope is judged before the branch is looked for: {refused:?}"
        );
    }
}

/// Part of the product is enough to look at, and the whole is needed to settle:
/// nothing moves, whichever way it is asked.
#[test]
fn settling_needs_the_whole_product() {
    on_each_medium_worlds("settling", shown_edits, hidden_in_source, nothing_settles);
}

fn nothing_settles(pair: &Pair) {
    for room in pair {
        let source = room.kept_head("source");
        let (target, from) = (room.branch("target"), room.branch("source"));
        let at = room.revision(target);
        let session = room.session_of("counsel");
        let branches = session.branches();
        let (commit, parent) = (reference("source"), CherryPickParent::Single);
        let options = CherryPickOptions::default();
        let Ok(PreviewOutcome::Preview(whole)) = room.preview(target, from) else {
            panic!("the owner previews the merge");
        };
        for refused in [
            branches
                .merge(target, from, whole.review().unwrap())
                .map(drop),
            branches
                .cherry_pick(target, at, &commit, parent, options)
                .map(drop),
            branches
                .revert_commit(target, at, &commit, parent)
                .map(drop),
        ] {
            assert!(
                matches!(
                    refused,
                    Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches))
                ),
                "{refused:?}"
            );
        }
        let by_commit = branches.diff_within(&reviewable(), &source.commit, &source.commit);
        assert!(
            matches!(by_commit, Err(BranchDenial::HistoryNotDisclosed)),
            "{by_commit:?}"
        );
        assert_eq!(room.revision(target), at, "nothing moved");
    }
}

/// A column is read with the keys its record corresponds by, and a relation with
/// the records it joins, so a scope that names neither still needs both granted.
#[test]
fn a_scope_needs_what_reading_it_reads() {
    on_each_medium("scope-reads", |room| {
        for name in ["base", "target", "source"] {
            room.cut(room.main(), name);
        }
        shown_edits(&room);
        let session = room.session_of("counsel");
        let branches = session.branches();
        let (from, to) = (reference("base"), reference("source"));
        let titles = DisclosureScope::new().column(ItemRow::COL.title);
        let diff = branches.diff_within(&titles, &from, &to).expect("granted");
        let shown = format!("{:?}", diff.changes());
        assert!(shown.contains("hex bolt") && !shown.contains("OnHand"));
        let labels = DisclosureScope::new().relation(Labelled::reference());
        let diff = branches.diff_within(&labels, &from, &to).expect("granted");
        assert!(format!("{:?}", diff.changes()).contains("cold"));
        assert!(diff.records_read().is_none() && diff.commits_walked().is_none());
    });
}
