//! A write reads a keyed home record and spends a program nonce inside
//! its own attempt: the read joins the attempt's read set, so a change
//! landing mid-attempt reruns it rather than losing an update; a nonce is
//! spent once across racing writers; a spent nonce outlives the undo of
//! the commit that spent it; and a branch right that lapses before the
//! commit seals lands neither the read nor the write it admitted.

use std::{sync::Arc, time::Duration};
use worth_query_ops::{OpsCommittedExt, OpsDraftAdvancedExt, OpsSessionExt};

use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{Acted, Draft, Error, Grant, GrantTarget, Run, Session, MAIN};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{
    clock, config_at, editor_home, open_on, part, principal, rights_on, text, Cad, Edit, Unit,
    EDITOR, VIEWER,
};

const SPACE: &str = "cad.invoice";

fn unit(per_metre: i64) -> Unit {
    Unit {
        code: text("mm"),
        per_metre,
        supplier: Some(text("acme")),
    }
}

/// Adds one to the unit's rate as a fresh read-modify-write.
fn bump(session: &Session<Cad>) {
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            let now = w
                .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())?
                .expect("seeded");
            w.put_record(unit(now.per_metre + 1))
        })
        .and_then(Acted::executed)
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
        Some(worth_query_host::RunKey::unbounded([8; 32]).with_request([9; 32])),
    ] {
        let (home, editor) = editor_home();
        editor
            .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                w.put_record(unit(1))
            })
            .and_then(Acted::executed)
            .unwrap();
        let other = home.session(editor.principal()).unwrap();
        let mut seen = Vec::new();
        let (_, committed) = editor
            .act(
                {
                    let request = Run::fresh(editor.principal(), Edit {});
                    match run {
                        Some(key) => request.with_request_key(key),
                        None => request,
                    }
                },
                |w, _| {
                    let now = w
                        .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())?
                        .expect("seeded");
                    if seen.is_empty() {
                        bump(&other);
                    }
                    seen.push(now.per_metre);
                    // A branch row priced from the rate: only the read ties them.
                    w.insert(part("bolt", now.per_metre, 0)).map(drop)
                },
            )
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(seen, vec![1, 2], "the rerun reads the landed write");
        assert_eq!(committed.attempts(), 2);
        assert_eq!(rate(&editor), 2);
        if run.is_some() {
            let replay = editor
                .act::<_, ()>(
                    {
                        let request = Run::fresh(editor.principal(), Edit {});
                        match run {
                            Some(key) => request.with_request_key(key),
                            None => request,
                        }
                    },
                    |_, _| panic!("replay must not enter the callback"),
                )
                .unwrap();
            assert!(matches!(replay, Acted::Replayed { stamp, .. } if stamp == committed.stamp()));
        }
    }
}

#[test]
fn a_record_read_in_an_action_refuses_a_field_the_writer_may_not_read() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.put_record(unit(1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let read = viewer
        .act(Run::fresh(viewer.principal(), Edit {}), |w, _| {
            w.record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())
                .map(drop)
        })
        .and_then(Acted::executed);
    assert!(
        matches!(read, Err(ref e) if e.code() == "HOST_WITHHELD"),
        "a sensitive supplier is withheld from the viewer: {read:?}"
    );
}

