//! The Branches tab's multi-lane graph walks only the branches on show,
//! pages older commits on demand, and compares a pair as a 3-way merge
//! preview or a raw diff whose hunks a reader filters and pages.
use worth_devtools::capture::branches::{
    filter_hunks, graph_of, BranchGraph, BranchesDetail, ChangeOrigin, DiffFilter, DiffMode,
    EntityHunk, HunkLine, LineSign, COMMIT_PAGE,
};
use worth_devtools::DevToolsState;

use super::board::Board;
use super::{captured, serving};

fn detail(state: &DevToolsState) -> &BranchesDetail {
    captured(state).branches.shown().expect("the owner reads branches")
}

fn graph(state: &DevToolsState) -> &BranchGraph {
    detail(state).graph.as_ref().expect("the graph is read")
}

fn lanes(state: &DevToolsState) -> Vec<String> {
    graph(state).lanes.iter().map(|tip| tip.name.clone()).collect()
}

fn hunk<'a>(state: &'a DevToolsState, key: &str) -> &'a EntityHunk {
    let hunks = &detail(state).hunks;
    hunks.iter().find(|hunk| hunk.key == key).unwrap_or_else(|| panic!("{key} changed: {hunks:?}"))
}

/// `side` relabels UX-1, logs hours and opens UX-2 apart from main; `spare`
/// is cut too but is neither serving, compared nor pinned.
fn diverged(board: &Board, state: &mut DevToolsState) -> String {
    let main = board.main();
    let side = board.cut(main, "side");
    board.cut(main, "spare");
    board.relabel(main, "UX-1", "main-label");
    board.relabel(side, "UX-1", "side-label");
    board.log_hours(main, "OPS-1", 2);
    board.log_hours(side, "OPS-1", 5);
    board.open_task(side, "UX-2");
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    let main_name = serving(state);
    state.select_branches(&main_name, "side");
    state.refresh(&board.home, &owner);
    main_name
}

#[test]
fn the_graph_draws_only_the_serving_branch_and_the_compared_pair_forking_at_their_base() {
    let board = Board::open("graph-lanes");
    let mut state = DevToolsState::default();
    let main = diverged(&board, &mut state);
    assert_eq!(lanes(&state), [main.clone(), "side".to_owned()], "spare's history is not walked");
    let graph = graph(&state);
    let ordinals: Vec<u64> = graph.rows.iter().map(|row| row.ordinal).collect();
    assert!(ordinals.windows(2).all(|pair| pair[0] > pair[1]), "newest first: {ordinals:?}");
    let tip = |name: &str| graph.rows.iter().find(|row| row.branch_tips.iter().any(|t| t.name == name));
    assert_eq!(tip(&main).expect("main's head is drawn").lane, 0, "the serving branch owns lane 0");
    assert_eq!(tip("side").expect("side's head is drawn").lane, 1);
    let fork_child = graph.rows.iter().rev().find(|row| row.lane == 1).expect("side has its own commits");
    let base = fork_child.parents[0];
    let base_row = &graph.rows[graph.row_of(base).expect("the base is loaded")];
    assert!(base_row.is_fork_base && base_row.lane == 0, "side forks off main's commit #{base}");
    assert!(!graph.has_older, "a short history fits the first page");
}

#[test]
fn pinning_adds_a_lane_and_a_principal_switch_forgets_the_pin() {
    let board = Board::open("graph-pin");
    let mut state = DevToolsState::default();
    let main = diverged(&board, &mut state);
    state.toggle_pin("spare");
    state.refresh(&board.home, &board.owner());
    assert_eq!(lanes(&state), [main, "side".to_owned(), "spare".to_owned()]);
    let pinned = graph(&state);
    let spare = pinned.rows.iter().find(|row| row.branch_tips.iter().any(|t| t.name == "spare"));
    let spare = spare.expect("spare's head is drawn");
    assert_eq!(spare.lane, 2, "the pinned branch owns the next lane");
    let base = &pinned.rows[pinned.row_of(spare.parents[0]).expect("spare's base is loaded")];
    assert!(base.is_fork_base && base.lane == 0, "spare forks off the serving lane");

    state.refresh(&board.home, &board.contractor());
    state.refresh(&board.home, &board.owner());
    assert!(!lanes(&state).contains(&"spare".to_owned()), "the pin was the owner's pick");
}

#[test]
fn a_lane_past_its_loaded_window_dangles_until_older_commits_load() {
    let board = Board::open("graph-pages");
    let mut state = DevToolsState::default();
    let main = diverged(&board, &mut state);
    let owner = board.owner();
    let tips = || graph(&state).lanes.clone();
    let narrow = graph_of(&board.home, &owner, tips(), 1).expect("one commit per lane");
    let side = narrow.rows.iter().find(|row| row.lane == 1).expect("side's head is loaded");
    assert!(narrow.has_older, "side has older commits than one");
    assert!(side.parents.iter().all(|p| narrow.row_of(*p).is_none()), "side dangles: {side:?}");

    let wide = graph_of(&board.home, &owner, tips(), COMMIT_PAGE).expect("a page per lane");
    assert!(!wide.has_older && wide.rows.len() > narrow.rows.len());
    assert_eq!(graph(&state).rows.len(), wide.rows.len(), "the tab loads a page per lane");
    assert_eq!(lanes(&state)[0], main);
}

