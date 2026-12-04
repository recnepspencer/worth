//! What a session's reading promises: two phases, and answers kept exactly as
//! long as nothing they observed moved.
use std::sync::mpsc;

use worth_query_execution::facade::primary_graph::{
    WorthQueryInvariantProjectionTraversalDenialKind, WorthQueryReadingDenial,
    WorthQuerySessionReadingDenial,
};
use worth_query_host::facade::{WorthQueryOwnedSessionDenial, WorthQueryReadDenial};

use super::program::{AREA, BODY_IDS, BODY_WITHOUT_FACES};
use super::readings::{
    Display, FaceArea, GroupReadStop, ReachableFaceGroups, Surroundings, REFUSED_SIZE,
};
use super::schema::{Edit, Verb};
use super::{Studio, PROMPTLY};

const FIRST: u64 = BODY_IDS[0];
const SECOND: u64 = BODY_IDS[1];
const THIRD: u64 = BODY_IDS[2];
const TOLERANCE: u64 = 1;

impl Studio {
    /// A body's display and how many computations answering it took.
    fn display(&self, body: u64, tolerance: u64) -> (u64, usize) {
        let before = self.probe.computes();
        let value = self
            .session()
            .read::<Display>(&body, &tolerance)
            .expect("the owner reads a body's display");
        (*value, self.probe.computes() - before)
    }

    fn face_area(&self, code: u64) -> (Option<u64>, usize) {
        let before = self.probe.computes();
        let value = self
            .session()
            .read::<FaceArea>(&FIRST, &code)
            .expect("the owner looks a face up");
        (*value, self.probe.computes() - before)
    }

    fn surroundings(&self, body: u64) -> ((usize, usize), usize) {
        let before = self.probe.computes();
        let value = self
            .session()
            .read::<Surroundings>(&body, &())
            .expect("the owner reads a body's surroundings");
        (*value, self.probe.computes() - before)
    }
}

#[test]
fn a_commit_during_compute_is_admitted_and_the_answer_stays_the_observed_one() {
    let studio = Studio::open();
    let editor = studio.owned();
    let (committed, commit) = mpsc::channel();
    studio.probe.during_next_compute(move || {
        std::thread::spawn(move || {
            let edit = Edit {
                body: FIRST,
                verb: Verb::Resize(70),
            };
            let _ = committed.send(editor.try_with_session(|session| session.run(edit)).is_ok());
        });
        // Bounded: a reading that held its loan here would fail by name.
        let admitted = commit.recv_timeout(PROMPTLY);
        assert_eq!(admitted, Ok(true), "the commit waited for the computation");
    });

    assert_eq!(studio.display(FIRST, TOLERANCE), (AREA + AREA, 1));
    // The commit moved what that answer observed, so it is never returned again.
    assert_eq!(studio.display(FIRST, TOLERANCE), (70 + AREA, 1));
}

#[test]
fn an_edit_invalidates_the_body_it_touched_and_no_other() {
    let studio = Studio::open();
    assert_eq!(studio.display(FIRST, TOLERANCE), (20, 1));
    assert_eq!(studio.display(SECOND, TOLERANCE), (20, 1));
    assert_eq!(studio.display(FIRST, TOLERANCE), (20, 0));

    studio.edit(FIRST, Verb::Resize(30));
    assert_eq!(studio.display(SECOND, TOLERANCE), (20, 0));
    assert_eq!(studio.display(FIRST, TOLERANCE), (40, 1));
    assert_eq!(studio.display(FIRST, TOLERANCE), (40, 0));
}

#[test]
fn a_kept_answer_is_shared_by_owned_and_borrowed_sessions() {
    let studio = Studio::open();
    let owned = studio.owned();
    let first = owned.read::<Display>(&FIRST, &TOLERANCE).unwrap();
    let again = studio
        .session()
        .read::<Display>(&FIRST, &TOLERANCE)
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &again));
    assert_eq!(studio.probe.computes(), 1);
}

#[test]
fn a_matching_insert_invalidates_an_absent_lookup_and_a_relation_range() {
    let studio = Studio::open();
    let code = 90;
    assert_eq!(studio.face_area(code), (None, 1));
    assert_eq!(studio.face_area(code), (None, 0));
    assert_eq!(studio.display(FIRST, TOLERANCE), (20, 1));
    assert_eq!(studio.display(SECOND, TOLERANCE), (20, 1));

    // Another face is inserted, but not the absent one.
    studio.edit(THIRD, Verb::AddFace { code: 80, area: 1 });
    assert_eq!(studio.face_area(code), (None, 0));

    studio.edit(FIRST, Verb::AddFace { code, area: 5 });
    assert_eq!(studio.face_area(code), (Some(5), 1));
    assert_eq!(studio.display(FIRST, TOLERANCE), (25, 1));
    assert_eq!(studio.display(SECOND, TOLERANCE), (20, 0));
}

