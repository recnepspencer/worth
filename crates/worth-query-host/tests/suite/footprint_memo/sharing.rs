use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::thread;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BranchAuthorization, InlineBytes, RebacPolicy, WorthBinaryValue, WorthProducer,
    WorthQuestion,
};
use worth_query_host::{Error, Home, HomeConfig, PinnedSnapshot, RamDisk, RamMedia, SnapshotRead};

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
        ) -> Result<u64, worth_query_host::Demanded<worth_query_decl::NoRefusal>>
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
    let stats = home.memo_stats().unwrap();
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
    assert_eq!(home.memo_stats().unwrap().resident, 3);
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
    assert!(matches!(ask(0), Err(Error::CyclicProducerDependency)));
    thread::scope(|s| {
        let (first, second) = (s.spawn(|| ask(1)), s.spawn(|| ask(2)));
        for refused in [first.join().unwrap(), second.join().unwrap()] {
            assert!(
                matches!(refused, Err(Error::CyclicProducerDependency)),
                "{refused:?}"
            );
        }
    });
    assert_eq!(home.memo_stats().unwrap().resident, 0);
}

fn retry_after_failure(panics: bool) {
    let calls = Arc::new(AtomicU64::new(0));
    let ran = calls.clone();
    let (home, editor, interlude) = held(move |_, _| {
        if ran.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(37);
        }
        assert!(!panics, "leader only");
        Err(Error::LiveClosed.into())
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
            Ok(refused) => assert!(matches!(refused, Err(Error::LiveClosed)), "{refused:?}"),
        }
        for _ in 0..4 {
            assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), 37);
        }
    });
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let stats = home.memo_stats().unwrap();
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
                return Err(Error::LiveClosed.into());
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
            assert!(matches!(original, Err(Error::ReleaseUnavailable)));
            for _ in 0..2 {
                assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), -1);
            }
        });
        let again = || pin.once::<SeenSize>(doc).unwrap();
        let again = runs::<_, SeenSize, _>(&home, &pin, again);
        assert_eq!(again, (-1, 0), "the new answer is kept");
        let stats = home.memo_stats().unwrap();
        assert_eq!((stats.misses, stats.hits, stats.resident), (2, 2, 1));
        // The same question, but the editor still has access.
        assert_eq!(authorized.once::<SeenSize>(doc).unwrap(), 7);
    }
}

#[test]
fn a_temporary_grant_never_shares_or_saves_a_transient_read() {
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Grant, GrantTarget};

    let interlude = Interlude::default();
    let (hold, first_run) = (interlude.clone(), AtomicBool::new(true));
    // The first run is held on both sides of its read.
    let home = drive_home(move |c, doc| {
        let holds = first_run.swap(false, Ordering::SeqCst);
        if holds {
            hold.pause();
        }
        let size = seen_size(c, doc)?;
        if holds {
            hold.pause();
        }
        Ok(size)
    });
    let (home, editor, reader, (first, second, doc)) = drive_in(home);
    refile(&editor, doc, (first, second));
    let leader = reader.pin().unwrap();
    let follower = reader.pin().unwrap();
    let initial = leader.disclosure_fingerprint().unwrap();
    assert!(!leader.exists(doc).unwrap());
    let id = worth_query_host::grant_named(b"temporary read");
    let target = GrantTarget::Entity(second.id());
    let (tx, rx) = mpsc::channel();
    let mut revoked = None;
    let waited = thread::scope(|s| {
        let ask = || home.save::<SeenSize>(&leader, doc);
        let result = interlude.during_each(2, ask, |at| {
            if at == 0 {
                let (follower, tx) = (&follower, tx.clone());
                s.spawn(move || tx.send(follower.once::<SeenSize>(doc)).unwrap());
                assert_waiting(&rx);
                let rights = Rights::of(&[Ability::Read]);
                let grant = Grant::allow(id, reader.principal(), rights, target);
                home.govern(|tx| tx.grant(&grant)).unwrap();
                assert_ne!(leader.disclosure_fingerprint().unwrap(), initial);
            } else {
                home.govern(|tx| tx.revoke(target, id)).unwrap();
                assert_eq!(leader.disclosure_fingerprint().unwrap(), initial);
                revoked = Some(home.media_counters());
            }
        });
        assert!(
            matches!(result, Err(Error::ReleaseUnavailable)),
            "{result:?}"
        );
        rx.recv_timeout(LIMIT).unwrap().unwrap()
    });
    let writes = home.media_counters().since(&revoked.unwrap()).writes;
    let fresh = reader.pin().unwrap();
    assert!(!fresh.exists(doc).unwrap());
    let resident = fresh.once::<SeenSize>(doc).unwrap();
    let durable = home.save::<SeenSize>(&fresh, doc).unwrap();
    assert_eq!((waited, resident, durable, writes), (-1, -1, -1, 0));
}

