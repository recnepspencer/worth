//! Reviewers can render previews, but only durable heads can be signed off.

use crate::suite::fixture::cad;
use std::sync::{Arc, Barrier};
use worth_query_ops::{OpsSessionBranchesExt, OpsSessionExt};

use worth_query_decl::{Ability, Rights};
use worth_query_host::{
    BranchId, DurabilityPolicy, Error, ForkGrantCeiling, Grant, GrantTarget, IdempotencyKey,
    Session, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

use super::bookmark_races::race_clock;
use super::fixture::{config_at, editor_home, open_on, principal, ApplyBatch, Cad, EDITOR, VIEWER};

/// Enough racing reads for a switch to land inside an acquisition.
const ROUNDS: usize = 50;
const READERS: usize = 4;

fn speculative(reader: &Session<Cad>, branch: BranchId) {
    assert!(reader.branches().is_speculative(branch).unwrap());
    assert!(reader.is_speculative().unwrap());
    for result in [
        reader.durable_branch_head().map(drop),
        reader.durable_shown().map(drop),
    ] {
        assert!(
            matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::SpeculativeBranch { branch: b }) if b == branch)
        );
    }
}

#[test]
fn a_preview_reader_cannot_certify_a_gesture_even_after_cancellation() {
    let (home, author) = editor_home();
    let preview = home.session(principal(&home, "reviewer", VIEWER)).unwrap();
    let gesture = author.begin_gesture().unwrap();
    let branch = gesture.current_branch().unwrap();
    let bolt = gesture
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 7,
            y: 1,
        })
        .unwrap();
    preview.branches().switch(branch).unwrap();
    let head = preview.branch_head().unwrap();
    assert!(head.to_wire().is_err());
    let pin = preview
        .pin_at(worth_query_host::PinTarget::Commit(head.head()))
        .unwrap();
    assert_eq!(pin.view(bolt).unwrap().x, 7);
    speculative(&preview, branch);
    gesture.cancel().unwrap();
    speculative(&preview, branch);
    assert!(preview.pin().is_err());
    preview.branches().switch(MAIN).unwrap();
    assert!(preview.durable_shown().is_ok());
    assert!(matches!(
        preview.branches().is_speculative(branch),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
}

#[test]
fn memory_only_forks_refuse_durable_reads_even_at_the_parents_commit() {
    let (_home, reader) = editor_home();
    let parent = reader.durable_branch_head().unwrap();
    let scratch = reader
        .branches()
        .fork(
            "scratch",
            DurabilityPolicy::MemoryOnly,
            ForkGrantCeiling::inherit_all(),
        )
        .unwrap();
    assert!(reader.branches().is_speculative(scratch).unwrap());
    reader.branches().switch(scratch).unwrap();
    assert_eq!(reader.pin().unwrap().commit(), parent.head());
    speculative(&reader, scratch);
    assert!(reader.branch_head().unwrap().to_wire().is_err());
}

#[test]
fn durable_review_tracks_the_parent_through_adoption_and_fences_the_write() {
    let (_home, editor) = editor_home();
    let fork = editor
        .branches()
        .fork(
            "design",
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
        .unwrap();
    for branch in [MAIN, fork] {
        editor.branches().switch(branch).unwrap();
        let gesture = editor.begin_gesture().unwrap();
        assert!(!editor.is_speculative().unwrap());
        assert!(!editor.branches().is_speculative(branch).unwrap());
        let before = *editor.durable_shown().unwrap().head();
        let bolt = gesture
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 4,
                y: 1,
            })
            .unwrap();
        gesture.adopt(None).unwrap();
        let shown = editor.durable_shown().unwrap();
        let (after, pin) = (*shown.head().position(), shown.pin());
        assert_ne!(before.position().head(), after.head());
        assert_eq!(after, editor.branch_head().unwrap());
        assert_eq!((pin.branch(), pin.commit()), (branch, after.head()));
        assert_eq!(pin.view(bolt).unwrap().x, 4);
        let stale = editor.execute(
            &editor
                .plan((
                    &before,
                    IdempotencyKey::unbounded([1; 32]),
                    ApplyBatch {
                        panic_if_ran: true,
                        ..ApplyBatch::empty()
                    },
                ))
                .unwrap(),
            None,
        );
        assert!(matches!(stale, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
        editor
            .execute(
                &editor
                    .plan((
                        shown.head(),
                        IdempotencyKey::unbounded([1; 32]),
                        ApplyBatch {
                            set_part: Some(bolt),
                            set_x: Some(9),
                            ..ApplyBatch::empty()
                        },
                    ))
                    .unwrap(),
                None,
            )
            .unwrap();
        assert_eq!(pin.view(bolt).unwrap().x, 4);
        assert_eq!(editor.pin().unwrap().view(bolt).unwrap().x, 9);
    }
}

#[test]
fn a_switch_during_acquisition_cannot_redirect_the_token_or_the_pin() {
    let clock = race_clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = Arc::new(home.session(principal(&home, "editor", EDITOR)).unwrap());
    let gesture = editor.begin_gesture().unwrap();
    let branch = gesture.current_branch().unwrap();
    let reviewed = editor.branch_head().unwrap();
    let switching = editor.clone();
    // Switch after the session selects MAIN but before the read opens.
    clock.arm(0, move || switching.branches().switch(branch).unwrap());
    let shown = editor.durable_shown().unwrap();
    let (token, pin) = (*shown.head().position(), shown.pin());
    assert!(clock.ran());
    assert_eq!(editor.current_branch().unwrap(), branch);
    assert_eq!(token, reviewed);
    assert_eq!((pin.branch(), pin.commit()), (MAIN, reviewed.head()));
    speculative(&editor, branch);
}

#[test]
fn leaving_a_cancelled_gesture_during_acquisition_never_reads_as_a_lost_right() {
    let (home, author) = editor_home();
    let preview = home.session(principal(&home, "reviewer", VIEWER)).unwrap();
    // Each answer is the gesture's or MAIN's, whichever was selected.
    let selected = |result: Result<BranchId, Error>, gesture: BranchId| match result
        .map_err(worth_query_runtime::error_into_inner)
    {
        Ok(branch) => assert_eq!(branch, MAIN),
        Err(worth_query_runtime::ErrorInner::SpeculativeBranch { branch }) => {
            assert_eq!(branch, gesture)
        }
        Err(other) => panic!("neither selection answers {other:?}"),
    };
    for _ in 0..ROUNDS {
        let gesture = author.begin_gesture().unwrap();
        let branch = gesture.current_branch().unwrap();
        preview.branches().switch(branch).unwrap();
        gesture.cancel().unwrap();
        let start = Barrier::new(READERS + 1);
        std::thread::scope(|scope| {
            for _ in 0..READERS {
                scope.spawn(|| {
                    start.wait();
                    while preview.current_branch().unwrap() == branch {
                        preview.is_speculative().unwrap();
                        selected(preview.durable_branch_head().map(|_| MAIN), branch);
                        selected(preview.durable_shown().map(|s| s.pin().branch()), branch);
                    }
                });
            }
            start.wait();
            preview.branches().switch(MAIN).unwrap();
        });
    }
}

#[test]
fn switching_to_a_gesture_at_the_reviewed_commit_refuses_before_the_write() {
    let (_home, editor) = editor_home();
    let basis = *editor.durable_shown().unwrap().head();
    let gesture = editor.begin_gesture().unwrap();
    editor
        .branches()
        .switch(gesture.current_branch().unwrap())
        .unwrap();
    assert_eq!(editor.pin().unwrap().commit(), basis.position().head());
    let refused = editor.execute(
        &editor
            .plan((
                &basis,
                IdempotencyKey::unbounded([2; 32]),
                ApplyBatch {
                    panic_if_ran: true,
                    ..ApplyBatch::empty()
                },
            ))
            .unwrap(),
        None,
    );
    assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
}

#[test]
fn a_matching_branch_number_in_a_speculative_copy_cannot_consume_a_durable_review() {
    // Two copies of the same home allocate the same next branch number.
    let (_source, reviewer) = editor_home();
    let (_copy, editor) = editor_home();
    let fork = reviewer.branches().create("design").unwrap();
    reviewer.branches().switch(fork).unwrap();
    let basis = *reviewer.durable_shown().unwrap().head();
    let gesture = editor.begin_gesture().unwrap();
    assert_eq!(fork, gesture.current_branch().unwrap());
    editor.branches().switch(fork).unwrap();
    let preview = editor.branch_head().unwrap();
    assert_eq!(basis.position().head(), preview.head());
    assert_eq!(
        basis.position().movement_generation(),
        preview.movement_generation()
    );
    let refused = editor.execute(
        &editor
            .plan((
                &basis,
                IdempotencyKey::unbounded([2; 32]),
                ApplyBatch {
                    insert_name: Some(super::fixture::text("approved")),
                    insert_x: Some(1),
                    ..ApplyBatch::empty()
                },
            ))
            .unwrap(),
        None,
    );
    assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    assert_eq!(editor.branch_head().unwrap(), preview);
}

#[test]
fn losing_entry_hides_the_class_of_a_branch_but_never_tells_a_cancellation() {
    let (home, author) = editor_home();
    let who = principal(&home, "reviewer", VIEWER);
    let reader = home.session(who).unwrap();
    let gesture = author.begin_gesture().unwrap();
    let shut_out = |branch: BranchId| {
        let target = GrantTarget::Branch(branch);
        let id = worth_query_host::grant_named(&branch.get().to_le_bytes());
        home.govern(|tx| tx.grant(&Grant::deny(id, who, Rights::of(&[Ability::Enter]), target)))
            .unwrap();
    };
    let refused = |result: Result<(), Error>, branch| {
        assert!(
            matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Authz(e)) if matches!(*e,
            worth_authz::Error::MissingRight { principal, ability: Ability::Enter, target }
            if principal == who && target == GrantTarget::Branch(branch)))
        );
    };
    let branch = gesture.current_branch().unwrap();
    reader.branches().switch(branch).unwrap();
    shut_out(branch);
    assert!(reader.pin().is_err());
    // The gesture it entered answers alike before and after it is gone.
    speculative(&reader, branch);
    gesture.cancel().unwrap();
    speculative(&reader, branch);

    reader.branches().switch(MAIN).unwrap();
    refused(reader.branches().is_speculative(branch).map(drop), branch);
    shut_out(MAIN);
    for result in [
        reader.branches().is_speculative(MAIN).map(drop),
        reader.is_speculative().map(drop),
        reader.durable_branch_head().map(drop),
        reader.durable_shown().map(drop),
    ] {
        refused(result, MAIN);
    }
}

