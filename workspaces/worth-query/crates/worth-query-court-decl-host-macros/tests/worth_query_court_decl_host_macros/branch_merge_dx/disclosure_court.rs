//! S16: a caller shown part of the product cannot tell apart two worlds that
//! differ only in the rest.
//!
//! Each pair of worlds is one stockroom edited alike, where the second also has
//! edits of what counsel is not shown. Everything counsel can ask is written down
//! in both and compared byte for byte.
use worth_query_host::facade::branches::{
    BranchAbility, CherryPickOptions, CherryPickParent, ConflictKind, DisclosureScope, RefSpec,
    SemanticChange, SemanticDiff,
};

use super::program::reviewable;
use super::*;

fn reference(name: &str) -> RefSpec {
    RefSpec::Branch(named(name))
}

/// Two worlds that differ only in what counsel is not shown.
type Pair = [Stockroom; 2];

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

fn in_memory_worlds(shown: impl Fn(&Stockroom), hidden: impl Fn(&Stockroom)) -> Pair {
    worlds([None, None], shown, hidden)
}

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

/// Changes of everything counsel is shown, on both branches.
fn shown_edits(room: &Stockroom) {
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
fn hidden_edits(room: &Stockroom, branch: &str) {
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
fn transcript(room: &Stockroom, scope: &DisclosureScope<StockSchema>) -> String {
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
const ASKED: [(&str, &str); 6] = [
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

fn preview(room: &Stockroom, into: &str, from: &str) -> PreviewOutcome {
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
    let wider = reviewable().column(ItemFacts::shelf());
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
    hidden_edits_are_not_seen(&in_memory_worlds(shown_edits, hide_everywhere));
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
    let pair = in_memory_worlds(shown_edits, |room| {
        for (branch, shelf) in [("target", "T"), ("source", "S")] {
            let branch = room.branch(branch);
            room.edit(branch, "nut", Edit::Reshelve(shelf.to_owned()));
            room.edit(branch, "nut", Edit::Note(shelf.to_owned()));
            room.edit(branch, "bolt", Edit::Restrict("cold".to_owned()));
        }
        let cut = Edit::Unrestrict("cold".to_owned());
        room.edit(room.branch("source"), "bolt", cut);
    });
    same_transcript(&pair);
}

/// Of two bases, which is first follows from the order of commits, hidden ones
/// among them.
#[test]
fn a_counter_of_a_criss_cross_says_nothing_of_the_order_of_its_bases() {
    let pair = [false, true].map(|differs| {
        let room = Stockroom::open(None, 0);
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
    let pair = in_memory_worlds(
        |room| {
            for branch in ["target", "source"] {
                room.edit(room.branch(branch), "bolt", Edit::Receive(-80));
            }
        },
        |room| hidden_edits(room, "source"),
    );
    same_transcript(&pair);
    let PreviewOutcome::Preview(shown) = preview(&pair[1], "target", "source") else {
        panic!("the counts merge");
    };
    assert!(shown.scope_filtered() && shown.conflicts().is_empty());
}

/// What is shown still conflicts, and a hidden edit beside it hides none of it.
#[test]
fn a_shown_conflict_is_reported_alike() {
    let pair = in_memory_worlds(
        |room| {
            room.edit(room.branch("target"), "bolt", title("long bolt"));
            room.edit(room.branch("source"), "bolt", title("hex bolt"));
        },
        |room| hidden_edits(room, "source"),
    );
    same_transcript(&pair);
    let PreviewOutcome::Preview(shown) = preview(&pair[1], "target", "source") else {
        panic!("the titles differ");
    };
    let [conflict] = shown.conflicts() else {
        panic!("one title conflicts: {shown:?}");
    };
    assert_eq!(conflict.kind(), ConflictKind::BothModified);
}

/// M6b: a scope beyond the grant is refused alike, whether or not anything hidden
/// changed, and before anything is looked up.
#[test]
fn a_scope_beyond_the_grant_is_refused_alike_and_before_any_read() {
    let pair = in_memory_worlds(shown_edits, |room| hidden_edits(room, "source"));
    let wider = || reviewable().column(ItemFacts::shelf());
    let pinned = DisclosureScope::new().relation(Pinned::reference());
    for scope in [&wider(), &pinned] {
        let [seen, other] = pair.each_ref().map(|room| transcript(room, scope));
        assert_eq!(seen, other);
        let refused = seen.matches("DisclosureInsufficient").count();
        assert_eq!(refused, 2 * ASKED.len(), "{seen}");
    }
    for room in &pair {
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
    let pair = in_memory_worlds(shown_edits, |room| hidden_edits(room, "source"));
    for room in &pair {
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
    in_memory(|room| {
        for name in ["base", "target", "source"] {
            room.cut(room.main(), name);
        }
        shown_edits(&room);
        let session = room.session_of("counsel");
        let branches = session.branches();
        let (from, to) = (reference("base"), reference("source"));
        let titles = DisclosureScope::new().column(ItemFacts::title());
        let diff = branches.diff_within(&titles, &from, &to).expect("granted");
        let shown = format!("{:?}", diff.changes());
        assert!(shown.contains("hex bolt") && !shown.contains("OnHand"));
        let labels = DisclosureScope::new().relation(Labelled::reference());
        let diff = branches.diff_within(&labels, &from, &to).expect("granted");
        assert!(format!("{:?}", diff.changes()).contains("cold"));
        assert!(diff.records_read().is_none() && diff.commits_walked().is_none());
    });
}
