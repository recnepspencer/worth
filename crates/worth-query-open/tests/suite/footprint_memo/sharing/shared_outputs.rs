use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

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
                revoked = Some(worth_query_ops::OpsHome::new(&home).media_counters());
            }
        });
        assert!(
            matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{result:?}"
        );
        rx.recv_timeout(LIMIT).unwrap().unwrap()
    });
    let writes = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&revoked.unwrap())
        .writes;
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
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    assert_eq!(
        home.save::<PartCount>(&pin, Count::Constant(18)).unwrap(),
        18
    );
    let writes = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before)
        .writes;
    assert!(writes > 0);
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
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
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .writes,
        writes
    );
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
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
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
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!((stats.misses, stats.hits, stats.resident), (1, 32, 1));
}
