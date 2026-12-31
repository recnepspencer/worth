use super::*;

#[test]
fn a_leader_that_panics_while_saving_frees_the_slot_and_its_waiters() {
    let (disk, ids) = outdated(1);
    let armed = Arc::new(AtomicBool::new(false));
    let strike = armed.clone();
    // The writer's look at the row standing in the slot is the next read.
    let (media, _) = ParkedReads::of(&disk, move |_, _| {
        assert!(!strike.swap(false, Ordering::SeqCst), "the media is gone");
        false
    });
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = watched(media, config(), move |_| hold.pause());
    let weaver = session(&home);
    let pin = weaver.pin().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::scope(|s| {
        let lead = || catch_unwind(AssertUnwindSafe(|| persist(&home, &pin, ids[0])));
        let leader = interlude.during(lead, || {
            s.spawn(|| tx.send(home.save::<Cloth>(&pin, Weft::Thread(ids[0]))));
            let early = rx.recv_timeout(Duration::from_millis(100));
            assert!(early.is_err(), "the other reader waits for this one");
            armed.store(true, Ordering::SeqCst);
        });
        assert!(leader.is_err() && !armed.load(Ordering::SeqCst));
        let waited = rx.recv_timeout(PATIENCE).unwrap();
        assert_eq!(waited.unwrap(), cloth(100));
    });
    assert_eq!(persist(&home, &pin, ids[0]), (cloth(100), false));
    drop((pin, weaver));
    assert_eq!(reopened(&disk, home, &ids), [(cloth(100), false)]);
}

#[test]
fn batches_that_name_two_slots_in_opposite_orders_write_each_once_and_both_finish() {
    let (disk, ids) = outdated(2);
    let crossing = Arc::new(Crossing::default());
    let writers = crossing.clone();
    let (media, _) = ParkedReads::of(&disk, move |_, _| {
        writers.meet();
        false
    });
    let (computed, both) = (Arc::new(Barrier::new(2)), crossing.clone());
    let home = watched(media, config(), move |moment| {
        if matches!(moment, Moment::Given(2)) {
            computed.wait();
            both.armed.store(true, Ordering::SeqCst);
        }
    });
    let weaver = session(&home);
    let pin = weaver.pin().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    // A parent saves what it was given with itself, as one batch.
    let batch = |label: u8, order: [Id; 2]| {
        let of = order.map(Weft::Thread).to_vec();
        taken(home.persist::<Bale>(&pin, &Baling { of, label }).unwrap())
    };
    thread::scope(|s| {
        let one = s.spawn(|| batch(1, [ids[0], ids[1]]));
        let two = s.spawn(|| batch(2, [ids[1], ids[0]]));
        assert_eq!(one.join().unwrap().as_bytes(), [1]);
        assert_eq!(two.join().unwrap().as_bytes(), [2]);
    });
    // The first keeps every slot it claimed until its batch is written.
    assert_eq!(crossing.reading.lock().unwrap().len(), 1);
    let written = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before)
        .write_bytes;
    let cloths = 2 * BYTES as u64;
    assert!(
        (cloths..cloths + BYTES as u64).contains(&written),
        "{written} bytes for two slots written once"
    );
    drop((pin, weaver));
    let standing = [(cloth(100), false), (cloth(101), false)];
    assert_eq!(reopened(&disk, home, &ids), standing);
}

