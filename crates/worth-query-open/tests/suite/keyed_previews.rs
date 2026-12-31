//! A keyed run staged by `Session::prepare_preview` settles once and lands
//! that settlement with its receipt in one commit. Its key means what it
//! means to `Session::act`: a committed one replays at either door whatever
//! moved since, live or reopened, and only a commit uses one.

use worth_query_ops::OpsCommittedExt;
mod races;
mod recovery;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{
    Acted, Error, Home, PreparedPreview, Run, RunKey, Session, SnapshotRead, StagedPreview, Stamp,
};
use worth_query_open::RamDisk;

use super::fixture::{principal, EDITOR};
use super::preview_publish::{open_clocked, open_ram, PreviewCad, PreviewEdit, PreviewPart};
use worth_query_decl::EntityRef;

type Part = EntityRef<PreviewPart>;
type Staged = StagedPreview<PreviewCad, Part>;

struct World {
    disk: RamDisk,
    calls: Arc<AtomicUsize>,
    home: Home<PreviewCad>,
    who: EntityId,
}

fn world() -> World {
    let (disk, calls) = (RamDisk::new(), Arc::new(AtomicUsize::new(0)));
    let home = open_ram(&disk, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    World {
        disk,
        calls,
        home,
        who,
    }
}

impl World {
    fn session(&self) -> Session<PreviewCad> {
        self.home.session(self.who).unwrap()
    }

    fn settled(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

fn keyed(key: u8) -> Option<worth_query_host::RunKey> {
    Some(RunKey::unbounded([key; 32]).with_request([29; 32]))
}

/// Stages an insert of `tag` under `run`.
fn prepare(
    session: &Session<PreviewCad>,
    run: Option<worth_query_host::RunKey>,
    tag: i64,
) -> Result<PreparedPreview<PreviewCad, Part, ()>, Error> {
    session.prepare_preview::<_, _, _>(
        {
            let request = Run::fresh(session.principal(), PreviewEdit {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |draft, _| draft.insert(PreviewPart { tag }),
        |part, head| {
            assert_eq!(head.view(*part)?.tag, tag);
            Ok(())
        },
    )
}

fn stage(session: &Session<PreviewCad>, run: Option<worth_query_host::RunKey>, tag: i64) -> Staged {
    let ((), staged) = prepare(session, run, tag)
        .and_then(PreparedPreview::settled)
        .unwrap();
    staged
}

fn insert(
    session: &Session<PreviewCad>,
    run: Option<worth_query_host::RunKey>,
    tag: i64,
) -> Result<Acted<Part>, Error> {
    session.act(
        {
            let request = Run::fresh(session.principal(), PreviewEdit {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |draft, _| draft.insert(PreviewPart { tag }),
    )
}

/// Retries `run` at both doors with a draft neither may run, and answers
/// the stamp both replay.
fn replayed(session: &Session<PreviewCad>, run: Option<worth_query_host::RunKey>) -> Stamp {
    let acted = session.act::<_, ()>(
        {
            let request = Run::fresh(session.principal(), PreviewEdit {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| panic!("a replay drafted at the action door"),
    );
    let prepared = session.prepare_preview::<_, (), ()>(
        {
            let request = Run::fresh(session.principal(), PreviewEdit {});
            match run {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| panic!("a replay drafted at the preview door"),
        |(), _| panic!("a replay was inspected"),
    );
    match (acted, prepared) {
        (
            Ok(Acted::Replayed { stamp, .. }),
            Ok(PreparedPreview::Answered(Acted::Replayed { stamp: other, .. })),
        ) => {
            assert_eq!(stamp, other);
            stamp
        }
        (acted, Ok(PreparedPreview::Answered(prepared))) => {
            panic!("no replay: {acted:?}, {prepared:?}")
        }
        (acted, prepared) => panic!("no replay: {acted:?}, {:?}", prepared.err()),
    }
}

#[test]
fn a_staged_keyed_run_settles_once_and_lands_its_receipt_with_the_commit() {
    let w = world();
    let session = w.session();
    let staged = stage(&session, keyed(1), 17);
    let part = *staged.written();
    let (landed, committed) = session
        .publish_preview(staged)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(landed, part);
    assert_eq!(w.settled(), 1, "the run settled more than once");
    assert_eq!(committed.attempts(), 1);
    let head = session.branch_head().unwrap();
    assert_eq!(committed.commit(), Some(head.head()));
    assert_eq!(replayed(&session, keyed(1)), committed.stamp());
    assert_eq!(session.branch_head().unwrap(), head);
    assert_eq!(w.settled(), 1, "a replay settled");
}

#[test]
fn a_key_either_door_committed_replays_at_both_after_the_head_moves_and_a_cold_reopen() {
    for checkpoint in [false, true] {
        let w = world();
        let session = w.session();
        let (staged_part, staged) = session
            .publish_preview(stage(&session, keyed(1), 17))
            .and_then(Acted::executed)
            .unwrap();
        let (_, acted) = insert(&session, keyed(2), 18)
            .and_then(Acted::executed)
            .unwrap();
        // The row the first run made is gone, and no draft of it would land.
        session
            .act(Run::fresh(w.who, PreviewEdit {}), |draft, _| {
                draft.delete(staged_part)
            })
            .and_then(Acted::executed)
            .unwrap();
        let head = session.branch_head().unwrap();
        assert_eq!(replayed(&session, keyed(1)), staged.stamp());
        assert_eq!(replayed(&session, keyed(2)), acted.stamp());
        assert_eq!(session.branch_head().unwrap(), head);
        if checkpoint {
            worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        }
        let World {
            disk,
            calls,
            home,
            who,
        } = w;
        drop((session, home));
        disk.crash();
        let settled = calls.load(Ordering::SeqCst);
        let home = open_ram(&disk, calls.clone());
        let session = home.session(who).unwrap();
        assert_eq!(replayed(&session, keyed(1)), staged.stamp());
        assert_eq!(replayed(&session, keyed(2)), acted.stamp());
        assert_eq!(session.branch_head().unwrap().head(), head.head());
        assert!(!session.pin().unwrap().exists(staged_part).unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), settled);
    }
}

#[test]
fn a_moved_head_refuses_the_publication_and_leaves_the_key_unused() {
    let w = world();
    let session = w.session();
    let staged = stage(&session, keyed(1), 17);
    let lost = *staged.written();
    insert(&session, None, 5).unwrap();
    let (head, settled) = (session.branch_head().unwrap(), w.settled());
    let refused = session.publish_preview(staged);
    assert!(
        matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
        "{refused:?}"
    );
    assert_eq!(session.branch_head().unwrap(), head);
    assert_eq!(w.settled(), settled, "a refused publication settled again");
    assert!(!session.pin().unwrap().exists(lost).unwrap());
    // The key is unused: the same run stages afresh on the new head.
    let (part, _) = session
        .publish_preview(stage(&session, keyed(1), 17))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().view(part).unwrap().tag, 17);
}

#[test]
fn a_refused_or_dropped_preview_uses_its_key_no_more_than_a_refused_action() {
    let w = world();
    let session = w.session();
    let head = session.branch_head().unwrap();
    let refusal = || Error::release_unavailable();
    let acted = session.act::<_, ()>(
        {
            let request = Run::fresh(w.who, PreviewEdit {});
            match keyed(1) {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| Err(refusal()),
    );
    assert!(matches!(acted, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    let undrafted = session.prepare_preview::<_, (), ()>(
        {
            let request = Run::fresh(w.who, PreviewEdit {});
            match keyed(2) {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| Err(refusal()),
        |(), _| Ok(()),
    );
    assert!(matches!(undrafted.err(), Some(ref __e) if __e.code() == "HOST_RELEASE_UNAVAILABLE"));
    let rejected = session.prepare_preview::<_, _, ()>(
        {
            let request = Run::fresh(w.who, PreviewEdit {});
            match keyed(3) {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |draft, _| draft.insert(PreviewPart { tag: 3 }),
        |_, _| Err(refusal()),
    );
    assert!(matches!(rejected.err(), Some(ref __e) if __e.code() == "HOST_RELEASE_UNAVAILABLE"));
    drop(stage(&session, keyed(4), 4));
    assert_eq!(session.branch_head().unwrap(), head);
    for key in 1..=4 {
        insert(&session, keyed(key), i64::from(key))
            .and_then(Acted::executed)
            .unwrap_or_else(|error| panic!("key {key} was used: {error:?}"));
    }
}

#[test]
fn a_key_bound_to_another_request_conflicts_at_the_preview_door() {
    let w = world();
    let session = w.session();
    let first = session.publish_preview(stage(&session, keyed(1), 17));
    first.and_then(Acted::executed).unwrap();
    let other = Some(RunKey::unbounded([1; 32]).with_request([30; 32]));
    let prepared = prepare(&session, other, 18).unwrap();
    assert!(matches!(
        prepared,
        PreparedPreview::Answered(Acted::Conflict)
    ));
    assert!(matches!(
        insert(&session, other, 18).unwrap(),
        Acted::Conflict
    ));
}

#[test]
fn a_key_retired_while_its_preview_is_staged_never_publishes() {
    let (clock, calls) = (super::fixture::clock(), Arc::new(AtomicUsize::new(0)));
    let home = open_clocked(&RamDisk::new(), &clock, calls);
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let windowed =
        |issued: Timestamp| Some(RunKey::windowed(issued, [1; 32]).with_request([29; 32]));
    let run = windowed(home.clock().unwrap());
    let staged = stage(&session, run, 17);
    let part = *staged.written();
    clock.advance(Duration::from_secs(60)).unwrap();
    worth_query_ops::OpsHome::new(&home)
        .retire_keyed_runs(Duration::from_secs(30))
        .unwrap();
    // The watermark the key was decided under has moved past it: a receipt
    // written now would already be one retirement could have deleted.
    let refused = session.publish_preview(staged);
    assert!(
        matches!(&refused, Err(error) if !error.is_fatal()),
        "{refused:?}"
    );
    assert!(!session.pin().unwrap().exists(part).unwrap());
    for answer in [
        prepare(&session, run, 17).err(),
        insert(&session, run, 17).err(),
    ] {
        assert!(
            matches!(answer, Some(ref __e) if __e.code() == "HOST_IDEMPOTENCY_UNKNOWN"),
            "{answer:?}"
        );
    }
}