#[test]
fn durable_heads_and_redo_offers_survive_a_fresh_process() {
    use super::fixture::{config, directory};
    use worth_query_host::{BranchHead, HistoryStep, RedoOffer};
    use worth_query_open::FsMedia;
    directory::reopen(
        "suite::durable_heads::durable_heads_and_redo_offers_survive_a_fresh_process",
        |path| {
            let (home, _) = cad(worth_query_open::HomeBuilder::<Cad>::new(
                FsMedia::open(path).unwrap(),
                config(),
            ))
            .open()
            .unwrap();
            let session = home.session(principal(&home, "writer", EDITOR)).unwrap();
            let (_, commit) = session
                .observe_publication(|session| {
                    session.act(crate::suite::fixture::InsertPart {
                        scope: None,
                        name: crate::suite::fixture::text("bolt"),
                        x: 0,
                        y: 1,
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            let before = commit.head().unwrap();
            session.history().undo(&before).unwrap();
            let offer = session
                .history()
                .futures(&session.branch_head().unwrap())
                .unwrap()[0];
            let input = format!(
                "{}\n{}",
                before.to_wire().unwrap(),
                offer.to_wire().unwrap()
            );
            drop(session);
            home.close().unwrap();
            input.into_bytes()
        },
        |path, input| {
            let mut text = String::new();
            input.read_to_string(&mut text).unwrap();
            let (token, offer) = text.split_once('\n').unwrap();
            let before = BranchHead::from_wire(token.parse().unwrap());
            let offer = RedoOffer::from_wire(offer.parse().unwrap());
            let (home, _) = cad(worth_query_open::HomeBuilder::<Cad>::new(
                FsMedia::open(path).unwrap(),
                config(),
            ))
            .open()
            .unwrap();
            let (who, _) = worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(b"writer")
                .unwrap();
            let session = home.session(who).unwrap();
            assert_eq!(
                session
                    .history()
                    .futures(&session.branch_head().unwrap())
                    .unwrap(),
                [offer]
            );
            let HistoryStep::Moved { head, .. } = session.history().redo_to(&offer).unwrap() else {
                panic!("redo")
            };
            assert_eq!(head.head(), before.head());
            assert_eq!(head.movement_generation(), before.movement_generation() + 2);
            assert!(matches!(
                session.history().undo(&before),
                Err(ref e) if e.code() == "REL_HEAD_MOVED"));
        },
    );
}

#[test]
fn redo_wire_rejects_conflicting_fences_and_unknown_versions() {
    use worth_query_host::RedoWire;
    let (_home, session) = editor_home();
    let initial = session.branch_head().unwrap().to_wire().unwrap();
    session
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 1,
        })
        .unwrap();
    let next = session.branch_head().unwrap().to_wire().unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let returned = session.branch_head().unwrap();
    let same_commit = returned.to_wire().unwrap();
    let offer = session.history().futures(&returned).unwrap()[0];
    assert_eq!(
        offer.to_wire().unwrap().to_string(),
        format!("1.{same_commit}.{same_commit}")
    );
    let mut foreign = next.to_string();
    let different = if &foreign[2..4] == "00" { "01" } else { "00" };
    foreign.replace_range(2..4, different);
    let keeper = session.history().lines().unwrap()[0].line();
    session.history().checkout(keeper).unwrap();
    let other = session.branch_head().unwrap().to_wire().unwrap();
    for invalid in [
        format!("1.{initial}.{next}"),
        format!("1.{initial}.{same_commit}"),
        format!("1.{other}.{foreign}"),
        format!("2.{initial}.{initial}"),
        format!("1.{initial}"),
        format!("1.{initial}.{initial}.extra"),
        format!("1.invalid.{initial}"),
    ] {
        assert!(invalid.parse::<RedoWire>().is_err(), "{invalid}");
    }
}

// Keep the writer and reader on MAIN. Only a third principal allocates
// a line before the writer starts the gesture that will reach the reader.
fn adopted_birth(activity: impl FnOnce(&Session<Cad>)) -> (BranchId, [u8; 16]) {
    let (home, writer) = editor_home();
    let other = home.session(principal(&home, "private", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "external", VIEWER)).unwrap();
    activity(&other);
    let gesture = writer.begin_gesture().unwrap();
    let branch = gesture.current_branch().unwrap();
    let bolt = gesture
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 7,
            y: 1,
        })
        .unwrap();
    gesture.adopt(None).unwrap();
    let pin = reader.durable_shown().unwrap();
    assert_eq!(pin.pin().branch(), MAIN);
    assert_eq!(pin.pin().view(bolt).unwrap().x, 7);
    (branch, bolt.id().to_le_bytes())
}

