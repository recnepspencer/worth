//! C5, rewind retention of an elevation's audit: once a break-glass
//! elevation lands its non-rewindable audit on main, no undo or revert
//! passes that commit, however many ordinary commits follow it (those
//! still undo); returning to a bookmark taken before it continues on a new
//! line and leaves main at the audit; and the audit stays on record.

use dst_court::{Matrix, Rng, Trace};
use worth_query_host::{Acted, CommitId, Error, Run, Session, MAIN};

use super::super::governed_home::{Edit, Gov, Item, OPEN};
use super::super::matrix_run::run_matrix;
use super::elevation_expiry::Elevated;

pub const MATRIX: Matrix = Matrix::new("no_rewind_passes_an_elevation_audit", 16, 1);

#[test]
fn no_rewind_passes_an_elevation_audit() {
    run_matrix(&MATRIX, |seed, _, trace| rewind(seed, trace));
}

fn rewind(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let elevated = Elevated::create(&mut rng);
    let admin = elevated.home.session(elevated.admin).expect("a session");
    admin.branches().switch(MAIN).expect("switches");
    admin.history().bookmark("before").expect("bookmarks");
    let elevation = elevated.elevate();
    let audit = elevation
        .receipt
        .commit()
        .expect("the elevation commits its audit");
    let later = rng.range(0, 3);
    trace.op(0, format!("{later} ordinary commits after the audit"));
    for amount in 0..later {
        admin
            .act::<Edit, _>(Run::Fresh, admin.principal(), None, |w| {
                w.in_scope(OPEN).insert(Item {
                    amount: amount as i64,
                    cost: 0,
                })
            })
            .and_then(Acted::executed)
            .expect("an ordinary commit lands");
    }
    for _ in 0..later {
        admin
            .history()
            .undo(&admin.expected_head().expect("observe history head"))
            .expect("an ordinary commit after the audit undoes");
    }
    assert_eq!(
        head(&admin),
        audit,
        "undoing the ordinary commits leaves the audit at the head"
    );
    let undone = admin
        .history()
        .undo(&admin.expected_head().expect("observe history head"))
        .map(drop);
    let reverted = admin.branches().revert_commit(audit).map(drop);
    for (rewind, refused) in [("undo", undone), ("revert", reverted)] {
        trace.note(format!(
            "{rewind}: {:?}",
            refused.as_ref().map_err(|error| error.spec().code)
        ));
        assert!(
            rewinds_past_audit(&refused),
            "{rewind} passed the audit: {refused:?}"
        );
        assert_eq!(head(&admin), audit, "a refused {rewind} moved the head");
    }
    admin
        .history()
        .goto_bookmark("before")
        .expect("returns to the bookmark");
    assert_ne!(
        admin.branch().expect("a branch"),
        MAIN,
        "the return continues on a new line"
    );
    let main = elevated.home.session(elevated.admin).expect("a session");
    main.branches().switch(MAIN).expect("switches");
    assert_eq!(
        head(&main),
        audit,
        "returning to a bookmark leaves main at the audit"
    );
    let audits = elevated
        .home
        .governance()
        .break_glass_audits()
        .expect("audits");
    assert!(
        audits
            .iter()
            .any(|record| record.grant == elevation.grant.id()),
        "the audit stays on record"
    );
}

fn head(session: &Session<Gov>) -> CommitId {
    session.pin().expect("pins").commit()
}

/// Whether `refused` is the effect ledger refusing to rewind a delivered
/// audit.
fn rewinds_past_audit(refused: &Result<(), Error>) -> bool {
    match refused {
        Err(Error::Relational(inner)) => matches!(
            **inner,
            worth_relational::Error::EffectAlreadySent { .. }
                | worth_relational::Error::ExternalEffectCannotRewind { .. }
        ),
        _ => false,
    }
}
