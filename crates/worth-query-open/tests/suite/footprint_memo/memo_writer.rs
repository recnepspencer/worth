//! A home's memo writer persists answers and nothing else: it opens no
//! session, ref, branch or governance door, writes only on snapshots of its
//! own home, and never keeps that home open.

use crate::suite::one_job::{runs, SaveOnce};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::MemoWriter;

use crate::suite::fixture::{
    config, counting_home, editor_home, open_on, principal, ram_home, Count, PartCount, EDITOR,
};

fn shareable<T: Clone + Send + Sync + 'static>() {}

#[test]
fn memo_writers_share_across_threads_for_any_program_type() {
    // Neither `Clone`, `Send` nor `Sync`: the writer asks nothing of `P`.
    shareable::<MemoWriter<std::cell::Cell<std::rc::Rc<()>>>>();
    shareable::<MemoWriter<crate::suite::fixture::Cad>>();
}

#[test]
fn a_memo_writer_and_its_home_share_one_persisted_answer() {
    let (home, editor) = editor_home();
    let writer = worth_query_ops::OpsHome::new(&home).memo_writer();
    let pin = editor.pin().unwrap();
    let question = Count::Page.into();
    let sample = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<PartCount>(&pin, Some(&question))
            .unwrap()
    };
    let start = sample();
    assert_eq!(writer.save::<PartCount>(&pin, Count::Page).unwrap(), 0);
    let clone = writer.clone();
    let warm = std::thread::scope(|s| {
        let pin = &pin;
        s.spawn(move || clone.save::<PartCount>(pin, Count::Page))
            .join()
            .unwrap()
    });
    assert_eq!(warm.unwrap(), 0);
    assert_eq!(home.save::<PartCount>(&pin, Count::Page).unwrap(), 0);
    let stats = sample().since(start).unwrap();
    assert_eq!((stats.settlement.executions, stats.memo_hits), (1, 2));
}

#[test]
fn a_memo_writer_refuses_a_snapshot_of_another_home() {
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), |_, _| panic!("ran on a foreign snapshot"));
    let other = ram_home();
    let who = principal(&other, "editor", EDITOR);
    let pin = other.session(who).unwrap().pin().unwrap();
    let refused = worth_query_ops::OpsHome::new(&home)
        .memo_writer()
        .save::<PartCount>(&pin, Count::Page);
    assert!(matches!(refused, Err(ref e) if e.code() == "HOST_UNSUPPORTED"));
}

#[test]
fn a_memo_writer_refuses_once_its_home_is_closing() {
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), |_, _| panic!("ran on a closing home"));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let writer = worth_query_ops::OpsHome::new(&home).memo_writer();
    let pin = editor.pin().unwrap();
    // The live pin keeps the home open, but its close fence is raised.
    assert!(home.close().is_err());
    let refused = writer.save::<PartCount>(&pin, Count::Page);
    let Err(closed) = editor.pin() else {
        panic!("a closing home admits no snapshot");
    };
    assert!(matches!(closed, ref e if e.code().starts_with("REL_")));
    assert_eq!(refused.unwrap_err().to_string(), closed.to_string());
}

#[test]
fn a_memo_writer_retains_nothing_once_its_home_is_dropped() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let writer = worth_query_ops::OpsHome::new(&home).memo_writer();
    let pin = home.session(who).unwrap().pin().unwrap();
    let saved = writer.save::<PartCount>(&pin, Count::Page);
    assert_eq!(saved.unwrap(), 0);
    drop(pin);
    home.close().unwrap();
    drop(home);
    // The writer outlives its home without holding it: the media reopens.
    let reopened = open_on(RamMedia::new(&disk), config());
    let pin = reopened.session(who).unwrap().pin().unwrap();
    let ask = || writer.save::<PartCount>(&pin, Count::Page);
    let (stale, ran) = runs::<_, PartCount, _>(&reopened, &pin, ask);
    let closed = stale.unwrap_err();
    assert!(
        matches!(closed, ref e if e.code().starts_with("REL_")),
        "{closed}"
    );
    let ask = || {
        worth_query_ops::OpsHome::new(&reopened)
            .memo_writer()
            .save::<PartCount>(&pin, Count::Page)
    };
    let (warm, reran) = runs::<_, PartCount, _>(&reopened, &pin, ask);
    assert_eq!((warm.unwrap(), ran, reran), (0, 0, 0));
}
