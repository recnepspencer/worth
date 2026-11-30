//! Warm edits keep the cold tree, and a one-row candidate costs its depth.
use super::*;
use std::num::NonZeroUsize;
use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

const SIZES: [u64; 3] = [100, 400, 1600];

fn row(id: u64) -> (u64, [f64; 3], [f64; 3]) {
    let at = id as f64;
    (id, [at, 0.0, 0.0], [at + 0.5, 1.0, 0.0])
}

#[test]
fn warm_curved_and_straight_edits_keep_the_subtree_summaries_of_a_cold_rebuild() {
    let studio = Studio3D::new((1..=24).map(row).collect());
    let session = studio.session();
    for (id, radius) in [(3, Some(1.0)), (17, Some(2.0)), (8, Some(0.5)), (3, None)] {
        let radius = radius.map(CanonicalF64::from_f64);
        session.run(CurveEdge { id, radius }).unwrap();
    }
    session
        .run(add(40, [0.5, 0.0, 0.0], [0.75, 1.0, 1.0], None))
        .unwrap();
    session
        .run(add(41, [9.0, 0.0, 0.0], [9.0, 0.0, 0.0], Some(4.0)))
        .unwrap();

    // Every subtree meets this probe, so each visit records one subtree hull
    // and its curve count.
    let observe = || {
        studio.state.take_regions();
        assert_eq!(session.query(survey::everywhere()).unwrap().len(), 26);
        studio.state.take_regions()
    };
    let warm = observe();
    assert_eq!(warm.len(), 26);
    let index = session.ensure_index_ready(survey::everywhere()).unwrap();
    let scope = session.fresh_scope();
    let request = session.request(&scope);
    request
        .query(survey::everywhere())
        .evict_index(&index)
        .unwrap();
    request
        .query(survey::everywhere())
        .rebuild_index(&index)
        .unwrap();
    assert_eq!(observe(), warm);
}

fn curve(id: u64, radius: f64) -> CurveEdge {
    CurveEdge {
        id,
        radius: Some(CanonicalF64::from_f64(radius)),
    }
}

/// A row's treap depth varies, so one edit measures chance. These are spread
/// over the key order, and their mean follows the tree.
fn sampled(size: u64) -> [CurveEdge; 8] {
    std::array::from_fn(|step| curve((step as u64 + 1) * size / 9, 0.25))
}

fn mean(work: impl ExactSizeIterator<Item = u64>) -> u64 {
    let count = work.len() as u64;
    work.sum::<u64>() / count
}

/// Comparisons, row summaries and merges that prepare one candidate.
fn maintained(studio: &Studio3D, edit: &CurveEdge) -> u64 {
    studio.state.take_maintained();
    let session = studio.session();
    session.compute().dry_run(edit.clone()).unwrap();
    studio.state.take_maintained()
}

/// Row summaries and merges that fold the middle half of the keys.
fn folded(studio: &Studio3D, size: u64) -> u64 {
    studio.state.take_maintained();
    studio
        .session()
        .index::<EdgeBoxes>()
        .range_summary(survey::everywhere(), size / 4..=size / 4 * 3)
        .unwrap();
    studio.state.take_maintained()
}

/// Comparisons, row summaries and merges that rebuild the whole tree.
fn rebuilt(studio: &Studio3D) -> u64 {
    let session = studio.session();
    let index = session.ensure_index_ready(survey::everywhere()).unwrap();
    let scope = session.fresh_scope();
    let request = session.request(&scope);
    request
        .query(survey::everywhere())
        .evict_index(&index)
        .unwrap();
    studio.state.take_maintained();
    request
        .query(survey::everywhere())
        .rebuild_index(&index)
        .unwrap();
    studio.state.take_maintained()
}

/// The least work ceiling that admits the whole edit. A dry run publishes
/// nothing, so every probe prepares the same candidate.
fn admitted(studio: &Studio3D, edit: &CurveEdge) -> u64 {
    let admits = |ceiling| {
        let policy = ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, None, Some(ceiling)),
        );
        studio
            .session()
            .with_policy(policy)
            .compute()
            .dry_run(edit.clone())
            .is_ok()
    };
    let (mut refused, mut admitted) = (0, 8_000_000);
    assert!(admits(admitted));
    while admitted - refused > 1 {
        let ceiling = refused + (admitted - refused) / 2;
        if admits(ceiling) {
            admitted = ceiling;
        } else {
            refused = ceiling;
        }
    }
    admitted
}

#[test]
fn a_one_row_candidate_edit_grows_with_the_tree_depth() {
    let (mut provider, mut request) = (Vec::new(), Vec::new());
    let (mut range, mut cold) = (Vec::new(), Vec::new());
    for size in SIZES {
        let studio = Studio3D::new((0..=size).map(row).collect());
        let edits = sampled(size);
        provider.push(mean(edits.iter().map(|edit| maintained(&studio, edit))));
        // Edge 0 is in no model: the same edit without either index's part.
        let outside = admitted(&studio, &curve(0, 0.25));
        request.push(mean(edits.iter().map(|edit| admitted(&studio, edit))) - outside);
        range.push(folded(&studio, size));
        cold.push(rebuilt(&studio));
    }
    // Sixteen times the edges is four more doublings of depth. A candidate
    // rebuilt from its rows, as the cold build is, would cost sixteen times more.
    let grew = |work: &[u64]| work[SIZES.len() - 1] as f64 / work[0] as f64;
    assert!(
        grew(&provider) < 3.0 && grew(&request) < 3.0 && range[2] < 200,
        "provider {provider:?}, request {request:?}, range {range:?} across {SIZES:?}"
    );
    assert!(grew(&cold) > 12.0, "cold {cold:?} across {SIZES:?}");
    assert!(
        provider[2] * 20 < cold[2],
        "warm {provider:?}, cold {cold:?}"
    );
}
