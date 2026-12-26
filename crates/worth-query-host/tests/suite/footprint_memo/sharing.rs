use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Barrier};
use std::thread;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BranchAuthorization, InlineBytes, RebacPolicy, WorthProducer,
};
use worth_query_host::{Error, Home, PinnedSnapshot, RamDisk, RamMedia, Reading};

use crate::suite::fixture::{
    config, editor_home, principal, Doc, PartCount, PartsByName, SeenSize, EDITOR, VIEWER,
};
use crate::suite::posture_isolation::{drive, refile};

const LIMIT: Duration = Duration::from_secs(10);

// All followers have crossed the start barrier. Hold the leader long enough
// to catch an independent producer or a premature return.
fn assert_waiting<T>(results: &mpsc::Receiver<T>) {
    assert!(matches!(
        results.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
}

#[test]
fn sixteen_cold_readers_share_one_output_and_count_fifteen_hits() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let calls = AtomicUsize::new(0);
    let start = Barrier::new(16);
    thread::scope(|s| {
        let readers: Vec<_> = (0..16)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    pin.produce::<PartCount>(Reading::whole_tables(b"cold"), |reads| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        let mut total = 0;
                        for _ in 0..100 {
                            total += reads.query(PartsByName)?.rows().len() as u64;
                        }
                        Ok(total + 42)
                    })
                    .unwrap()
                })
            })
            .collect();
        for reader in readers {
            assert_eq!(reader.join().unwrap(), 42);
        }
    });
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (1, 15, 1));
}

#[test]
fn other_inputs_and_other_disclosures_finish_while_a_producer_is_blocked() {
    let (home, editor) = editor_home();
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
    let key = Reading::whole_tables(b"same inputs");
    let (tx, rx) = mpsc::channel();
    let result = thread::scope(|s| {
        alice.produce::<PartCount>(key, |_| {
            s.spawn(|| {
                let other = alice.produce::<PartCount>(Reading::whole_tables(b"other"), |_| Ok(2));
                let private = bob.produce::<PartCount>(key, |_| Ok(3));
                tx.send((other.unwrap(), private.unwrap())).unwrap();
            });
            assert_eq!(rx.recv_timeout(LIMIT).unwrap(), (2, 3));
            Ok(1)
        })
    });
    assert_eq!(result.unwrap(), 1);
    assert_eq!(home.memo_stats().unwrap().resident, 3);
}

#[test]
fn nested_producers_refuse_direct_and_cross_thread_wait_cycles() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let same = Reading::whole_tables(b"self");
    assert!(matches!(
        pin.produce::<PartCount>(same, |c| c.produce::<PartCount, _, _>(same, |_| Ok(1))),
        Err(Error::CyclicProducerDependency)
    ));
    let running = Barrier::new(2);
    let nested = |outer, inner| {
        pin.produce::<PartCount>(Reading::whole_tables(outer), |c| {
            running.wait();
            c.produce::<PartCount, _, _>(Reading::whole_tables(inner), |_| Ok(10))
        })
    };
    thread::scope(|s| {
        let a = s.spawn(|| nested(b"a", b"b"));
        let b = s.spawn(|| nested(b"b", b"a"));
        let results = (a.join().unwrap(), b.join().unwrap());
        assert!(matches!(
            results,
            (Ok(10), Err(Error::CyclicProducerDependency))
                | (Err(Error::CyclicProducerDependency), Ok(10))
        ));
    });
}

fn retry_after_failure(panics: bool) {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let key = Reading::for_rows(b"retry", &[]);
    let start = Barrier::new(5);
    let calls = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                start.wait();
                let result = pin.produce::<PartCount>(key, |_| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(37)
                });
                tx.send(result).unwrap();
            });
        }
        let leader = catch_unwind(AssertUnwindSafe(|| {
            pin.produce::<PartCount>(key, |reads| {
                start.wait();
                assert_waiting(&rx);
                if panics {
                    panic!("leader only");
                }
                reads.query(PartsByName)?;
                Ok(0)
            })
        }));
        if panics {
            assert_eq!(
                leader.unwrap_err().downcast_ref::<&str>(),
                Some(&"leader only")
            );
        } else {
            assert!(matches!(
                leader.unwrap(),
                Err(Error::OutsideFootprint { .. })
            ));
        }
        for _ in 0..4 {
            assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), 37);
        }
    });
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (2, 3, 1));
}