#[test]
fn a_cancelled_private_gesture_cannot_rename_an_adopted_birth() {
    let control = adopted_birth(|_| {});
    let twin = adopted_birth(|other| other.begin_gesture().unwrap().cancel().unwrap());
    assert_ne!(control.0, twin.0);
    assert_eq!(control.1, twin.1);
}

#[test]
fn a_private_fork_cannot_rename_an_adopted_birth() {
    let control = adopted_birth(|_| {});
    let twin = adopted_birth(|other| {
        other
            .branches()
            .fork(
                "private",
                DurabilityPolicy::PowerLossDurable,
                ForkGrantCeiling::at_most(Rights::of(&[Ability::Enter])),
            )
            .unwrap();
    });
    assert_ne!(control.0, twin.0);
    assert_eq!(control.1, twin.1);
}

fn public_births(activity: impl FnOnce(&Session<Cad>, &Session<Cad>)) -> [[u8; 16]; 2] {
    let (home, writer) = editor_home();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "external", VIEWER)).unwrap();
    activity(&writer, &other);
    let direct = writer
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("direct"),
            x: 1,
            y: 1,
        })
        .unwrap();
    let gesture = writer.begin_gesture().unwrap();
    let adopted = gesture
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("adopted"),
            x: 2,
            y: 1,
        })
        .unwrap();
    gesture.adopt(None).unwrap();
    let pin = reader.durable_shown().unwrap();
    assert_eq!(pin.pin().branch(), MAIN);
    assert_eq!(pin.pin().view(direct).unwrap().x, 1);
    assert_eq!(pin.pin().view(adopted).unwrap().x, 2);
    assert_ne!(direct, adopted);
    [direct, adopted].map(|row| row.id().to_le_bytes())
}

