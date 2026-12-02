//! S16: equal tips, hidden-only edits, visible rows and an ungranted scope.
use crate::semantic_git_trace::{answered, observed, only, run, Held, Took};
use worth_dst::DstRunner;
use worth_query_host::facade::branches::SemanticChange;

use super::disclosure_court::reference;
use super::program::reviewable;
use super::*;

fn record(
    trace: &mut DstRunner,
    change: &'static str,
    answer: Result<PreviewOutcome, BranchDenial>,
) {
    let (reply, sample) = match answer {
        Ok(PreviewOutcome::AlreadyCurrent) => ("AlreadyCurrent", 0),
        Ok(PreviewOutcome::Preview(preview)) => {
            assert!(preview.scope_filtered() && preview.review().is_none());
            assert!(preview.changes().iter().all(|change| matches!(
                change, SemanticChange::Field { column, .. } if column.field().eq_ignore_ascii_case("title")
            )));
            ("Preview", preview.changes().len() as i64)
        }
        Err(BranchDenial::DisclosureInsufficient) => ("DisclosureInsufficient", 0),
        other => panic!("a scoped preview: {other:?}"),
    };
    observed(
        trace,
        Took {
            branch: "main",
            other: "eco",
            change,
            ..only("ScopedPreview")
        },
        Held {
            reply,
            sample,
            ..Held::default()
        },
    );
}

#[test]
fn scoped_preview_trace_tracks_only_the_shown_title() {
    for (medium, path) in [
        ("memory", None),
        ("directory", Some(home_path("scoped-trace"))),
    ] {
        let room = Stockroom::open(path, 0);
        run(&format!("scoped_preview_{medium}"), 5, |trace| {
            // Both branches start at the same commit, modeled as main and eco.
            let main = room.main();
            room.cut(main, "target");
            let side = room.cut(main, "source");
            answered(trace, only("CreateBranch"), Held::reply("Created"));
            let session = room.session_of("counsel");
            let branches = session.branches();
            let (target, source) = (reference("target"), reference("source"));
            let scope = reviewable();
            let preview = || branches.preview_merge_within(&scope, &target, &source);
            record(trace, "", preview());
            for (change, edit) in [
                ("h", Edit::Reshelve("B1".to_owned())),
                ("a", Edit::Retitle("hex bolt".to_owned())),
            ] {
                room.edit(side, "bolt", edit);
                answered(
                    trace,
                    Took::edit("eco", change, 1),
                    Held::reply("Committed"),
                );
                record(trace, "", preview());
            }
            record(
                trace,
                "outsideGrant",
                branches.preview_merge_within(
                    &reviewable().column(ItemFacts::shelf()),
                    &target,
                    &source,
                ),
            );
        });
    }
}
