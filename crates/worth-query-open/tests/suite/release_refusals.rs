//! One release door: whatever a read or an action answers, a value or a
//! refusal, it is handed over only while the authority it was decided
//! under still stands. A revocation that lands before the release refuses
//! with `ReleaseUnavailable` and leaves no memo or cache behind; a
//! zero-write action is judged on what it read like any other.

use crate::suite::one_job::SaveOnce;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::ReadHeadOpsExt;

use worth_id::EntityId;
use worth_query_decl::Ability;
use worth_query_host::{Error, GrantTarget, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::bookmark_races::{race_clock, RaceClock};
use super::fixture::{
    config, config_at, drive_home, open_on, open_on_with_hooks, principal, seen_size, text, Cad,
    CadHooks, CadOp, CadOps, EditCad, Interlude, Part, SeenSize, Unit, EDITOR, SCOPE,
};
use super::posture_isolation::{drive_in, refile};

mod edges;

/// What `read` answers on a fresh world when `race` lands on the last
/// clock reading `read` takes undisturbed: the release door's, after
/// everything it computed. An undisturbed run counts the readings first,
/// since a race landing earlier may shorten the read.
pub(super) fn at_release<W, T>(
    world: impl Fn(&Arc<RaceClock>) -> W,
    race: impl Fn(&W) -> Box<dyn FnOnce() + Send>,
    read: impl Fn(&W) -> Result<T, Error>,
) -> Result<T, Error> {
    let raced = |nth, race: &dyn Fn(&W) -> Box<dyn FnOnce() + Send>| {
        let clock = race_clock();
        let world = world(&clock);
        clock.arm(nth, race(&world));
        let answer = read(&world);
        (clock.ran(), answer)
    };
    let readings = (0..64)
        .find(|&nth| !raced(nth, &|_| Box::new(|| ())).0)
        .expect("a read takes fewer than 64 clock readings");
    let last = readings
        .checked_sub(1)
        .expect("the read takes a clock reading");
    let (ran, answer) = raced(last, &race);
    assert!(ran, "the race lands on the release");
    answer
}

/// A home on `clock` and its editor, granted `rights` as `editor`.
fn editor_on(clock: &Arc<RaceClock>, rights: &[Ability]) -> (Home<Cad>, EntityId) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = principal(&home, "editor", rights);
    (home, editor)
}

/// Revokes the editor's grant on the scope its rows live in.
fn revoke_editor(home: &Home<Cad>) -> Box<dyn FnOnce() + Send> {
    revoke(home, "editor", GrantTarget::Scope(SCOPE))
}

/// Revokes the grant `label` on `target`.
fn revoke(home: &Home<Cad>, label: &str, target: GrantTarget) -> Box<dyn FnOnce() + Send> {
    let (home, label) = (home.clone(), label.to_owned());
    Box::new(move || {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.revoke(target, id)).unwrap();
    })
}

fn unavailable<T: std::fmt::Debug>(answer: Result<T, Error>) {
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
}

#[test]
fn an_action_refusing_after_its_authority_is_revoked_is_withheld() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let actor = home.session(principal(&home, "actor", EDITOR)).unwrap();
    let bolt = editor
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        })
        .unwrap();
    let revoke_home = home.clone();
    hooks.arm_step(move |_| {
        revoke_home
            .govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"actor"),
                )
            })
            .unwrap();
    });
    let refused = actor.act(EditCad {
        batch: CadOps {
            ops: vec![CadOp::ReadPartYThenRefuseAfterStep {
                part: bolt,
                fallback: actor.principal(),
            }],
        },
    });
    unavailable(refused.map_err(worth_query_host::Error::from));
}

#[test]
fn a_zero_write_action_is_judged_on_the_row_it_read() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = editor
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 1,
        })
        .unwrap();
    let other = home.session(editor.principal()).unwrap();
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    hooks.arm_step(move |_| {
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            other
                .act(crate::suite::fixture::SetPartY { part: bolt, y: 2 })
                .unwrap();
        }
    });
    editor
        .act(EditCad {
            batch: CadOps {
                ops: vec![CadOp::ReadPartY { part: bolt }, CadOp::FireStep],
            },
        })
        .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 2, "the stale read retries");
    assert_eq!(
        editor.pin().unwrap().view(bolt).unwrap().y,
        2,
        "never the row as it stood before the edit"
    );
}

#[test]
fn a_persisted_answer_revoked_mid_compute_is_refused_and_never_cached() {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = drive_home(move |reads, doc| {
        let size = seen_size(reads, doc)?;
        hold.pause();
        Ok(size)
    });
    let (home, editor, reader, (first, second, doc)) = drive_in(home);
    let pin = reader.pin().unwrap();
    let mut after_refile = None;
    let produced = interlude.during(
        || home.save::<SeenSize>(&pin, doc),
        || {
            refile(&editor, doc, (first, second));
            after_refile = Some(worth_query_ops::OpsHome::new(&home).media_counters());
        },
    );
    unavailable(produced);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    let writes = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&after_refile.unwrap())
        .writes;
    assert_eq!(writes, 0, "nothing reaches the persistent cache");
    let again = home.save::<SeenSize>(&reader.pin().unwrap(), doc);
    assert_eq!(again.unwrap(), -1, "recomputed under the reader's rights");
}