fn cancelled_insert(actor: &Session<Cad>) {
    let gesture = actor.begin_gesture().unwrap();
    let draft = gesture
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("draft"),
            x: 3,
            y: 1,
        })
        .unwrap();
    assert!(gesture.pin().unwrap().exists(draft).unwrap());
    gesture.cancel().unwrap();
    assert!(!actor.pin().unwrap().exists(draft).unwrap());
}

fn work_on_private_fork(actor: &Session<Cad>) {
    let fork = actor.branches().create("private").unwrap();
    actor.branches().switch(fork).unwrap();
    let local = actor
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("local"),
            x: 4,
            y: 1,
        })
        .unwrap();
    cancelled_insert(actor);
    actor.branches().switch(MAIN).unwrap();
    assert!(!actor.pin().unwrap().exists(local).unwrap());
}

#[test]
fn private_fork_inserts_cannot_rename_public_births() {
    let control = public_births(|_, _| {});
    assert_eq!(
        control,
        public_births(|_, other| work_on_private_fork(other))
    );
    // Even for the same principal, the branch alone separates the runs.
    assert_eq!(
        control,
        public_births(|writer, _| work_on_private_fork(writer))
    );
}

#[test]
fn another_writers_cancelled_insert_cannot_rename_public_births() {
    assert_eq!(
        public_births(|_, _| {}),
        public_births(|_, other| cancelled_insert(other))
    );
}

