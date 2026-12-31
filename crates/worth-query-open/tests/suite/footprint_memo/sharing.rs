use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::thread;
use std::time::Duration;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{
    worth_program, BranchAuthorization, InlineBytes, RebacPolicy, WorthBinaryValue,
};
use worth_query_host::{Error, Home, PinnedSnapshot, SnapshotRead};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use crate::suite::fixture::{
    answered, config, count_parts, counting_home, drive_home, editor_home, principal, seen_size,
    Cad, Count, Doc, Interlude, PartCount, SeenSize, EDITOR, VIEWER,
};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use crate::suite::posture_isolation::{drive_in, refile};

const LIMIT: Duration = Duration::from_secs(10);

// All followers have crossed the start barrier. Hold the leader long enough
// to catch an independent run or a premature return.
fn assert_waiting<T>(results: &mpsc::Receiver<T>) {
    assert!(matches!(
        results.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
}

/// The cad home, held each time it starts to count.
fn held(
    count: impl Fn(
            &worth_query_host::Confined<'_, Cad, PartCount>,
            &crate::suite::fixture::Counting,
        )
            -> Result<u64, worth_query_host::Demanded<worth_query_decl::lowering::NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> (Home<Cad>, worth_query_host::Session<Cad>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), move |c, asked| {
        hold.pause();
        count(c, asked)
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor, interlude)
}

#[test]
fn sixteen_cold_readers_share_one_output_and_count_fifteen_hits() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let start = Barrier::new(16);
    let ask = || {
        thread::scope(|s| {
            for _ in 0..16 {
                s.spawn(|| {
                    start.wait();
                    let slots = Count::Slots(10, 4000);
                    assert_eq!(pin.once::<PartCount>(slots).unwrap(), 0);
                });
            }
        });
    };
    assert_eq!(runs::<_, PartCount, _>(&home, &pin, ask).1, 1);
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (1, 15, 1));
}

#[test]
fn other_inputs_and_other_disclosures_finish_while_a_recipe_is_blocked() {
    let (home, editor, interlude) = held(count_parts);
    let alice = editor.pin().unwrap();
    let bob = home
        .session(principal(&home, "bob", VIEWER))
        .unwrap()
        .pin()
        .unwrap();
    assert_ne!(
        alice.disclosure_fingerprint().unwrap(),
        bob.disclosure_fingerprint().unwrap()
    );
    let first = interlude.during(
        || alice.once::<PartCount>(Count::Constant(1)),
        || {
            assert_eq!(alice.once::<PartCount>(Count::Constant(2)).unwrap(), 2);
            assert_eq!(bob.once::<PartCount>(Count::Constant(1)).unwrap(), 1);
        },
    );
    assert_eq!(first.unwrap(), 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        3
    );
}

#[test]
fn nested_recipes_refuse_direct_and_cross_thread_wait_cycles() {
    let (running, met) = (Barrier::new(2), AtomicU64::new(0));
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), move |c, asked| {
        let other = match asked.count {
            // Asks itself.
            Count::Constant(0) => 0,
            // One and two ask each other, once both run.
            Count::Constant(n) if asked.tag == 0 => {
                // The one refused first leaves its question to the other.
                if met.fetch_add(1, Ordering::SeqCst) < 2 {
                    running.wait();
                }
                3 - n
            }
            Count::Page
            | Count::All
            | Count::First
            | Count::AtX(_)
            | Count::Costly
            | Count::X(_)
            | Count::Cost(_)
            | Count::Exists(_)
            | Count::SumX(_)
            | Count::Slots(..)
            | Count::Constant(_)
            | Count::Sum(_)
            | Count::Below(..) => return count_parts(c, asked),
        };
        Ok(answered(
            c.ask::<PartCount>(&Count::Constant(other).into())?,
        ))
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = editor.pin().unwrap();
    let ask = |n| pin.once::<PartCount>(Count::Constant(n));
    assert!(matches!(ask(0), Err(ref e) if e.code() == "HOST_MEMO_CYCLE"));
    thread::scope(|s| {
        let (first, second) = (s.spawn(|| ask(1)), s.spawn(|| ask(2)));
        for refused in [first.join().unwrap(), second.join().unwrap()] {
            assert!(
                matches!(refused, Err(ref e) if e.code() == "HOST_MEMO_CYCLE"),
                "{refused:?}"
            );
        }
    });
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
}

