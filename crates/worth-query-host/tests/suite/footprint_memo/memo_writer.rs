//! A home's memo writer persists readings and nothing else: it opens no
//! session, ref, branch or governance door, writes only on snapshots of its
//! own home, and never keeps that home open.

use worth_query_host::{Error, MemoWriter, RamDisk, RamMedia, Reading};

use crate::suite::fixture::{
    config, editor_home, open_on, principal, ram_home, PartCount, PartsByName, EDITOR,
};

fn shareable<T: Clone + Send + Sync + 'static>() {}

#[test]
fn memo_writers_share_across_threads_for_any_program_type() {
    // Neither `Clone`, `Send` nor `Sync`: the writer asks nothing of `P`.
    shareable::<MemoWriter<std::cell::Cell<std::rc::Rc<()>>>>();
    shareable::<MemoWriter<crate::suite::fixture::Cad>>();
}

#[test]
fn a_memo_writer_has_no_session_ref_branch_or_governance_door() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/memo_writer_doors.rs");
}

#[test]
fn a_memo_writer_and_its_home_share_one_persisted_reading() {
    let (home, editor) = editor_home();
    let writer = home.memo_writer();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"writer");
    let sample = || {
        home.reading_stats::<PartCount>(&pin, Some(reading))
            .unwrap()
    };
    let start = sample();
    let first = writer.produce_persisted::<PartCount>(&pin, reading, |reads| {
        Ok(reads.query(PartsByName)?.rows().len() as u64 + 7)
    });
    assert_eq!(first.unwrap(), 7);
    let clone = writer.clone();
    let warm = std::thread::scope(|s| {
        let pin = &pin;
        s.spawn(move || {
            clone.produce_persisted::<PartCount>(pin, reading, |_| panic!("recomputed"))
        })
        .join()
        .unwrap()
    });
    assert_eq!(warm.unwrap(), 7);
    let home_door = home.produce_persisted::<PartCount>(&pin, reading, |_| panic!("recomputed"));
    assert_eq!(home_door.unwrap(), 7);
    let stats = sample().since(start);
    assert_eq!((stats.executions, stats.memo_hits), (1, 2));
}

#[test]
fn a_memo_writer_refuses_a_snapshot_of_another_home() {
    let (home, _) = editor_home();
    let other = ram_home();
    let who = principal(&other, "editor", EDITOR);
    let pin = other.session(who).unwrap().pin().unwrap();
    let refused = home.memo_writer().produce_persisted::<PartCount>(
        &pin,
        Reading::whole_tables(b"foreign"),
        |_| panic!("ran on a foreign snapshot"),
    );
    assert!(matches!(refused, Err(Error::Unsupported { .. })));
}

#[test]
fn a_memo_writer_refuses_once_its_home_is_closing() {
    let (home, editor) = editor_home();
    let writer = home.memo_writer();
    let pin = editor.pin().unwrap();
    // The live pin keeps the home open, but its close fence is raised.
    assert!(home.close().is_err());
    let refused =
        writer.produce_persisted::<PartCount>(&pin, Reading::whole_tables(b"late"), |_| {
            panic!("ran on a closing home")
        });
    let Err(closed) = editor.pin() else {
        panic!("a closing home admits no snapshot");
    };
    assert!(matches!(closed, Error::Relational(_)));
    assert_eq!(refused.unwrap_err().to_string(), closed.to_string());
}

#[test]
fn a_memo_writer_retains_nothing_once_its_home_is_dropped() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let writer = home.memo_writer();
    let reading = Reading::whole_tables(b"durable");
    let pin = home.session(who).unwrap().pin().unwrap();
    let saved = writer.produce_persisted::<PartCount>(&pin, reading, |_| Ok(11));
    assert_eq!(saved.unwrap(), 11);
    drop(pin);
    home.close().unwrap();
    drop(home);
    // The writer outlives its home without holding it: the media reopens.
    let reopened = open_on(RamMedia::new(&disk), config());
    let pin = reopened.session(who).unwrap().pin().unwrap();
    let stale = writer.produce_persisted::<PartCount>(&pin, reading, |_| panic!("stale writer"));
    let closed = stale.unwrap_err();
    assert!(matches!(closed, Error::Relational(_)), "{closed}");
    let warm = reopened
        .memo_writer()
        .produce_persisted::<PartCount>(&pin, reading, |_| panic!("recomputed"));
    assert_eq!(warm.unwrap(), 11);
}
