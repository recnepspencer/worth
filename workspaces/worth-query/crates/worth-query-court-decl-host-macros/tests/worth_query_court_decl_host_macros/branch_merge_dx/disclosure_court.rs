//! S16: a caller shown part of the product cannot tell apart two worlds that
//! differ only in the rest, on each medium.
//!
//! Each pair of worlds is one stockroom edited alike, where the second also has
//! edits of what counsel is not shown. Everything counsel can ask is written down
//! in both and compared byte for byte. Refusals of a scope beyond the grant are
//! in `disclosure_scope_court`.
use worth_query_host::facade::branches::{
    ConflictKind, DisclosureScope, RefSpec, SemanticChange, SemanticDiff,
};

use super::program::reviewable;
use super::*;

pub(super) fn reference(name: &str) -> RefSpec {
    RefSpec::Branch(named(name))
}

/// Two worlds that differ only in what counsel is not shown.
pub(super) type Pair = [Stockroom; 2];

/// Build both worlds at `paths`. `hidden` edits only the second, before and after
/// the edits they share.
fn worlds(
    paths: [Option<PathBuf>; 2],
    shown: impl Fn(&Stockroom),
    hidden: impl Fn(&Stockroom),
) -> Pair {
    let mut differs = [false, true].into_iter();
    paths.map(|path| {
        let room = Stockroom::open(path, 0);
        let differs = differs.next().expect("two worlds");
        for name in ["base", "target", "source", "quiet"] {
            room.cut(room.main(), name);
        }
        if differs {
            hidden(&room);
        }
        shown(&room);
        if differs {
            hidden(&room);
        }
        room
    })
}

/// Run `court` on a pair of Memory worlds, then on a pair of Directory worlds.
pub(super) fn on_each_medium_worlds(
    label: &str,
    shown: impl Fn(&Stockroom),
    hidden: impl Fn(&Stockroom),
    court: impl Fn(&Pair),
) {
    court(&worlds([None, None], &shown, &hidden));
    let paths = ["alike", "hidden"].map(|world| Some(home_path(&format!("{label}-{world}"))));
    court(&worlds(paths, &shown, &hidden));
}

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

/// Changes of everything counsel is shown, on both branches.
pub(super) fn shown_edits(room: &Stockroom) {
    let (target, source) = (room.branch("target"), room.branch("source"));
    room.edit(target, "bolt", Edit::Receive(-5));
    room.edit(target, "nut", title("wing nut"));
    room.edit(source, "bolt", Edit::Receive(-20));
    room.edit(source, "bolt", title("hex bolt"));
    room.edit(source, "nut", Edit::Label("cold".to_owned()));
    room.edit(
        source,
        "washer",
        Edit::Stock {
            title: "washer".to_owned(),
            on_hand: 3,
        },
    );
}

/// Edits of one branch that counsel is not shown: columns of shown records, edges
/// of hidden relations, and the births those take.
pub(super) fn hidden_edits(room: &Stockroom, branch: &str) {
    static ROUND: AtomicU64 = AtomicU64::new(0);
    let round = ROUND.fetch_add(1, Ordering::Relaxed);
    let branch = room.branch(branch);
    room.edit(branch, "bolt", Edit::Reshelve(format!("shelf {round}")));
    room.edit(branch, "nut", Edit::Note(format!("note {round}")));
    room.edit(branch, "nut", Edit::Adjust(round as i64 + 1));
    room.edit(branch, "bolt", Edit::Pin("cold".to_owned(), round));
    room.edit(branch, "bolt", Edit::Restrict("heavy".to_owned()));
}

/// Everything one diff says: whole, and by pages of every size.
fn diffed(diff: Result<SemanticDiff, BranchDenial>) -> String {
    let diff = match diff {
        Ok(diff) => diff,
        Err(denial) => return format!("{denial:?}"),
    };
    let mut written = format!("{diff:?}\n");
    for limit in 1..=diff.changes().len() + 1 {
        let mut cursor = None;
        loop {
            let page = diff.page(cursor, limit);
            written.push_str(&format!("{limit}: {page:?}\n"));
            cursor = page.next();
            if cursor.is_none() {
                break;
            }
        }
    }
    written
}

