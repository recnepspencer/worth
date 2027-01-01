//! A write reads a keyed home record and spends a program nonce inside
//! its own attempt: the read joins the attempt's read set, so a change
//! landing mid-attempt reruns it rather than losing an update; a nonce is
//! spent once across racing writers; a spent nonce outlives the undo of
//! the commit that spent it; and a branch right that lapses before the
//! commit seals lands neither the read nor the write it admitted.

use std::{sync::Arc, time::Duration};
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{Ability, InlineBytes, Timestamp};
use worth_query_host::{Grant, GrantTarget, Home, Session, MAIN};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{
    clock, config, config_at, open_on_with_hooks, principal, rights_on, text, Cad, CadHomeOp,
    CadHooks, CadOp, CadOps, EditCad, RunHomeOp, Unit, EDITOR, VIEWER,
};

const SPACE: &str = "cad.invoice";

fn hooked_home() -> (CadHooks, Home<Cad>, Session<Cad>) {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (hooks, home, editor)
}

fn put_unit(session: &Session<Cad>, per_metre: i64) {
    session
        .act(EditCad {
            batch: CadOps {
                ops: vec![CadOp::PutUnit {
                    code: text("mm"),
                    per_metre,
                    supplier: Some(text("acme")),
                }],
            },
        })
        .unwrap();
}

/// Adds one to the unit's rate as a fresh read-modify-write.
fn bump(session: &Session<Cad>) {
    session
        .act(RunHomeOp {
            op: CadHomeOp::BumpUnit { code: text("mm") },
        })
        .unwrap();
}

fn rate(session: &Session<Cad>) -> i64 {
    let read = session
        .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())
        .unwrap();
    read.unwrap().decode().unwrap().per_metre
}

#[test]
fn a_tracked_record_read_reruns_an_attempt_writing_elsewhere_when_the_record_moves() {
    for run in [
        None,
        Some(worth_query_host::IdempotencyKey::unbounded([8; 32])),
    ] {
        let (hooks, home, editor) = hooked_home();
        put_unit(&editor, 1);
        let other = home.session(editor.principal()).unwrap();
        hooks.arm_step(move |attempt| {
            if attempt == 1 {
                bump(&other);
            }
        });
        let req = RunHomeOp {
            op: CadHomeOp::ReadUnitAndInsertPart { code: text("mm") },
        };

        let (made, committed) = editor
            .observe_publication(|editor| match run {
                Some(key) => editor.act_keyed(key, req),
                None => editor.act(req),
            })
            .unwrap();
        let committed = committed.unwrap();
        assert_eq!(
            *hooks.step_values.lock().unwrap(),
            vec![1, 2],
            "the rerun reads the landed write"
        );
        assert_eq!(committed.attempts(), 2);
        assert_eq!(rate(&editor), 2);
        if let Some(key) = run {
            let calls_before = hooks
                .step_attempts
                .load(std::sync::atomic::Ordering::SeqCst);
            let replay = editor
                .act_keyed(
                    key,
                    RunHomeOp {
                        op: CadHomeOp::ReadUnitAndInsertPart { code: text("mm") },
                    },
                )
                .unwrap();
            assert_eq!(replay, made);
            assert_eq!(
                hooks
                    .step_attempts
                    .load(std::sync::atomic::Ordering::SeqCst),
                calls_before
            );
        }
    }
}

#[test]
fn a_record_read_in_an_action_refuses_a_field_the_writer_may_not_read() {
    let (_hooks, home, editor) = hooked_home();
    put_unit(&editor, 1);
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let read = viewer.act(RunHomeOp {
        op: CadHomeOp::ReadUnitOnly { code: text("mm") },
    });
    assert!(
        matches!(read, Err(ref e) if e.code() == "HOST_WITHHELD"),
        "a sensitive supplier is withheld from the viewer: {read:?}"
    );
}