#[test]
fn derived_relations_and_component_sets_are_part_of_what_an_answer_depends_on() {
    let studio = Studio::open();
    assert_eq!(studio.surroundings(FIRST), ((0, 1), 1));
    studio.edit(FIRST, Verb::Resize(50));
    assert_eq!(studio.surroundings(FIRST), ((0, 1), 0));

    studio.edit(FIRST, Verb::Touch(SECOND));
    assert_eq!(studio.surroundings(FIRST), ((1, 2), 1));
    // One link further out: the neighbours stand, the cluster grew.
    studio.edit(SECOND, Verb::Touch(THIRD));
    assert_eq!(studio.surroundings(FIRST), ((1, 3), 1));
    assert_eq!(studio.surroundings(FIRST), ((1, 3), 0));
}

#[test]
fn changing_a_root_path_closure_invalidates_an_empty_census_and_a_scoped_group() {
    let studio = Studio::open();
    let session = studio.session();
    let root = BODY_WITHOUT_FACES;
    let census = || *session.read::<ReachableFaceGroups>(&root, &None).unwrap();
    let member = || session.read::<ReachableFaceGroups>(&root, &Some(SECOND));

    assert_eq!((census(), census(), studio.probe.computes()), (0, 0, 1));
    studio.edit(root, Verb::Touch(SECOND));
    assert_eq!((census(), studio.probe.computes()), (1, 2));
    let group = member().expect("the reachable face is in scope");
    assert_eq!(*group, 1);
    assert!(std::sync::Arc::ptr_eq(&group, &member().unwrap()));
    assert_eq!(studio.probe.computes(), 3);

    studio.edit(root, Verb::StopTouching(SECOND));
    assert!(matches!(
        member(),
        Err(WorthQueryReadDenial::Reading(
            WorthQuerySessionReadingDenial::Reading(WorthQueryReadingDenial::Observation(
                GroupReadStop::Component(
                    WorthQueryInvariantProjectionTraversalDenialKind::ComponentOutsideScope,
                )
            ),)
        ))
    ));
    assert_eq!((census(), studio.probe.computes()), (0, 4));
}

#[test]
fn deleting_an_observed_relation_invalidates_the_answer() {
    let studio = Studio::open();
    studio.edit(FIRST, Verb::Touch(SECOND));
    assert_eq!(studio.surroundings(FIRST), ((1, 2), 1));
    assert_eq!(studio.surroundings(FIRST), ((1, 2), 0));

    studio.edit(FIRST, Verb::StopTouching(SECOND));
    assert_eq!(studio.surroundings(FIRST), ((0, 1), 1));
    assert_eq!(studio.surroundings(FIRST), ((0, 1), 0));
}

#[test]
fn parameters_and_roots_never_share_an_answer_and_the_least_recent_leaves_first() {
    let studio = Studio::open();
    assert_eq!(studio.display(FIRST, 1), (20, 1));
    assert_eq!(studio.display(FIRST, 2), (20, 1));
    assert_eq!(studio.display(FIRST, 1), (20, 0));
    // The memo keeps two answers: a third displaces the least recently used.
    assert_eq!(studio.display(SECOND, 1), (20, 1));
    assert_eq!(studio.display(FIRST, 1), (20, 0));
    assert_eq!(studio.display(FIRST, 2), (20, 1));
}

#[test]
fn a_refused_computation_keeps_nothing() {
    let studio = Studio::open();
    studio.edit(FIRST, Verb::Resize(REFUSED_SIZE));
    let session = studio.session();
    for attempt in 1..=2 {
        let denial = session.read::<Display>(&FIRST, &TOLERANCE).unwrap_err();
        assert!(matches!(denial, WorthQueryReadDenial::Reading(_)));
        assert_eq!(studio.probe.computes(), attempt);
    }
}

#[test]
fn an_unknown_root_is_refused_before_anything_is_computed() {
    let studio = Studio::open();
    let owned = studio.owned();
    let denial = owned.read::<Display>(&404, &TOLERANCE).unwrap_err();
    assert!(matches!(
        denial,
        WorthQueryOwnedSessionDenial::Denied(WorthQueryReadDenial::Reading(_))
    ));
    assert_eq!(studio.probe.computes(), 0);
}

#[test]
fn memo_validation_work_is_independent_of_unrelated_commit_count() {
    fn validation_after(commits: u64) -> (usize, usize) {
        let studio = Studio::open();
        let session = studio.session();
        let before = session.read::<Display>(&FIRST, &TOLERANCE).unwrap();
        for offset in 0..commits {
            studio.edit(SECOND, Verb::Resize(11 + offset));
        }

        let validation = crate::cost::measure(|| {
            let after = session.read::<Display>(&FIRST, &TOLERANCE).unwrap();
            assert!(std::sync::Arc::ptr_eq(&before, &after));
        });

        studio.edit(FIRST, Verb::Resize(11));
        let changed = session.read::<Display>(&FIRST, &TOLERANCE).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&before, &changed));
        assert_eq!(studio.probe.computes(), 2);
        validation
    }

    let (short_calls, short_bytes) = validation_after(10);
    let (long_calls, long_bytes) = validation_after(500);
    assert!(
        long_calls * 10 <= short_calls * 11 && long_bytes * 10 <= short_bytes * 11,
        "10 commits allocated ({short_calls}, {short_bytes}) and 500 allocated ({long_calls}, {long_bytes})",
    );
}