#[test]
fn merge_preview_groups_each_records_changes_and_conflicts_into_one_hunk_with_its_origin() {
    let board = Board::open("graph-preview");
    let mut state = DevToolsState::default();
    diverged(&board, &mut state);
    assert_eq!(detail(&state).mode, DiffMode::MergePreview);
    let ux = hunk(&state, "UX-1");
    assert_eq!(ux.conflicts(), 1, "the apart labels conflict inline: {ux:?}");
    let opened = hunk(&state, "UX-2");
    let from_side = opened.lines.iter().all(|line| match line {
        HunkLine::Field { origin, .. } | HunkLine::Edge { origin, .. } => *origin == ChangeOrigin::Source,
        _ => true,
    });
    assert!(from_side, "the task opened on side comes from side: {opened:?}");
    let ops = hunk(&state, "OPS-1");
    let sum = ops.lines.iter().find_map(|line| match line {
        HunkLine::Counter { sum, .. } => Some(sum),
        _ => None,
    });
    let sum = sum.expect("hours add up as a MonotonicCounter");
    assert_eq!((sum.base, sum.ours, sum.theirs, sum.merged), (3, 2, 5, 10));
    assert_eq!(ops.auto_merged(), 1);
}

#[test]
fn raw_diff_shows_the_net_changes_between_the_two_heads_and_which_side_holds_each() {
    let board = Board::open("graph-raw");
    let mut state = DevToolsState::default();
    let main = diverged(&board, &mut state);
    state.set_diff_mode(DiffMode::RawDiff);
    state.refresh(&board.home, &board.owner());
    let shown = detail(&state);
    assert_eq!(shown.mode, DiffMode::RawDiff);
    assert!(shown.preview.is_none(), "the merge preview is not computed in Raw Diff");
    let raw = shown.raw.as_ref().expect("the diff is read").as_ref().expect("the diff is shown");
    assert_eq!((raw.from.as_str(), raw.to.as_str()), (main.as_str(), "side"));
    let ux = hunk(&state, "UX-1");
    let signed = |want: LineSign| {
        ux.lines.iter().find_map(|line| match line {
            HunkLine::Field { sign, value, origin, .. } if *sign == want => Some((value.as_str(), *origin)),
            _ => None,
        })
    };
    let (removed, added) = (signed(LineSign::Removed), signed(LineSign::Added));
    assert_eq!(removed, Some(("main-label", ChangeOrigin::Target)), "only on main: {ux:?}");
    assert_eq!(added, Some(("side-label", ChangeOrigin::Source)), "only on side: {ux:?}");
    assert_eq!(ux.conflicts(), 0, "a raw diff has no conflicts");
}

#[test]
fn the_diff_filter_narrows_pages_and_resets_on_a_new_pair() {
    let board = Board::open("graph-filter");
    let mut state = DevToolsState::default();
    let main = diverged(&board, &mut state);
    let hunks = &detail(&state).hunks;
    let conflicts = filter_hunks(hunks, &DiffFilter { conflicts_only: true, ..DiffFilter::default() });
    assert!(conflicts.matched >= 1 && conflicts.page.iter().all(|hunk| hunk.conflicts() > 0));
    let by_key = filter_hunks(hunks, &DiffFilter { text: "ops-1".into(), ..DiffFilter::default() });
    let keys: Vec<&str> = by_key.page.iter().map(|hunk| hunk.key.as_str()).collect();
    assert_eq!(keys, ["OPS-1"]);
    assert_eq!(by_key.range_label(), "1\u{2013}1 of 1");

    state.set_diff_filter(DiffFilter { text: "ops".into(), page: 3, conflicts_only: true });
    state.select_branches(&main, "side");
    assert_eq!(state.diff_filter().text, "ops", "the same pair keeps its filter");
    state.select_branches(&main, "spare");
    assert_eq!(state.diff_filter(), &DiffFilter::default(), "a new pair starts afresh");
}

#[test]
fn entering_raw_diff_drops_conflicts_only_so_every_raw_hunk_stays_on_show() {
    let board = Board::open("graph-raw-scope");
    let mut state = DevToolsState::default();
    diverged(&board, &mut state);
    state.set_diff_filter(DiffFilter { conflicts_only: true, ..DiffFilter::default() });
    state.set_diff_mode(DiffMode::RawDiff);
    state.refresh(&board.home, &board.owner());
    let hunks = &detail(&state).hunks;
    assert!(!hunks.is_empty(), "the heads differ");
    assert!(!state.diff_filter().conflicts_only, "a raw diff has no conflicts to narrow to");
    let shown = filter_hunks(hunks, state.diff_filter());
    assert_eq!(shown.matched, hunks.len(), "no raw hunk is hidden: {hunks:?}");
}

#[test]
fn a_counter_moved_on_one_branch_is_attributed_to_that_branch_alone() {
    let board = Board::open("graph-one-sided-counter");
    let mut state = DevToolsState::default();
    let main = board.main();
    let side = board.cut(main, "side");
    board.relabel(main, "UX-1", "main-label");
    board.log_hours(side, "OPS-1", 5);
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    let main_name = serving(&state);
    state.select_branches(&main_name, "side");
    state.refresh(&board.home, &owner);
    let ops = hunk(&state, "OPS-1");
    let sum = ops.lines.iter().find_map(|line| match line {
        HunkLine::Counter { sum, .. } => Some(sum),
        _ => None,
    });
    let sum = sum.unwrap_or_else(|| panic!("hours add up as a MonotonicCounter: {ops:?}"));
    assert_eq!((sum.ours, sum.theirs), (0, 5), "only side logged hours");
    assert_eq!(sum.origin(), ChangeOrigin::Source, "not both branches: {sum:?}");
}