/// Everything counsel can ask of the branches, and every answer.
pub(super) fn transcript(room: &Stockroom, scope: &DisclosureScope<StockSchema>) -> String {
    let session = room.session_of("counsel");
    let branches = session.branches();
    let mut written = String::new();
    for (from, to) in ASKED {
        let (from_ref, to_ref) = (reference(from), reference(to));
        let diff = diffed(branches.diff_within(scope, &from_ref, &to_ref));
        let preview = branches.preview_merge_within(scope, &from_ref, &to_ref);
        written.push_str(&format!("{from} {to}\n{diff}{preview:?}\n"));
        for whole in [
            branches.diff(&from_ref, &to_ref).map(drop),
            branches
                .preview_merge(room.branch(from), room.branch(to))
                .map(drop),
        ] {
            written.push_str(&format!("{whole:?}\n"));
        }
    }
    written
}

/// Each side against its base, both ways round, a branch against itself, and a
/// branch no shown edit moved against its base.
pub(super) const ASKED: [(&str, &str); 6] = [
    ("base", "source"),
    ("target", "source"),
    ("source", "target"),
    ("source", "source"),
    ("base", "quiet"),
    ("quiet", "base"),
];

fn same_transcript([alike, hidden]: &Pair) -> String {
    let scope = reviewable();
    let seen = transcript(alike, &scope);
    assert_eq!(
        seen,
        transcript(hidden, &scope),
        "the worlds look the same to counsel"
    );
    seen
}

pub(crate) fn preview(room: &Stockroom, into: &str, from: &str) -> PreviewOutcome {
    let session = room.session_of("counsel");
    let preview =
        session
            .branches()
            .preview_merge_within(&reviewable(), &reference(into), &reference(from));
    preview.expect("counsel may preview what it may be shown")
}

/// M6a, M6b and equal tips: hidden edits beside shown ones, and alone, add no row,
/// change no page and refuse nothing. A scope that reaches them is refused alike.
fn hidden_edits_are_not_seen(pair: &Pair) {
    let seen = same_transcript(pair);
    for shown in ["hex bolt", "washer", "cold", "OnHand"] {
        assert!(seen.contains(shown), "counsel is shown {shown}");
    }
    for withheld in [
        "Shelf",
        "Notes",
        "Balance",
        "Restricted",
        "Pinned",
        "EntityId",
    ] {
        assert!(!seen.contains(withheld), "counsel is not shown {withheld}");
    }
    let wider = reviewable().column(ItemRow::COL.shelf);
    let [denied, also_denied] = pair.each_ref().map(|room| transcript(room, &wider));
    assert_eq!(denied, also_denied);
    for room in pair {
        assert!(
            matches!(
                preview(room, "base", "quiet"),
                PreviewOutcome::AlreadyCurrent
            ),
            "one commit or only hidden edits, there is nothing to do"
        );
    }
    let [_, hidden] = pair;
    let owner = hidden.preview(hidden.branch("base"), hidden.branch("quiet"));
    assert!(
        matches!(owner, Ok(PreviewOutcome::Preview(_))),
        "the owner is shown what counsel is not: {owner:?}"
    );
}

fn hide_everywhere(room: &Stockroom) {
    for branch in ["target", "source", "quiet"] {
        hidden_edits(room, branch);
    }
}

#[test]
fn hidden_edits_change_no_answer() {
    on_each_medium_worlds(
        "disclosed-live",
        shown_edits,
        hide_everywhere,
        hidden_edits_are_not_seen,
    );
}

#[test]
fn hidden_edits_change_no_answer_of_a_reopened_home() {
    let paths = ["alike", "hidden"].map(|world| Some(home_path(&format!("disclosed-{world}"))));
    let pair = worlds(paths, shown_edits, hide_everywhere);
    hidden_edits_are_not_seen(&pair.map(Stockroom::reopened));
}

