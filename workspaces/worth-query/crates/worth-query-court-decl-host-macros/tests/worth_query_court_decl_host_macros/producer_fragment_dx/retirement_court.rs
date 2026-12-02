//! Authored retirement is exercised through Host on both media and after a crash.
use std::{cell::Cell, path::PathBuf, process::Command};
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    primary_graph::{WorthQueryKeyedEntityRefusal, WorthQueryProductPreparationStage},
    WorthQuerySessionRunDenial, DEFAULT_HOST_EXECUTION_POLICY,
};
use worth_relational::facade::{
    mvcc::TransactionCommitError, publication::AuthoredRetirementRefusal,
};

use super::{
    program,
    retirement::{Discard, ReadOutlineByKey},
    schema::{ReadSketch, SketchView},
    Sketches, Solved, Store, WorthQueryApplicationUncommitted, SKETCH,
};

fn retire(mut sketches: Sketches) {
    sketches.draw(&["free", "fixed"]);
    sketches.solve("fixed", Solved::Approximate(7));
    let before = sketches
        .session()
        .query(ReadOutlineByKey { sketch: SKETCH })
        .unwrap();
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch { sketch: SKETCH })
            .unwrap(),
        [SketchView { id: SKETCH }]
    );
    assert_eq!(
        before[0].captured,
        "1/fixed#2=approximate 7, 1/free#1=unsolved"
    );

    let refusal = sketches
        .session()
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: false,
            unrelated_sketch: None,
        })
        .unwrap_err();
    let WorthQuerySessionRunDenial::Uncommitted(WorthQueryApplicationUncommitted::Denied(denial)) =
        refusal
    else {
        panic!("direct output deletion must refuse: {refusal:?}");
    };
    let error = denial
        .authored_retirement_error()
        .unwrap_or_else(|| panic!("expected Native ownership refusal: {denial:?}"));
    assert!(
        matches!(
            error.authored_retirement_refusal(),
            Some(AuthoredRetirementRefusal::OwnedPublicationRequiresCascade { .. })
        ),
        "{error:?}"
    );
    assert_eq!(
        sketches
            .session()
            .query(ReadOutlineByKey { sketch: SKETCH })
            .unwrap(),
        before
    );
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch { sketch: SKETCH })
            .unwrap(),
        [SketchView { id: SKETCH }]
    );

    let unrelated = 2;
    let refusal = sketches
        .session()
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: true,
            unrelated_sketch: Some(unrelated),
        })
        .unwrap_err();
    if let Some(path) = sketches.path.clone() {
        let WorthQuerySessionRunDenial::Uncommitted(
            WorthQueryApplicationUncommitted::ProductPreparationPending(pending),
        ) = refusal
        else {
            panic!(
                "Directory Home must refuse an unrelated sketch at PreparingNative: {refusal:?}"
            );
        };
        assert_eq!(
            pending.stage(),
            WorthQueryProductPreparationStage::PreparingNative
        );
        let Some(TransactionCommitError::Publication { error, .. }) =
            pending.native_preparation_error()
        else {
            panic!(
                "expected Native publication refusal on PreparingNative pending custody, got {:?}",
                pending.native_preparation_error()
            );
        };
        assert_eq!(
            error.authored_retirement_refusal(),
            Some(AuthoredRetirementRefusal::ExtraEntity),
            "{error:?}"
        );
        let _recovery = pending
            .try_into_recovery()
            .expect("PreparingNative open hands off cleanly for reopen release");
        assert_eq!(
            sketches
                .session()
                .query(ReadOutlineByKey { sketch: SKETCH })
                .unwrap(),
            before
        );
        assert_eq!(
            sketches
                .session()
                .query(ReadSketch { sketch: SKETCH })
                .unwrap(),
            [SketchView { id: SKETCH }]
        );
        assert_eq!(
            sketches
                .session()
                .query(ReadSketch { sketch: unrelated })
                .unwrap(),
            [SketchView { id: unrelated }]
        );
        drop(_recovery);
        drop(sketches);
        sketches = open_directory(path);
    } else {
        let WorthQuerySessionRunDenial::Uncommitted(WorthQueryApplicationUncommitted::Denied(
            denial,
        )) = refusal
        else {
            panic!("the cascade cannot retire an unrelated sketch: {refusal:?}");
        };
        assert_eq!(
            denial
                .authored_retirement_error()
                .and_then(|error| error.authored_retirement_refusal()),
            Some(AuthoredRetirementRefusal::ExtraEntity),
            "{denial:?}"
        );
    }
    assert_eq!(
        sketches
            .session()
            .query(ReadOutlineByKey { sketch: SKETCH })
            .unwrap(),
        before
    );
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch { sketch: SKETCH })
            .unwrap(),
        [SketchView { id: SKETCH }]
    );
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch { sketch: unrelated })
            .unwrap(),
        [SketchView { id: unrelated }]
    );

    sketches
        .session()
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: true,
            unrelated_sketch: None,
        })
        .expect("the authored source and its publication retire together");
    assert_retired(&sketches);
}

fn assert_retired(sketches: &Sketches) {
    let session = sketches.session();
    let source = session
        .query(ReadSketch { sketch: SKETCH })
        .expect_err("the source key is gone");
    // This lookup starts at the outline's own index. An unlinked but live
    // producer output would still be found.
    let output = session
        .query(ReadOutlineByKey { sketch: SKETCH })
        .expect_err("the output key is gone");
    for (denial, entity, field) in [(source, "Sketch", "Id"), (output, "Outline", "Sketch")] {
        let WorthQueryApplicationRequestQueryDenial::ScopeResolution(denial) = denial else {
            panic!("expected the retired {entity} key to stop resolving: {denial:?}");
        };
        assert_eq!(
            denial.keyed_entity(),
            Some(&WorthQueryKeyedEntityRefusal::not_found(
                entity,
                field,
                Some(AspectValue::UInt64(SKETCH)),
            ))
        );
    }
}

#[test]
fn authored_retirement_without_correction_retires_the_source_and_owned_publication() {
    retire(Sketches::open(Store::Memory, "authored-retirement"));
}

const CHILD_HOME: &str = "WORTH_COURT_AUTHORED_RETIREMENT_HOME";
const COMMITTED_EXIT: i32 = 47;

fn open_directory(path: PathBuf) -> Sketches {
    let clock = worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system();
    let home = program::open(&clock, Some(&path));
    Sketches {
        home,
        clock,
        path: Some(path),
        edits: Cell::new(0),
    }
}

#[test]
fn authored_retirement_replays_after_exit_and_survives_checkpoint_reopen() {
    if let Some(path) = std::env::var_os(CHILD_HOME) {
        let sketches = open_directory(path.into());
        retire(sketches);
        // Exit without closing the Home or checkpointing the retirement.
        std::process::exit(COMMITTED_EXIT);
    }

    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "producer-fragment-retirement-wal-{}",
        std::process::id()
    ));
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "producer_fragment_dx::retirement_court::authored_retirement_replays_after_exit_and_survives_checkpoint_reopen",
            "--nocapture",
        ])
        .env(CHILD_HOME, &path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(COMMITTED_EXIT),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let recovered = open_directory(path);
    assert_retired(&recovered);
    recovered
        .home
        .checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap();
    assert_retired(&recovered.reopen());
}