#[test]
fn a_leaders_footprint_error_is_private_and_followers_retry() {
    retry_after_failure(false);
}

#[test]
fn a_panicking_leader_releases_followers_without_poisoning_the_store() {
    retry_after_failure(true);
}

#[test]
fn revoked_during_production_neither_publishes_nor_shares_the_old_answer() {
    for abort in [false, true] {
        let (home, editor, reader, (first, second, doc)) = drive();
        let pin = reader.pin().unwrap();
        let authorized = editor.pin().unwrap();
        let rows = [doc.id()];
        let key = Reading::for_rows(b"size", &rows);
        let start = Barrier::new(3);
        let (tx, rx) = mpsc::channel();
        thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    start.wait();
                    let size =
                        pin.produce::<SeenSize>(key, |r| Ok(r.get(doc)?.map_or(-1, |d| d.size)));
                    tx.send(size).unwrap();
                });
            }
            let original = pin.produce::<SeenSize>(key, |reads| {
                let size = reads.row(doc)?.size;
                start.wait();
                assert_waiting(&rx);
                refile(&editor, doc, (first, second));
                if abort {
                    return Err(Error::LiveClosed);
                }
                Ok(size)
            });
            // Revocation fences both the value and the producer's error.
            assert!(matches!(original, Err(Error::ReleaseUnavailable)));
            for _ in 0..2 {
                assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), -1);
            }
        });
        assert_eq!(
            pin.produce::<SeenSize>(key, |_| panic!("new reading missing"))
                .unwrap(),
            -1
        );
        let stats = home.memo_stats().unwrap();
        assert_eq!((stats.misses, stats.hits, stats.resident), (2, 2, 1));
        // Same recipe and row, but the editor still has access.
        let answer = authorized.produce::<SeenSize>(key, |r| Ok(r.row(doc)?.size));
        assert_eq!(answer.unwrap(), 7);
    }
}

#[test]
fn temporary_grant_never_shares_or_persists_a_transient_read() {
    use worth_query_host::{Ability, Grant, GrantTarget, Rights};

    let (home, editor, reader, (first, second, doc)) = drive();
    refile(&editor, doc, (first, second));
    let leader = reader.pin().unwrap();
    let follower = reader.pin().unwrap();
    let initial = leader.disclosure_fingerprint().unwrap();
    assert!(!leader.exists(doc).unwrap());
    let rows = [doc.id()];
    let key = Reading::for_rows(b"size", &rows);
    let start = Barrier::new(2);
    let (tx, rx) = mpsc::channel();
    let mut revoked = None;
    let waited = thread::scope(|s| {
        s.spawn(|| {
            start.wait();
            let size =
                follower.produce::<SeenSize>(key, |r| Ok(r.get(doc)?.map_or(-1, |d| d.size)));
            tx.send(size).unwrap();
        });
        // Observe the temporary grant outside the guarded producer thread.
        let posture = || s.spawn(|| leader.disclosure_fingerprint()).join().unwrap();
        let result = home.produce_persisted::<SeenSize>(&leader, key, |reads| {
            start.wait();
            assert_waiting(&rx);
            let governance = home.governance();
            let id = governance.grant_id(b"temporary read");
            let target = GrantTarget::Entity(second.id());
            let rights = Rights::of(&[Ability::Read]);
            governance.grant(&Grant::allow(id, reader.principal(), rights, target))?;
            assert_ne!(posture()?, initial);
            let size = reads.row(doc)?.size;
            governance.revoke(target, id)?;
            assert_eq!(posture()?, initial);
            revoked = Some(home.media_counters());
            Ok(size)
        });
        assert!(matches!(
            result,
            Err(worth_query_host::Error::ReleaseUnavailable)
        ));
        rx.recv_timeout(LIMIT).unwrap().unwrap()
    });
    let writes = home.media_counters().since(&revoked.unwrap()).writes;
    let fresh = reader.pin().unwrap();
    assert!(!fresh.exists(doc).unwrap());
    let resident = fresh.produce::<SeenSize>(key, |r| Ok(r.get(doc)?.map_or(-1, |d| d.size)));
    let durable =
        home.produce_persisted::<SeenSize>(&fresh, key, |r| Ok(r.get(doc)?.map_or(-1, |d| d.size)));
    assert_eq!(
        (waited, resident.unwrap(), durable.unwrap(), writes),
        (-1, -1, -1, 0)
    );
}