#[test]
fn a_program_nonce_is_spent_once() {
    let (_hooks, _home, editor) = hooked_home();
    let spend = || {
        editor
            .act(RunHomeOp {
                op: CadHomeOp::SpendNonce {
                    space: text(SPACE),
                    nonce: InlineBytes::new(b"code-1").unwrap(),
                    fire_step: false,
                },
            })
            .unwrap()
    };
    assert!(!editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(spend().is_some(), "the first spend takes the nonce");
    assert!(!spend().is_some(), "the second finds it spent");
    assert!(editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(
        !editor.is_nonce_spent("cad.other", b"code-1").unwrap(),
        "a digest is spent within its own space alone"
    );
}

#[test]
fn racing_spends_of_one_nonce_leave_one_winner() {
    let (hooks, home, editor) = hooked_home();
    let other = home.session(editor.principal()).unwrap();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            let won = other
                .act(RunHomeOp {
                    op: CadHomeOp::SpendNonce {
                        space: text(SPACE),
                        nonce: InlineBytes::new(b"code-1").unwrap(),
                        fire_step: false,
                    },
                })
                .unwrap();
            assert!(won.is_some(), "the nested spend lands first");
        }
    });
    let (_, committed) = editor
        .observe_publication(|session| {
            session.act(RunHomeOp {
                op: CadHomeOp::SpendNonce {
                    space: text(SPACE),
                    nonce: InlineBytes::new(b"code-1").unwrap(),
                    fire_step: true,
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(
        hooks.step_values.lock().unwrap().last().copied(),
        Some(0),
        "the rerun finds it spent"
    );
    assert_eq!(committed.attempts(), 2);
}

#[test]
fn an_attempt_that_checked_a_nonce_reruns_when_it_is_spent_meanwhile() {
    let (hooks, home, editor) = hooked_home();
    let other = home.session(editor.principal()).unwrap();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            other
                .act(RunHomeOp {
                    op: CadHomeOp::SpendNonce {
                        space: text(SPACE),
                        nonce: InlineBytes::new(b"code-1").unwrap(),
                        fire_step: false,
                    },
                })
                .unwrap();
        }
    });
    let (_, committed) = editor
        .observe_publication(|session| {
            session.act(RunHomeOp {
                op: CadHomeOp::CheckNonceAndInsertPart {
                    space: text(SPACE),
                    nonce: InlineBytes::new(b"code-1").unwrap(),
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(*hooks.step_values.lock().unwrap(), vec![0, 1]);
    assert_eq!(committed.attempts(), 2);
}

#[test]
fn a_spent_nonce_outlives_the_undo_of_its_commit() {
    let (_hooks, _home, editor) = hooked_home();
    editor
        .act(RunHomeOp {
            op: CadHomeOp::InsertPartAndSpendNonce {
                space: text(SPACE),
                nonce: InlineBytes::new(b"code-1").unwrap(),
            },
        })
        .unwrap();
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert!(editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    let again = editor
        .act(RunHomeOp {
            op: CadHomeOp::SpendNonce {
                space: text(SPACE),
                nonce: InlineBytes::new(b"code-1").unwrap(),
                fire_step: false,
            },
        })
        .unwrap();
    assert!(!again.is_some(), "an undone commit's nonce stays spent");
}

/// When the clerk's window on main closes.
const LAPSES: Timestamp = Timestamp::from_unix_micros(5_000_000);

/// A home on a clock the test moves, its unit priced at 1 by an editor,
/// and a clerk holding `lasting` on main for good and `lapsing` there
/// until [`LAPSES`].
fn lapsing(
    lasting: &[Ability],
    lapsing: &[Ability],
) -> (CadHooks, Arc<ManualClock>, Session<Cad>, Session<Cad>) {
    let clock = clock();
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
        hooks.clone(),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    put_unit(&editor, 1);
    let clerk = principal(&home, "clerk", lasting);
    let main = GrantTarget::Branch(MAIN);
    let id = worth_query_host::grant_named(b"clerk until it lapses");
    let window = Grant::allow(id, clerk, rights_on(main, lapsing), main);
    home.govern(|tx| tx.grant(&window.expiring_at(LAPSES)))
        .unwrap();
    let adv = clock.clone();
    hooks.arm_step(move |_| {
        adv.advance(Duration::from_secs(10)).unwrap();
    });
    (hooks, clock, editor, home.session(clerk).unwrap())
}

#[test]
fn a_record_read_under_a_lapsing_right_lands_nothing_once_it_lapses_before_the_seal() {
    let reads = [Ability::Read, Ability::ReadSensitive];
    let (_hooks, _clock, editor, clerk) = lapsing(&[Ability::Write], &reads);
    let landed = clerk.act(RunHomeOp {
        op: CadHomeOp::ReadUnitAndSpendNonce {
            code: text("mm"),
            space: text(SPACE),
        },
    });
    // A withheld reply would hide a commit that landed: check the home.
    assert!(!editor.is_nonce_spent(SPACE, &1_i64.to_le_bytes()).unwrap());
    assert!(
        matches!(landed, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{landed:?}"
    );
}

/// A reader who may commit for good, so only `Write` lapses.
const COMMITS: &[Ability] = &[Ability::Read, Ability::Commit];

#[test]
fn a_durable_write_under_a_lapsing_right_lands_nothing_once_it_lapses_before_the_seal() {
    let (_hooks, _clock, editor, clerk) = lapsing(COMMITS, &[Ability::Write]);
    let spent = clerk.act(RunHomeOp {
        op: CadHomeOp::SpendNonce {
            space: text(SPACE),
            nonce: InlineBytes::new(b"code-1").unwrap(),
            fire_step: true,
        },
    });
    assert!(!editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(
        matches!(spent, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{spent:?}"
    );
    let (_hooks, _clock, editor, clerk) = lapsing(COMMITS, &[Ability::Write]);
    let put = clerk.act(RunHomeOp {
        op: CadHomeOp::PutUnitThenStep {
            code: text("mm"),
            per_metre: 7,
        },
    });
    assert_eq!(rate(&editor), 1);
    assert!(
        matches!(put, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{put:?}"
    );
}