fn retry_after_failure(panics: bool) {
    let calls = Arc::new(AtomicU64::new(0));
    let ran = calls.clone();
    let (home, editor, interlude) = held(move |_, _| {
        if ran.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(37);
        }
        assert!(!panics, "leader only");
        Err(Error::live_closed().into())
    });
    let pin = editor.pin().unwrap();
    let ask = || pin.once::<PartCount>(Count::Page);
    let start = Barrier::new(5);
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        let leader = interlude.during(
            || catch_unwind(AssertUnwindSafe(ask)),
            || {
                for _ in 0..4 {
                    let (start, tx) = (&start, tx.clone());
                    s.spawn(move || {
                        start.wait();
                        tx.send(ask()).unwrap();
                    });
                }
                start.wait();
                assert_waiting(&rx);
            },
        );
        match leader {
            Err(panic) => assert_eq!(panic.downcast_ref::<&str>(), Some(&"leader only")),
            Ok(refused) => assert!(
                matches!(refused, Err(ref e) if e.code() == "HOST_LIVE_CLOSED"),
                "{refused:?}"
            ),
        }
        for _ in 0..4 {
            assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), 37);
        }
    });
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (2, 3, 1));
}

#[test]
fn a_leaders_refusal_is_private_and_followers_retry() {
    retry_after_failure(false);
}

#[test]
fn a_panicking_leader_releases_followers_without_poisoning_the_store() {
    retry_after_failure(true);
}

/// A drive whose first run of the recipe is held after it read the size,
/// and may refuse then.
fn held_drive(refuses: bool) -> (Home<crate::suite::fixture::Drive>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let first = AtomicBool::new(true);
    let home = drive_home(move |c, doc| {
        let size = seen_size(c, doc)?;
        if first.swap(false, Ordering::SeqCst) {
            hold.pause();
            if refuses {
                return Err(Error::live_closed().into());
            }
        }
        Ok(size)
    });
    (home, interlude)
}

#[test]
fn revoked_during_a_run_neither_publishes_nor_shares_the_old_answer() {
    for refuses in [false, true] {
        let (home, interlude) = held_drive(refuses);
        let (home, editor, reader, (first, second, doc)) = drive_in(home);
        let pin = reader.pin().unwrap();
        let authorized = editor.pin().unwrap();
        let (tx, rx) = mpsc::channel();
        let start = Barrier::new(3);
        thread::scope(|s| {
            let original = interlude.during(
                || pin.once::<SeenSize>(doc),
                || {
                    for _ in 0..2 {
                        let (start, pin, tx) = (&start, &pin, tx.clone());
                        s.spawn(move || {
                            start.wait();
                            tx.send(pin.once::<SeenSize>(doc)).unwrap();
                        });
                    }
                    start.wait();
                    assert_waiting(&rx);
                    refile(&editor, doc, (first, second));
                },
            );
            // Revocation fences both the value and the recipe's refusal.
            assert!(matches!(original, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
            for _ in 0..2 {
                assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), -1);
            }
        });
        let again = || pin.once::<SeenSize>(doc).unwrap();
        let again = runs::<_, SeenSize, _>(&home, &pin, again);
        assert_eq!(again, (-1, 0), "the new answer is kept");
        let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
        assert_eq!((stats.misses, stats.hits, stats.resident), (2, 2, 1));
        // The same question, but the editor still has access.
        assert_eq!(authorized.once::<SeenSize>(doc).unwrap(), 7);
    }
}

/// A throw of dice. The seed is part of the question.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "doc.throw")]
pub struct Throw {
    seed: u64,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "doc.sample", question = Throw, output = u64, require_fresh_occurrence, reads(Doc::SIZE), memo = none)]
pub struct Sample;

type Payload = InlineBytes<65536>;

/// So many bytes, told apart by a tag.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "doc.page")]
pub struct Page {
    bytes: u32,
    tag: u8,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "doc.render", question = Page, output = Payload, reads(Doc::SIZE), memo = none)]
pub struct Render;

worth_program! {
    pub struct Reports;
    name: "doc.reports",

    declare: [Doc, Sample, Render],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The reports, whose samples are numbered as they are taken.
fn reports(config: HomeConfig) -> (Home<Reports>, PinnedSnapshot<Reports>, Interlude) {
    let interlude = Interlude::default();
    let (hold, taken) = (interlude.clone(), AtomicU64::new(0));
    let home =
        worth_query_open::HomeBuilder::<Reports>::new(RamMedia::new(&RamDisk::new()), config)
            .bind_recipe::<Sample>(move |_, _| {
                let number = taken.fetch_add(1, Ordering::SeqCst);
                hold.pause();
                Ok(number)
            })
            .bind_recipe::<Render>(|_, page| {
                let bytes = usize::try_from(page.bytes).unwrap();
                Ok(Payload::new(vec![0x58; bytes])?)
            });
    let home = home.open().unwrap().0;
    let who = principal(&home, "reporter", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    (home, pin, interlude)
}

mod resident_bytes;
mod shared_outputs;