#[test]
fn persisted_followers_save_once_even_when_the_leader_is_read_only() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let before = home.media_counters();
    let one = home.produce_persisted::<PartCount>(&pin, Reading::whole_tables(b"one"), |_| Ok(19));
    assert_eq!(one.unwrap(), 19);
    let writes = home.media_counters().since(&before).writes;
    assert!(writes > 0);
    let before = home.media_counters();
    let start = Barrier::new(9);
    let key = Reading::whole_tables(b"two");
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                start.wait();
                let result =
                    home.produce_persisted::<PartCount>(&pin, key, |_| panic!("duplicate"));
                tx.send(result).unwrap();
            });
        }
        let first = pin.produce::<PartCount>(key, |_| {
            start.wait();
            assert_waiting(&rx);
            Ok(19)
        });
        assert_eq!(first.unwrap(), 19);
        for _ in 0..8 {
            assert_eq!(rx.recv_timeout(LIMIT).unwrap().unwrap(), 19);
        }
    });
    assert_eq!(home.media_counters().since(&before).writes, writes);
}

#[derive(WorthProducer)]
#[worth(producer = "doc.sample", evaluation = fresh, output = u64, reads(Doc),
        reproducibility = seeded, require_fresh_occurrence)]
pub struct Sample;

type Payload = InlineBytes<65536>;

#[derive(WorthProducer)]
#[worth(producer = "doc.render", evaluation = fresh, output = Payload, reads(Doc))]
pub struct Render;

worth_program! {
    pub struct Reports;
    name: "doc.reports", entities: [Doc], producers: [Sample, Render],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn reports() -> (Home<Reports>, PinnedSnapshot<Reports>) {
    let home = Home::<Reports>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let pin = home
        .session(principal(&home, "reporter", EDITOR))
        .unwrap()
        .pin()
        .unwrap();
    (home, pin)
}

#[test]
fn fresh_occurrences_all_run_and_record_without_counting_reuse() {
    let (home, pin) = reports();
    let key = Reading::whole_tables(b"sample").seed(5);
    let start = Barrier::new(9);
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        for id in 0..8 {
            let (pin, start, tx) = (&pin, &start, &tx);
            s.spawn(move || {
                start.wait();
                assert_eq!(pin.produce::<Sample>(key, |_| Ok(id)).unwrap(), id);
                tx.send(()).unwrap();
            });
        }
        let first = pin.produce::<Sample>(key, |_| {
            start.wait();
            for _ in 0..8 {
                rx.recv_timeout(LIMIT).unwrap();
            }
            Ok(8)
        });
        assert_eq!(first.unwrap(), 8);
    });
    assert_eq!(pin.produce::<Sample>(key, |_| Ok(99)).unwrap(), 99);
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (0, 0, 1));
}

#[test]
fn a_large_encoded_output_survives_repeated_resident_hits() {
    let (home, pin) = reports();
    let key = Reading::whole_tables(b"render");
    let bytes = vec![0x58; 65536];
    let first = pin
        .produce::<Render>(key, |_| Ok(Payload::new(bytes.clone())?))
        .unwrap();
    assert_eq!(first.as_bytes(), bytes);
    for _ in 0..32 {
        let hit = pin
            .produce::<Render>(key, |_| panic!("recomputed"))
            .unwrap();
        assert_eq!(hit.as_bytes(), bytes);
    }
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (1, 32, 1));
}

#[test]
fn unrelated_commits_do_not_run_the_producer() {
    let (home, editor) = super::editor_home();
    let ids = super::parts(&editor, 2);
    let read = || super::readings(&home, &editor.pin().unwrap(), &ids[..1]);
    assert_eq!(read(), [(0, super::Memo::Produced)]);
    let diagnostics = home.diagnostics();
    for x in 2..=4 {
        editor
            .act::<super::Edit, _>(super::Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[1], super::Part::X, x)
            })
            .and_then(super::Acted::executed)
            .unwrap();
        let before = diagnostics.reading_stats();
        assert_eq!(read(), [(0, super::Memo::Reused)]);
        assert_eq!(diagnostics.reading_stats().compared - before.compared, 1);
    }
}