#[test]
fn a_home_row_refusal_revoked_at_release_is_withheld() {
    let world = |clock: &Arc<RaceClock>| {
        let (home, editor) = editor_on(clock, EDITOR);
        let editor = home.session(editor).unwrap();
        let res = editor
            .act(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::InsertSupplier { name: text("acme") }],
                },
            })
            .unwrap();
        let acme = res.suppliers[0];
        editor
            .act(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::DeleteSupplier { supplier: acme }],
                },
            })
            .unwrap();
        (home, editor, acme)
    };
    let (_, editor, acme) = world(&race_clock());
    let gone = editor.home_row(acme).map(drop);
    assert!(
        matches!(gone, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{gone:?}"
    );
    unavailable(at_release(
        world,
        |(home, _, _)| revoke_editor(home),
        |(_, editor, acme)| editor.home_row(*acme).map(drop),
    ));
}

#[test]
fn a_home_record_revoked_at_release_is_withheld() {
    let world = |clock: &Arc<RaceClock>| {
        let (home, editor) = editor_on(clock, EDITOR);
        let editor = home.session(editor).unwrap();
        editor
            .act(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::PutUnit {
                        code: text("mm"),
                        per_metre: 1000,
                        supplier: None,
                    }],
                },
            })
            .unwrap();
        (home, editor)
    };
    let unit = |(_, editor): &(Home<Cad>, Session<Cad>)| {
        Ok(editor
            .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())?
            .is_some())
    };
    assert!(unit(&world(&race_clock())).unwrap(), "the unit is shown");
    let main = GrantTarget::Branch(MAIN);
    unavailable(at_release(
        world,
        |(home, _)| revoke(home, "editor@main", main),
        unit,
    ));
}

#[test]
fn a_capability_answer_revoked_at_release_is_withheld() {
    let world = |clock: &Arc<RaceClock>| {
        let (home, editor) = editor_on(clock, EDITOR);
        let editor = home.session(editor).unwrap();
        (home, editor)
    };
    unavailable(at_release(
        world,
        |(home, _)| revoke_editor(home),
        |(_, editor)| editor.can(Ability::Read, GrantTarget::Scope(SCOPE)),
    ));
}

#[test]
fn a_field_merge_revoked_at_release_is_decided_again_under_the_new_authority() {
    let world = |clock: &Arc<RaceClock>| {
        let rights = [EDITOR, &[Ability::Merge]].concat();
        let (home, merger) = editor_on(clock, &rights);
        let merger = home.session(merger).unwrap();
        let bolt = merger
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 0,
                y: 0,
            })
            .unwrap();
        let set = |x, y| {
            merger
                .act(crate::suite::fixture::EditCad {
                    batch: crate::suite::fixture::CadOps {
                        ops: vec![
                            crate::suite::fixture::CadOp::SetPartX { part: bolt, x },
                            crate::suite::fixture::CadOp::SetPartY { part: bolt, y },
                        ],
                    },
                })
                .unwrap();
        };
        let feature = merger.branches().create("feature").unwrap();
        merger.branches().switch(feature).unwrap();
        set(5, 0);
        merger.branches().switch(MAIN).unwrap();
        // An edit on each side, so the merge lands as a merge commit.
        set(0, 6);
        merger.branches().merge_branch(feature, None, None).unwrap();
        let pin = merger.pin().unwrap();
        (home, pin, bolt)
    };
    let (_, pin, bolt) = world(&race_clock());
    assert!(pin.why_merged(bolt, Part::X).unwrap().is_some());
    // A pinned head is refenced as authority moves: the release refuses
    // the merge decided before the revocation, and the read decides again
    // under the rights that stand, which no longer see the row.
    let raced = at_release(
        world,
        |(home, _, _)| revoke_editor(home),
        |(_, pin, bolt)| pin.why_merged(*bolt, Part::X),
    );
    assert!(matches!(raced, Ok(None)), "{raced:?}");
}

#[test]
fn a_staged_receipt_is_withheld_when_the_release_loses_authority() {
    let (published, receipt) = at_release(
        |clock| {
            let (home, who) = editor_on(clock, EDITOR);
            let editor = home.session(who).unwrap();
            (home, editor)
        },
        |(home, _)| revoke_editor(home),
        |(_, editor)| {
            editor.observe_publication(|session| {
                let (_, proposed) = session
                    .with(super::fixture::InsertPart {
                        scope: None,
                        name: text("bolt"),
                        x: 0,
                        y: 1,
                    })?
                    .settled()?;
                Ok(proposed.publish().map(drop))
            })
        },
    )
    .unwrap();
    unavailable(published);
    assert!(receipt.is_none());
}