/// Edits that conflict, or would be refused outright, are as hidden as any other.
#[test]
fn a_hidden_conflict_or_refusal_changes_no_answer() {
    let hidden = |room: &Stockroom| {
        for (branch, shelf) in [("target", "T"), ("source", "S")] {
            let branch = room.branch(branch);
            room.edit(branch, "nut", Edit::Reshelve(shelf.to_owned()));
            room.edit(branch, "nut", Edit::Note(shelf.to_owned()));
            room.edit(branch, "bolt", Edit::Restrict("cold".to_owned()));
        }
        let cut = Edit::Unrestrict("cold".to_owned());
        room.edit(room.branch("source"), "bolt", cut);
    };
    on_each_medium_worlds("hidden-conflict", shown_edits, hidden, |pair| {
        same_transcript(pair);
    });
}

/// Of two bases, which is first follows from the order of commits, hidden ones
/// among them.
#[test]
fn a_counter_of_a_criss_cross_says_nothing_of_the_order_of_its_bases() {
    for directory in [false, true] {
        criss_cross_bases_are_not_seen(directory);
    }
}

fn criss_cross_bases_are_not_seen(directory: bool) {
    let pair = [false, true].map(|differs| {
        let path = directory.then(|| home_path(&format!("criss-cross-{differs}")));
        let room = Stockroom::open(path, 0);
        let [target, source] = ["target", "source"].map(|name| room.cut(room.main(), name));
        room.edit(target, "bolt", Edit::Receive(-3));
        room.edit(source, "bolt", Edit::Receive(-5));
        if differs {
            hidden_edits(&room, "target");
        }
        let was_target = room.cut(target, "was-target");
        let was_source = room.cut(source, "was-source");
        room.merged(target, was_source);
        room.merged(source, was_target);
        room.edit(target, "bolt", Edit::Receive(-7));
        room.edit(source, "bolt", Edit::Receive(-11));
        room
    });
    let seen = pair.each_ref().map(|room| {
        let PreviewOutcome::Preview(shown) = preview(room, "target", "source") else {
            panic!("the counts merge");
        };
        let decided = shown.changes().iter().find_map(|change| match change {
            SemanticChange::Field { decision, .. } => decision.as_ref(),
            _ => None,
        });
        assert!(decided.expect("the count is decided").counter().is_none());
        format!("{shown:?}")
    });
    assert_eq!(seen[0], seen[1]);
    let [_, hidden] = pair;
    let (target, source) = (hidden.branch("target"), hidden.branch("source"));
    let Ok(PreviewOutcome::Preview(whole)) = hidden.preview(target, source) else {
        panic!("the owner previews the merge");
    };
    assert_eq!(whole.bases().len(), 2, "a criss-cross");
}

/// A rule reads the whole product, so a scoped preview does not say whether one
/// holds.
#[test]
fn a_rule_of_the_whole_product_is_not_judged_for_part_of_it() {
    let shown = |room: &Stockroom| {
        for branch in ["target", "source"] {
            room.edit(room.branch(branch), "bolt", Edit::Receive(-80));
        }
    };
    let hidden = |room: &Stockroom| hidden_edits(room, "source");
    on_each_medium_worlds("whole-rule", shown, hidden, |pair| {
        same_transcript(pair);
        let PreviewOutcome::Preview(shown) = preview(&pair[1], "target", "source") else {
            panic!("the counts merge");
        };
        assert!(shown.scope_filtered() && shown.conflicts().is_empty());
    });
}

/// What is shown still conflicts, and a hidden edit beside it hides none of it.
#[test]
fn a_shown_conflict_is_reported_alike() {
    let shown = |room: &Stockroom| {
        room.edit(room.branch("target"), "bolt", title("long bolt"));
        room.edit(room.branch("source"), "bolt", title("hex bolt"));
    };
    let hidden = |room: &Stockroom| hidden_edits(room, "source");
    on_each_medium_worlds("shown-conflict", shown, hidden, |pair| {
        same_transcript(pair);
        let PreviewOutcome::Preview(shown) = preview(&pair[1], "target", "source") else {
            panic!("the titles differ");
        };
        let [conflict] = shown.conflicts() else {
            panic!("one title conflicts: {shown:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
    });
}