#[test]
fn a_single_staging_slot_is_shared_with_saves_and_released_on_unwind() {
    use std::num::NonZeroUsize;
    use worth_query_open::MemoBudget;
    let config = config().memo_budget(MemoBudget::entries(NonZeroUsize::MIN));
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = watched(RamMedia::new(&RamDisk::new()), config, move |moment| {
        if let Moment::Given(given) = moment {
            hold.pause();
            assert!(given < 2, "abandon both children");
        }
    });
    let weaver = session(&home);
    let id = spin(&weaver, vec![SpinOp::InsertThreads { sizes: vec![1] }])[0];
    let pin = weaver.pin().unwrap();
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
    };
    let both = bale(vec![Weft::Thread(id), Weft::over([], 1)]);
    let baled = || catch_unwind(AssertUnwindSafe(|| home.persist::<Bale>(&pin, &both)));
    let result = interlude.during_each(2, baled, |given| {
        // The first gives the slot up to the second, but is still to be saved.
        let held = (given + 1) * BYTES..(given + 2) * BYTES;
        assert!(held.contains(&stats().answer_bytes));
        assert_eq!((stats().nodes, stats().staged), (0, 1));
    });
    let reason = result.unwrap_err();
    assert_eq!(
        reason.downcast_ref::<&str>(),
        Some(&"abandon both children")
    );
    assert_eq!(
        (stats().nodes, stats().staged, stats().read_units),
        (0, 0, 0)
    );
    assert_eq!(stats().answer_bytes, 0);
    assert_eq!(persist(&home, &pin, id), (cloth(1), true));
    assert_eq!(stats().nodes, 1);
    assert!((BYTES..2 * BYTES).contains(&stats().answer_bytes));
}

#[test]
fn gesture_adoption_budgets_each_answer_with_what_it_was_given() {
    let limit = BYTES + 1024;
    let budget = worth_query_open::MemoBudget::default().resident_bytes(limit);
    let home = watched(
        RamMedia::new(&RamDisk::new()),
        config().memo_budget(budget),
        |_| (),
    );
    let weaver = session(&home);
    let drag = weaver.begin_gesture().unwrap();
    let pin = drag.pin().unwrap();
    for size in 0..4 {
        home.save::<Cloth>(&pin, Weft::Sized(size)).unwrap();
    }
    let large = Weft::Wide(u32::try_from(2 * BYTES).unwrap());
    let wide = home.save::<Cloth>(&pin, large.clone()).unwrap();
    // The gesture really persisted this spill despite refusing it residency.
    assert_eq!(seen(&home, &pin, &large), (wide.clone(), false));

    let pair = Weft::over([Weft::Sized(0)], 5);
    assert_eq!(persist_weft(&home, &pin, pair.clone()), (cloth(5), true));
    drop(pin);
    drag.adopt(None).unwrap();
    let stats = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(stats.staged, 0);
    assert!(stats.answer_bytes <= limit);
    let pin = weaver.pin().unwrap();
    for size in 0..4 {
        assert_eq!(seen(&home, &pin, &Weft::Sized(size)), (cloth(size), false));
    }
    // It exceeded the budget on its own.
    assert_eq!(seen(&home, &pin, &large), (wide, true));
    assert_eq!(seen(&home, &pin, &pair).0, cloth(5));
}

#[test]
fn gesture_adoption_respects_another_readings_staged_bytes() {
    let budget = worth_query_open::MemoBudget::default().resident_bytes(BYTES + 1024);
    let (home, interlude) = held(&RamDisk::new(), config().memo_budget(budget));
    let weaver = session(&home);
    let drag = weaver.begin_gesture().unwrap();
    let offer = Weft::Sized(1);
    home.save::<Cloth>(&drag.pin().unwrap(), offer.clone())
        .unwrap();
    let pin = weaver.pin().unwrap();
    let baled = || home.persist::<Bale>(&pin, &bale(vec![Weft::Sized(2)]));
    let answer = interlude.during(baled, || {
        let before = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats();
        assert_eq!(before.staged, 1);
        assert!(before.answer_bytes >= BYTES);
        drag.adopt(None).unwrap();
        let after = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats();
        assert_eq!(after.staged, 1);
        assert_eq!(after.answer_bytes, before.answer_bytes);
        assert_eq!(after.not_admitted, before.not_admitted + 1);
    });
    answer.unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .staged,
        0
    );
    assert!(seen(&home, &weaver.pin().unwrap(), &offer).1);
}
