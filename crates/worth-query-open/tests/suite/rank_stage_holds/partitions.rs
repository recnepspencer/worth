//! A row that left waits, unclaimed, only for a writer of its own pool: one
//! of the same output whose subject shares the row's disclosure owner. A
//! frame's raise still running never keeps another frame's departed peg
//! named, and a merge reviewed by someone denied a frame settles the
//! frames they see as if that frame had not changed.
use super::*;
use crate::suite::fixture::VIEWER;
use worth_query_decl::Rights;
use worth_query_host::{Acted, Grant, GrantTarget, Run, MAIN};

/// Frame 0 holds members 0 and 1, frame 1 members 2 to 4. Member 0 raises
/// peg `p`, whose name member 1's layout resolves.
fn frames() -> Rig {
    let rig = Rig::framed(&[0, 0, 1, 1, 1], &[""; 5], &["p:3=p0", "", "", "", ""], &[]);
    rig.shared.watch.lock().unwrap().layout = Some(rig.name_of(rig.peg("p")));
    rig
}

/// Member 0 drops its peg while member 1's layout, held behind member 0's
/// raise, lays a stud, and member 4, in frame 1, changes too if `other`.
fn drop_peg(other: bool) -> Vec<(usize, Edit<'static>)> {
    let mut edits = vec![(0, Edit::Pegs("")), (1, Edit::Plan("t:1=t0"))];
    edits.extend(other.then_some((4, Edit::Bias(1))));
    edits
}

/// What member 1's layout saw of the peg name, each run.
fn seen_by_layout(rig: &Rig) -> Vec<Option<bool>> {
    let seen = rig.shared.seen.lock().unwrap();
    let layout = seen.iter().filter(|s| (s.0, s.1) == ("layout", 1));
    layout.map(|s| s.2).collect()
}

#[test]
fn a_peg_that_left_retires_at_its_boundary_while_another_frames_raise_runs() {
    let rig = frames();
    rig.shared.seen.lock().unwrap().clear();
    rig.edit(&drop_peg(true)).unwrap();
    assert_eq!(seen_by_layout(&rig), [Some(true)]);
}

#[test]
fn a_deleted_later_members_peg_retires_before_the_next_layout_reads_it() {
    let rig = Rig::new(&[""; 3], &["", "", "p:3=p0"], &[]);
    rig.shared.watch.lock().unwrap().layout = Some(rig.name_of(rig.peg("p")));
    rig.shared.seen.lock().unwrap().clear();
    // The deleted raise would be held behind member 1's layout if its
    // stored rank alone made it a waiting writer.
    rig.edit(&[
        (0, Edit::Pegs("q:2=q0")),
        (1, Edit::Plan("t:1=t0")),
        (2, Edit::Delete),
    ])
    .unwrap();
    assert_eq!(seen_by_layout(&rig), [Some(true)]);
}

/// What the owner, denied frame 1, sees of a merge that drops member 0's
/// peg, and of member 1's layout settling it; the merge also changes
/// member 4 if `hidden_edit`.
fn previewed(hidden_edit: bool) -> String {
    let rig = frames();
    let who = rig.s.principal();
    let branches = rig.s.branches();
    let source = branches.create("proposals").unwrap();
    branches.switch(source).unwrap();
    rig.edit(&drop_peg(hidden_edit)).unwrap();
    branches.switch(MAIN).unwrap();
    // Main moves on too, so the merge settles what it lands.
    rig.s
        .act(Run::fresh(SeedRig {
            frame_count: 1,
            specs: worth_query_decl::BoundedVec::new(Vec::new()).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let deny = Grant::deny(
        worth_query_host::grant_named(b"other frame"),
        who,
        Rights::of(VIEWER),
        GrantTarget::Entity(rig.frames[1].id()),
    );
    rig.home.govern(|tx| tx.grant(&deny)).unwrap();
    rig.shared.seen.lock().unwrap().clear();
    use worth_query_ops::OpsReadExt;
    let before = rig.s.pin().unwrap();
    let shown = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let diff = shown.with_candidate(|p| p.diff_from(&before)).unwrap();
    let seen = seen_by_layout(&rig);
    format!("{:?} {diff:?} {seen:?}", shown.conflicts())
}

#[test]
fn a_reviewer_denied_a_frame_sees_the_same_peg_settle_whether_that_frame_changed() {
    let shown = previewed(false);
    assert!(shown.ends_with("[Some(true)]"), "{shown}");
    assert_eq!(previewed(true), shown);
}