#[test]
fn followers_save_an_answer_once_even_when_its_leader_only_asks() {
    let (home, editor, interlude) = held(count_parts);
    let pin = editor.pin().unwrap();
    let before = home.media_counters();
    assert_eq!(
        home.save::<PartCount>(&pin, Count::Constant(18)).unwrap(),
        18
    );
    let writes = home.media_counters().since(&before).writes;
    assert!(writes > 0);
    let before = home.media_counters();
    let (tx, rx) = mpsc::channel();
    let start = Barrier::new(9);
    let ask = || {
        thread::scope(|s| {
            let first = interlude.during(
                || pin.once::<PartCount>(Count::Constant(19)),
                || {
                    for _ in 0..8 {
                        let (home, pin, start, tx) = (&home, &pin, &start, tx.clone());
                        s.spawn(move || {
                            start.wait();
                            tx.send(home.save::<PartCount>(pin, Count::Constant(19)))
                                .unwrap();
                        });
                    }
                    start.wait();
                    assert_waiting(&rx);
                },
            );
            assert_eq!(first.unwrap(), 19);
            for _ in 0..8 {
                assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), 19);
            }
        });
    };
    assert_eq!(runs::<_, PartCount, _>(&home, &pin, ask).1, 1);
    assert_eq!(home.media_counters().since(&before).writes, writes);
}

/// A throw of dice. The seed is part of the question.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "doc.throw")]
pub struct Throw {
    seed: u64,
}

impl WorthQuestion for Throw {}

#[derive(WorthProducer)]
#[worth(producer = "doc.sample", evaluation = fresh, question = Throw, output = u64, require_fresh_occurrence, reads(Doc::SIZE))]
pub struct Sample;

type Payload = InlineBytes<65536>;

/// So many bytes, told apart by a tag.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "doc.page")]
pub struct Page {
    bytes: u32,
    tag: u8,
}

impl WorthQuestion for Page {}

#[derive(WorthProducer)]
#[worth(producer = "doc.render", evaluation = fresh, question = Page, output = Payload, reads(Doc::SIZE))]
pub struct Render;

worth_program! {
    pub struct Reports;
    name: "doc.reports", entities: [Doc], producers: [Sample, Render],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The reports, whose samples are numbered as they are taken.
fn reports(config: HomeConfig) -> (Home<Reports>, PinnedSnapshot<Reports>, Interlude) {
    let interlude = Interlude::default();
    let (hold, taken) = (interlude.clone(), AtomicU64::new(0));
    let home = Home::<Reports>::builder(RamMedia::new(&RamDisk::new()), config)
        .recipe::<Sample>(move |_, _| {
            let number = taken.fetch_add(1, Ordering::SeqCst);
            hold.pause();
            Ok(number)
        })
        .recipe::<Render>(|_, page| {
            let bytes = usize::try_from(page.bytes).unwrap();
            Ok(Payload::new(vec![0x58; bytes])?)
        });
    let home = home.open().unwrap().0;
    let who = principal(&home, "reporter", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    (home, pin, interlude)
}

#[test]
fn fresh_occurrences_all_run_and_record_without_counting_reuse() {
    let (home, pin, interlude) = reports(config());
    let sample = || pin.once::<Sample>(Throw { seed: 5 }).unwrap();
    let first = interlude.during(sample, || {
        // None of these waits for the one that is held.
        let mut others = thread::scope(|s| {
            let others: Vec<_> = (0..8).map(|_| s.spawn(sample)).collect();
            (others.into_iter())
                .map(|other| other.join().unwrap())
                .collect::<Vec<_>>()
        });
        others.sort_unstable();
        assert_eq!(others, (1..=8).collect::<Vec<_>>());
    });
    assert_eq!((first, sample()), (0, 9));
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits), (0, 0));
}

#[test]
fn a_large_encoded_output_survives_repeated_resident_hits() {
    let (home, pin, _) = reports(config());
    let page = Page {
        bytes: 65536,
        tag: 0,
    };
    for _ in 0..33 {
        let hit = pin.once::<Render>(page.clone()).unwrap();
        assert_eq!(hit.as_bytes(), vec![0x58; 65536]);
    }
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (1, 32, 1));
}

mod resident_bytes;