#[test]
fn a_program_nonce_is_spent_once() {
    let (_home, editor) = editor_home();
    let spend = || {
        editor
            .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                w.spend_nonce(SPACE, b"code-1")
            })
            .and_then(Acted::executed)
            .unwrap()
            .0
    };
    assert!(!editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(spend(), "the first spend takes the nonce");
    assert!(!spend(), "the second finds it spent");
    assert!(editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(
        !editor.is_nonce_spent("cad.other", b"code-1").unwrap(),
        "a digest is spent within its own space alone"
    );
}

#[test]
fn racing_spends_of_one_nonce_leave_one_winner() {
    let (home, editor) = editor_home();
    let other = home.session(editor.principal()).unwrap();
    let mut spent = Vec::new();
    let (_, committed) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            if spent.is_empty() {
                let (won, _) = other
                    .act(Run::fresh(other.principal(), Edit {}), |w, _| {
                        w.spend_nonce(SPACE, b"code-1")
                    })
                    .and_then(Acted::executed)
                    .unwrap();
                assert!(won, "the nested spend lands first");
            }
            let won = w.spend_nonce(SPACE, b"code-1")?;
            spent.push(won);
            Ok(won)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(spent.last(), Some(&false), "the rerun finds it spent");
    assert_eq!(committed.attempts(), 2);
}

#[test]
fn an_attempt_that_checked_a_nonce_reruns_when_it_is_spent_meanwhile() {
    let (home, editor) = editor_home();
    let other = home.session(editor.principal()).unwrap();
    let mut checked = Vec::new();
    let (_, committed) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            let spent = w.is_nonce_spent(SPACE, b"code-1")?;
            if checked.is_empty() {
                other
                    .act(Run::fresh(other.principal(), Edit {}), |w, _| {
                        w.spend_nonce(SPACE, b"code-1")
                    })
                    .and_then(Acted::executed)
                    .unwrap();
            }
            checked.push(spent);
            w.insert(part("bolt", 1, 1)).map(drop)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(checked, vec![false, true]);
    assert_eq!(committed.attempts(), 2);
}

#[test]
fn a_spent_nonce_outlives_the_undo_of_its_commit() {
    let (_home, editor) = editor_home();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bolt", 1, 1))?;
            w.spend_nonce(SPACE, b"code-1")
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert!(editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    let again = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.spend_nonce(SPACE, b"code-1")
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    assert!(!again, "an undone commit's nonce stays spent");
}

/// When the clerk's window on main closes.
const LAPSES: Timestamp = Timestamp::from_unix_micros(5_000_000);

/// A home on a clock the test moves, its unit priced at 1 by an editor,
/// and a clerk holding `lasting` on main for good and `lapsing` there
/// until [`LAPSES`].
fn lapsing(
    lasting: &[Ability],
    lapsing: &[Ability],
) -> (Arc<ManualClock>, Session<Cad>, Session<Cad>) {
    let clock = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.put_record(unit(1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let clerk = principal(&home, "clerk", lasting);
    let main = GrantTarget::Branch(MAIN);
    let id = worth_query_host::grant_named(b"clerk until it lapses");
    let window = Grant::allow(id, clerk, rights_on(main, lapsing), main);
    home.govern(|tx| tx.grant(&window.expiring_at(LAPSES)))
        .unwrap();
    (clock, editor, home.session(clerk).unwrap())
}

/// Runs `write` as the clerk, the window closing after its work and
/// before its commit seals.
fn across_the_lapse<R>(
    clock: &ManualClock,
    clerk: &Session<Cad>,
    mut write: impl FnMut(&mut Draft<'_, Cad, Edit>) -> Result<R, Error>,
) -> Result<R, Error> {
    clerk
        .act(Run::fresh(clerk.principal(), Edit {}), |w, _| {
            let wrote = write(w)?;
            clock.advance(Duration::from_secs(10)).unwrap();
            Ok(wrote)
        })
        .and_then(Acted::executed)
        .map(|(wrote, _)| wrote)
}

#[test]
fn a_record_read_under_a_lapsing_right_lands_nothing_once_it_lapses_before_the_seal() {
    let reads = [Ability::Read, Ability::ReadSensitive];
    let (clock, editor, clerk) = lapsing(&[Ability::Write], &reads);
    let landed = across_the_lapse(&clock, &clerk, |w| {
        let read = w
            .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())?
            .expect("seeded");
        w.spend_nonce(SPACE, &read.per_metre.to_le_bytes())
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
    let (clock, editor, clerk) = lapsing(COMMITS, &[Ability::Write]);
    let spent = across_the_lapse(&clock, &clerk, |w| w.spend_nonce(SPACE, b"code-1"));
    assert!(!editor.is_nonce_spent(SPACE, b"code-1").unwrap());
    assert!(
        matches!(spent, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{spent:?}"
    );
    let (clock, editor, clerk) = lapsing(COMMITS, &[Ability::Write]);
    let put = across_the_lapse(&clock, &clerk, |w| w.put_record(unit(7)));
    assert_eq!(rate(&editor), 1);
    assert!(
        matches!(put, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{put:?}"
    );
}
