//! Children on other workers stay their reader's own: they disclose what
//! the reader may see, share nothing across principals, and are fenced by
//! the same release as the parent.
use worth_query_decl::ScopeKey;
use worth_query_host::{GrantTarget, Home, Session};
use worth_query_open::RamDisk;

use super::program::{
    apply, boarded, brought, built, f, measured, observe, region, report, request, workers, Areas,
    Assembly, AssemblyOp, Board, Fan, Gauge, Runs,
};
use crate::suite::fixture::{config, grant, principal, Interlude, EDITOR, SCOPE, VIEWER};

const PRIVATE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn private_editor(home: &Home<Assembly>, s: &Session<Assembly>) {
    let who = s.principal();
    grant(home, ("private", who), EDITOR, GrantTarget::Scope(PRIVATE));
}

#[test]
fn hidden_rows_and_edges_change_no_answer_and_rerun_no_child() {
    let world = |hidden: bool| {
        let (home, editor, board) = boarded(workers(4));
        private_editor(&home, &editor);
        let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
        let mut seen = vec![observe(&home, &reader, &board, true)];
        // Every range and predicate the children read gains a hidden match.
        let secret = if !hidden {
            apply(
                &editor,
                vec![AssemblyOp::InsertSolid {
                    scope: None,
                    x: f(50.),
                    height: 9,
                }],
            );
            None
        } else {
            Some(
                apply(
                    &editor,
                    vec![AssemblyOp::SeedPrivateContacts {
                        scope: PRIVATE.get(),
                        owners: vec![board.ids[1], board.ids[2], board.ids[3]],
                    }],
                )[0],
            )
        };
        seen.push(observe(&home, &reader, &board, true));
        // The same children computed afresh with the hidden rows present.
        let fresh = home.session(principal(&home, "fresh", EDITOR)).unwrap();
        seen.push(observe(&home, &fresh, &board, true));
        let op = match secret {
            Some(secret) => AssemblyOp::SetSolidHeight {
                id: secret,
                height: 2,
            },
            None => AssemblyOp::InsertSolid {
                scope: None,
                x: f(50.),
                height: 9,
            },
        };
        apply(&editor, vec![op]);
        seen.push(observe(&home, &reader, &board, true));
        seen
    };
    let public = world(false);
    assert_eq!(public[1].0, 0, "warm");
    assert_eq!(world(true), public);
}

#[test]
fn two_principals_never_answer_from_each_others_children() {
    let (home, editor, board) = boarded(workers(4));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let (parents, runs, full) = observe(&home, &editor, &board, true);
    assert_eq!((parents, runs), (1, [1; 10]));
    // The viewer may not see the probed box, and runs every child itself.
    let (parents, runs, withheld) = observe(&home, &viewer, &board, true);
    assert_eq!((parents, runs), (1, [1; 10]));
    assert_ne!(withheld, full);
    let boxes = |s: &Session<Assembly>| s.pin().unwrap().probe::<Areas>(region()).unwrap().len();
    assert_eq!((boxes(&editor), boxes(&viewer)), (1, 0));
    assert_eq!(observe(&home, &editor, &board, true), (0, [0; 10], full));
    assert_eq!(
        observe(&home, &viewer, &board, true),
        (0, [0; 10], withheld)
    );
}

#[test]
fn a_right_revoked_during_a_batch_releases_none_of_it() {
    let interlude = Interlude::default();
    let (hold, runs) = (interlude.clone(), Runs::default());
    let home = built(
        &RamDisk::new(),
        config().workers(workers(4)),
        move |c, gauge| {
            let answer = measured(c, gauge, &runs)?;
            if matches!(gauge, Gauge::Height(_)) {
                hold.pause();
            }
            Ok(answer)
        },
        brought,
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    let board = Board::new(&editor, Runs::default());
    let rows = [0, 8, 9].map(|at| board.ids[at]);
    let fan = Fan::batch(rows.map(Gauge::Height));
    let withdrawn = interlude.during(
        || request(&reader, |ctx| report(ctx, &fan)),
        || {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"reader"),
                )
            })
            .unwrap();
        },
    );
    assert!(
        matches!(withdrawn, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{withdrawn:?}"
    );
    let left = Fan::batch(rows.map(Gauge::Exists));
    let gone = request(&reader, |ctx| report(ctx, &left));
    assert_eq!(gone.unwrap(), 0, "no child kept what the reader lost");
    let kept = request(&reader, |ctx| report(ctx, &fan));
    assert!(
        matches!(kept, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{kept:?}"
    );
}