#[test]
fn contending_gesture_writers_keep_distinct_adopted_rows_after_a_crash() {
    use super::fixture::config;
    let disk = RamDisk::new();
    let (reader, ids) = {
        let home = open_on(RamMedia::new(&disk), config());
        let reader = principal(&home, "external", VIEWER);
        let a = home.session(principal(&home, "a", EDITOR)).unwrap();
        let b = home.session(principal(&home, "b", EDITOR)).unwrap();
        // There can be only one open gesture on MAIN. Hold the winner
        // through the competing begin, then retry the refused writer.
        let barrier = Barrier::new(2);
        let begin = |s: &Session<Cad>| {
            barrier.wait();
            s.begin_gesture()
        };
        let both = std::thread::scope(|scope| {
            let first = scope.spawn(|| begin(&a));
            let second = begin(&b);
            (first.join().unwrap(), second)
        });
        let (winner, next) = match (
            both.0.map_err(worth_query_runtime::error_into_inner),
            both.1.map_err(worth_query_runtime::error_into_inner),
        ) {
            (Ok(g), Err(worth_query_runtime::ErrorInner::Relational(e)))
                if matches!(*e, worth_relational::Error::GestureActive(_)) =>
            {
                (g, &b)
            }
            (Err(worth_query_runtime::ErrorInner::Relational(e)), Ok(g))
                if matches!(*e, worth_relational::Error::GestureActive(_)) =>
            {
                (g, &a)
            }
            _ => panic!("exactly one writer must acquire the parent"),
        };
        let adopt = |gesture: worth_query_host::Session<Cad>, name, x| {
            let row = gesture
                .act(crate::suite::fixture::InsertPart {
                    scope: None,
                    name: crate::suite::fixture::text(name),
                    x,
                    y: 1,
                })
                .unwrap();
            gesture.adopt(None).unwrap();
            row
        };
        let first = adopt(winner, "first", 1);
        let second = adopt(next.begin_gesture().unwrap(), "second", 2);
        assert_ne!(first, second);
        (reader, [first, second])
    };
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let reader = home.session(reader).unwrap();
    let shown = reader.durable_shown().unwrap();
    for (id, x) in ids.into_iter().zip([1, 2]) {
        assert_eq!(shown.pin().view(id).unwrap().x, x);
    }
}

#[test]
fn recreating_a_branch_name_resumes_its_own_sequence_after_a_crash() {
    use super::fixture::{config, OWNER};
    let disk = RamDisk::new();
    let (owner, old) = {
        let home = open_on(RamMedia::new(&disk), config());
        let owner = principal(&home, "owner", OWNER);
        let session = home.session(owner).unwrap();
        let fork = session.branches().create("private").unwrap();
        session.branches().switch(fork).unwrap();
        let old = session
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("row"),
                x: 1,
                y: 1,
            })
            .unwrap();
        session.branches().switch(MAIN).unwrap();
        session.branches().delete("private").unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        (owner, old)
    };
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(owner).unwrap();
    let fork = session.branches().create("private").unwrap();
    session.branches().switch(fork).unwrap();
    let new = session
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("row"),
            x: 1,
            y: 1,
        })
        .unwrap();
    assert_ne!(old, new);
    assert!(!session.pin().unwrap().exists(old).unwrap());
}
