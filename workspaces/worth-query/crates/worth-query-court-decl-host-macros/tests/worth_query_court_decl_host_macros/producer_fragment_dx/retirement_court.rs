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
    assert_committed,
    create_sketch::CreateSketch,
    element::Draw,
    program::{self, OutlineTree},
    retirement::{Discard, ExtraRetirement, ReadOutlineByKey},
    schema::{ReadSketch, SketchView},
    Sketches, Solved, Store, WorthQueryApplicationUncommitted, SKETCH,
};

const SIBLING: u64 = 2;
const LATER_SKETCH: u64 = 4;

fn retire(mut sketches: Sketches) -> Sketches {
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
            extra: None,
        })
        .unwrap_err();
    let WorthQuerySessionRunDenial::Uncommitted(uncommitted) = refusal else {
        panic!("direct output deletion must refuse: {refusal:?}");
    };
    let WorthQueryApplicationUncommitted::Denied(denial) = *uncommitted else {
        panic!("direct output deletion must refuse: {uncommitted:?}");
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

    let foreign = program::SEEDED;
    assert_committed(sketches.edit(|edit| {
        edit.push_stage::<OutlineTree, _>(Draw {
            sketch: foreign,
            keys: vec![],
        });
    }));
    let foreign_before = sketches
        .session()
        .query(ReadOutlineByKey { sketch: foreign })
        .unwrap();
    for (extra, expected) in [
        (
            ExtraRetirement::UndeclaredSketch(SIBLING),
            AuthoredRetirementRefusal::ExtraEntity,
        ),
        (
            ExtraRetirement::ForeignOutline(foreign),
            AuthoredRetirementRefusal::DifferentSourcePublication,
        ),
    ] {
        sketches = refuse_extra(sketches, extra, expected);
    }
    assert_eq!(
        sketches
            .session()
            .query(ReadOutlineByKey { sketch: foreign })
            .unwrap(),
        foreign_before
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
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch { sketch: SIBLING })
            .unwrap(),
        [SketchView { id: SIBLING }]
    );

    retire_with(&sketches, SIBLING);
    sketches
}

fn retire_later_sketch(sketches: &Sketches) {
    sketches
        .session()
        .run(CreateSketch {
            source: SKETCH,
            new_sketch: LATER_SKETCH,
        })
        .expect("create a co-anchor after the source's birth");
    assert_eq!(
        sketches
            .session()
            .query(ReadSketch {
                sketch: LATER_SKETCH
            })
            .unwrap(),
        [SketchView { id: LATER_SKETCH }]
    );
    sketches.draw(&[]);
    retire_with(sketches, LATER_SKETCH);
}

fn retire_with(sketches: &Sketches, sibling: u64) {
    sketches
        .session()
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: true,
            extra: Some(ExtraRetirement::AuthoredSketch(sibling)),
        })
        .expect("the source, its publication, and the declared authored sibling retire together");
    assert_retired(sketches, sibling);
}

fn refuse_extra(
    sketches: Sketches,
    extra: ExtraRetirement,
    expected: AuthoredRetirementRefusal,
) -> Sketches {
    let refusal = sketches
        .session()
        .run(Discard {
            sketch: SKETCH,
            entire_sketch: true,
            extra: Some(extra),
        })
        .unwrap_err();
    let WorthQuerySessionRunDenial::Uncommitted(uncommitted) = refusal else {
        panic!("expected Native authored retirement refusal: {refusal:?}");
    };
    match *uncommitted {
        WorthQueryApplicationUncommitted::ProductPreparationPending(pending)
            if sketches.path.is_some() =>
        {
            assert_eq!(
                pending.stage(),
                WorthQueryProductPreparationStage::PreparingNative
            );
            let Some(TransactionCommitError::Publication { error, .. }) =
                pending.native_preparation_error()
            else {
                panic!(
                    "expected Native publication refusal, got {:?}",
                    pending.native_preparation_error()
                );
            };
            assert_eq!(
                error.authored_retirement_refusal(),
                Some(expected),
                "{error:?}"
            );
            let recovery = pending
                .try_into_recovery()
                .expect("release pending preparation");
            let path = sketches.path.clone().unwrap();
            drop(recovery);
            drop(sketches);
            open_directory(path)
        }
        WorthQueryApplicationUncommitted::Denied(denial)
            if sketches.path.is_none()
                || expected == AuthoredRetirementRefusal::DifferentSourcePublication =>
        {
            assert_eq!(
                denial
                    .authored_retirement_error()
                    .and_then(|error| error.authored_retirement_refusal()),
                Some(expected),
                "{denial:?}"
            );
            sketches
        }
        other => panic!("expected Native authored retirement refusal: {other:?}"),
    }
}

fn assert_retired(sketches: &Sketches, sibling_key: u64) {
    let session = sketches.session();
    let source = session
        .query(ReadSketch { sketch: SKETCH })
        .expect_err("the source key is gone");
    // This lookup starts at the outline's own index. An unlinked but live
    // producer output would still be found.
    let output = session
        .query(ReadOutlineByKey { sketch: SKETCH })
        .expect_err("the output key is gone");
    let sibling = session
        .query(ReadSketch {
            sketch: sibling_key,
        })
        .expect_err("the authored sibling key is gone");
    for (denial, entity, field, key) in [
        (source, "Sketch", "Id", SKETCH),
        (sibling, "Sketch", "Id", sibling_key),
        (output, "Outline", "Sketch", SKETCH),
    ] {
        let WorthQueryApplicationRequestQueryDenial::ScopeResolution(denial) = denial else {
            panic!("expected the retired {entity} key to stop resolving: {denial:?}");
        };
        assert_eq!(
            denial.keyed_entity(),
            Some(&WorthQueryKeyedEntityRefusal::not_found(
                entity,
                field,
                Some(AspectValue::UInt64(key)),
            ))
        );
    }
}

#[test]
fn authored_retirement_without_correction_retires_the_source_and_owned_publication() {
    retire(Sketches::open(Store::Memory, "authored-retirement"));
    retire_later_sketch(&Sketches::open(Store::Memory, "later-authored-retirement"));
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
        let path = PathBuf::from(path);
        let _co_born = retire(open_directory(path.join("co-born")));
        let later = open_directory(path.join("later"));
        retire_later_sketch(&later);
        // Exit without closing the Homes or checkpointing the retirements.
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

    for (name, sibling) in [("co-born", SIBLING), ("later", LATER_SKETCH)] {
        let recovered = open_directory(path.join(name));
        assert_retired(&recovered, sibling);
        recovered
            .home
            .checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
            .unwrap();
        assert_retired(&recovered.reopen(), sibling);
    }
}
