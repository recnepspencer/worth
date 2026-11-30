//! A Session, a decision and a commit invariant fold one index to one answer.
use super::survey::{fold_range_at_commit, race_next_survey, take_commit, take_decision};
use super::*;
use worth_query_host::facade::{
    ordered_index::WorthQuerySpatialBox3D,
    primary_graph::WorthQueryApplicationUncommitted as Uncommitted,
    WorthQuerySessionRunDenial as Run,
};

fn row(id: u64) -> (u64, [f64; 3], [f64; 3]) {
    let at = id as f64;
    (id, [at, -at, 0.0], [at + 1.0, 0.0, 2.0])
}

/// The expected fold, built from the seeded corners and the curved ids alone.
fn expected(
    rows: impl IntoIterator<Item = (u64, [f64; 3], [f64; 3])>,
    curved: &[u64],
) -> WorthQuerySpatialBox3D {
    let mut hull: Option<([f64; 3], [f64; 3])> = None;
    let mut universal_count = 0;
    for (id, min, max) in rows {
        if curved.contains(&id) {
            universal_count += 1;
            continue;
        }
        hull = Some(match hull {
            None => (min, max),
            Some((low, high)) => (
                std::array::from_fn(|axis| low[axis].min(min[axis])),
                std::array::from_fn(|axis| high[axis].max(max[axis])),
            ),
        });
    }
    WorthQuerySpatialBox3D {
        universal_count,
        ..hull.map_or(WorthQuerySpatialBox3D::empty(), |(min, max)| {
            WorthQuerySpatialBox3D::enclosing((
                min.map(CanonicalF64::from_f64),
                max.map(CanonicalF64::from_f64),
            ))
        })
    }
}

fn survey(first: u64, last: u64) -> SurveyModel {
    SurveyModel {
        model: MODEL.to_owned(),
        first,
        last,
    }
}

#[test]
fn session_decision_and_invariant_return_the_same_root_and_range_folds() {
    let studio = Studio3D::new((1..=40).map(row).collect());
    let session = studio.session();
    session
        .run(CurveEdge {
            id: 7,
            radius: Some(CanonicalF64::from_f64(3.0)),
        })
        .unwrap();
    let curved = [7];
    for (first, last) in [(5, 9), (1, 40), (33, 90), (12, 12), (50, 60), (9, 5)] {
        let folds = (
            expected((1..=40).map(row), &curved),
            expected((first..=last).filter(|id| *id <= 40).map(row), &curved),
        );
        let index = session.index::<EdgeBoxes>();
        assert_eq!(
            (
                index
                    .root_summary(survey::everywhere())
                    .unwrap()
                    .into_summary(),
                index
                    .range_summary(survey::everywhere(), first..=last)
                    .unwrap()
                    .into_summary(),
            ),
            folds,
            "session {first}..={last}"
        );
        let _range = fold_range_at_commit(first, last);
        session.run(survey(first, last)).unwrap();
        assert_eq!(take_decision(), Some(folds), "decision {first}..={last}");
        // The survey edits no edge: both sides of its commit are this Source.
        assert_eq!(
            take_commit(),
            Some((folds, folds)),
            "invariant {first}..={last}"
        );
    }
}

#[test]
fn half_open_and_unbounded_ranges_fold_the_rows_their_keys_name() {
    let studio = Studio3D::new((1..=40).map(row).collect());
    let session = studio.session();
    let index = session.index::<EdgeBoxes>();
    let fold = |range: (std::ops::Bound<u64>, std::ops::Bound<u64>)| {
        index
            .range_summary(survey::everywhere(), range)
            .unwrap()
            .into_summary()
    };
    use std::ops::Bound::*;
    for (range, ids) in [
        ((Included(4), Excluded(9)), 4..=8),
        ((Excluded(4), Included(9)), 5..=9),
        ((Unbounded, Excluded(3)), 1..=2),
        ((Excluded(38), Unbounded), 39..=40),
        ((Unbounded, Unbounded), 1..=40),
    ] {
        assert_eq!(fold(range), expected(ids.map(row), &[]), "{range:?}");
    }
}

#[test]
fn a_fold_of_a_scope_that_does_not_exist_is_refused() {
    let studio = Studio3D::new((1..=4).map(row).collect());
    let nowhere = FindEdges {
        model: "elsewhere".to_owned(),
        ..survey::everywhere()
    };
    assert!(studio
        .session()
        .index::<EdgeBoxes>()
        .root_summary(nowhere)
        .is_err());
}

#[test]
fn an_invariant_folds_the_candidate_beside_the_committed_tree() {
    let studio = Studio3D::new((1..=40).map(row).collect());
    let session = studio.session();
    let _range = fold_range_at_commit(5, 9);
    session
        .run(CurveEdge {
            id: 8,
            radius: Some(CanonicalF64::from_f64(3.0)),
        })
        .unwrap();
    let folds = |curved: &[u64]| {
        (
            expected((1..=40).map(row), curved),
            expected((5..=9).map(row), curved),
        )
    };
    assert_eq!(take_commit(), Some((folds(&[]), folds(&[8]))));
}

#[test]
fn a_decision_that_folded_goes_stale_when_any_edge_of_the_model_changes() {
    let studio = Arc::new(Studio3D::new((1..=12).map(row).collect()));
    let race = |edit: AddEdge| {
        let rival = Arc::clone(&studio);
        race_next_survey(move || {
            std::thread::scope(|threads| {
                threads
                    .spawn(|| rival.session().run(edit).map(drop))
                    .join()
                    .expect("the rival runs")
                    .expect("the rival commits");
            });
        });
        studio.session().run_with_key(survey(1, 3), &1).map(drop)
    };
    // The new edge lies outside the folded range, yet the root fold read it.
    let ended = race(add(30, [0.0; 3], [1.0; 3], None));
    assert!(
        matches!(&ended, Err(Run::Uncommitted(Uncommitted::Stale(_)))),
        "{ended:?}"
    );
    studio
        .session()
        .run_with_key(survey(1, 3), &2)
        .expect("an unraced survey commits");
}
