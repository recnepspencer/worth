//! A durable slot has one writer at a time, and a row it no longer needs to
//! write is left alone: readers of one reading save it once, an older pin
//! never replaces a newer row, batches that share slots never wait on each
//! other, and a writer that is gone holds up nobody.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{
    Acted, Confined, Demanded, Error, Home, InlineBytes, Media, PinnedSnapshot, RamDisk, RamMedia,
    Reading, Run, Session,
};

use crate::suite::fixture::{config, principal, ParkedReads, TurnedDown, OWNER};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "loom.thread")]
pub struct Thread {
    pub size: i64,
}

#[derive(WorthAction)]
#[worth(action = "loom.spin", writes(Thread))]
pub struct Spin {}

/// Long enough that its output spills, so a slot that holds one is read
/// from the media.
#[derive(WorthProducer)]
#[worth(producer = "loom.cloth", evaluation = fresh, output = InlineBytes, reads(Thread::SIZE))]
pub struct Cloth;

/// Cloth that may be declined, so it releases its children with itself.
#[derive(WorthProducer)]
#[worth(producer = "loom.bale", evaluation = fresh, output = InlineBytes, refusal = TurnedDown, reads(Thread::SIZE))]
pub struct Bale;

worth_program! {
    pub struct Loom;
    name: "loom.floor", entities: [Thread], actions: [Spin], producers: [Cloth, Bale],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Id = EntityRef<Thread>;

const BYTES: usize = 20 << 10;

fn open(media: impl Media + 'static) -> Home<Loom> {
    Home::<Loom>::open(media, config()).unwrap().0
}

fn session(home: &Home<Loom>) -> Session<Loom> {
    home.session(principal(home, "weaver", OWNER)).unwrap()
}

fn spin<T>(
    session: &Session<Loom>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, Loom, Spin>) -> Result<T, Error>,
) -> T {
    let done = session.act::<Spin, _>(Run::Fresh, session.principal(), None, write);
    done.and_then(Acted::executed).unwrap().0
}

fn cloth(size: i64) -> InlineBytes {
    let bytes: Vec<u8> = size.to_le_bytes().into_iter().cycle().take(BYTES).collect();
    InlineBytes::try_new(bytes).unwrap()
}

fn weave(reads: &Confined<'_, Loom>, id: Id) -> Result<InlineBytes, Error> {
    Ok(cloth(reads.row(id)?.size))
}

/// Persists the cloth of `id` on `pin`; the answer and whether it ran.
fn persist(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, id: Id) -> (InlineBytes, bool) {
    let mut ran = false;
    let rows = [id.id()];
    let answer = home.save::<Cloth>(pin, Reading::for_rows(b"cloth", &rows), |r, _| {
        ran = true;
        Ok(weave(r, id)?)
    });
    (answer.unwrap(), ran)
}

/// What the head answers for each of `ids` once nothing is resident.
fn reopened(disk: &RamDisk, home: Home<Loom>, ids: &[Id]) -> Vec<(InlineBytes, bool)> {
    drop(home);
    let home = open(RamMedia::new(disk));
    let pin = session(&home).pin().unwrap();
    ids.iter().map(|id| persist(&home, &pin, *id)).collect()
}

/// A disk whose slots each hold the cloth of a size its thread has left.
fn outdated(count: i64) -> (RamDisk, Vec<Id>) {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let weaver = session(&home);
    let ids = spin(&weaver, |w| {
        (0..count)
            .map(|size| w.insert(Thread { size }))
            .collect::<Result<Vec<_>, _>>()
    });
    let pin = weaver.pin().unwrap();
    for id in &ids {
        persist(&home, &pin, *id);
    }
    spin(&weaver, |w| {
        ids.iter()
            .zip(100..)
            .try_for_each(|(id, size)| w.set(*id, Thread::SIZE, size))
    });
    drop((pin, weaver));
    home.close().unwrap();
    (disk, ids)
}

#[test]
fn sixteen_readers_of_one_new_reading_write_its_slot_once() {
    let home = open(RamMedia::new(&RamDisk::new()));
    let weaver = session(&home);
    let ids = spin(&weaver, |w| {
        Ok([w.insert(Thread { size: 1 })?, w.insert(Thread { size: 2 })?])
    });
    let pin = weaver.pin().unwrap();
    let before = home.media_counters();
    persist(&home, &pin, ids[0]);
    let one = home.media_counters().since(&before).writes;
    assert!(one > 0);

    let before = home.media_counters();
    let (start, runs) = (Barrier::new(16), AtomicUsize::new(0));
    thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(|| {
                start.wait();
                let (answer, ran) = persist(&home, &pin, ids[1]);
                assert_eq!(answer, cloth(2));
                runs.fetch_add(usize::from(ran), Ordering::Relaxed);
            });
        }
    });
    assert_eq!(runs.into_inner(), 1);
    assert_eq!(home.media_counters().since(&before).writes, one);
}

#[test]
fn a_reader_at_an_older_pin_leaves_the_newer_row_in_the_slot() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    let older = weaver.pin().unwrap();
    let rows = [id.id()];
    let reading = Reading::for_rows(b"cloth", &rows);
    // The old child finishes computing before the new pin demands the
    // same recipe. Its typed parent still holds the unpublished save.
    let answer = home.persist::<Bale>(&older, Reading::for_rows(b"outer", &[]), |reads, _| {
        let old = reads.produce::<Cloth>(reading, |child, _| Ok(weave(child, id)?));
        let old = old.map_err(Demanded::widen)?;
        // The slot was empty when this reader looked. It fills meanwhile.
        spin(&weaver, |w| w.set(id, Thread::SIZE, 2));
        let newer = weaver.pin()?;
        let saved = thread::scope(|s| s.spawn(|| persist(&home, &newer, id)).join());
        assert_eq!(saved.unwrap(), (cloth(2), true));
        Ok(old)
    });
    assert_eq!(answer.unwrap(), cloth(1));
    drop((older, weaver));
    assert_eq!(reopened(&disk, home, &[id]), [(cloth(2), false)]);
}

#[test]
fn a_reader_of_undone_work_leaves_the_row_of_the_history_that_replaced_it() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    spin(&weaver, |w| w.set(id, Thread::SIZE, 2));
    let undone = weaver.pin().unwrap();
    let rows = [id.id()];
    let reading = Reading::for_rows(b"cloth", &rows);
    // The old child finishes computing before the new pin demands the
    // same recipe. Its typed parent still holds the unpublished save.
    let answer = home.persist::<Bale>(&undone, Reading::for_rows(b"outer", &[]), |reads, _| {
        let old = reads.produce::<Cloth>(reading, |child, _| Ok(weave(child, id)?));
        let old = old.map_err(Demanded::widen)?;
        weaver.history().undo(&weaver.branch_head()?)?;
        spin(&weaver, |w| w.set(id, Thread::SIZE, 3));
        let head = weaver.pin()?;
        let saved = thread::scope(|s| s.spawn(|| persist(&home, &head, id)).join());
        assert_eq!(saved.unwrap(), (cloth(3), true));
        Ok(old)
    });
    assert_eq!(answer.unwrap(), cloth(2));
    drop((undone, weaver));
    assert_eq!(reopened(&disk, home, &[id]), [(cloth(3), false)]);
}

#[test]
fn a_row_of_undone_work_gives_way_to_the_head() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    spin(&weaver, |w| w.set(id, Thread::SIZE, 2));
    persist(&home, &weaver.pin().unwrap(), id);
    weaver
        .history()
        .undo(&weaver.branch_head().unwrap())
        .unwrap();
    let head = persist(&home, &weaver.pin().unwrap(), id);
    assert_eq!(head, (cloth(1), true));
    drop(weaver);
    assert_eq!(reopened(&disk, home, &[id]), [(cloth(1), false)]);
}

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
    let home = open(media);
    let weaver = session(&home);
    let pin = weaver.pin().unwrap();
    let rows = [ids[0].id()];
    let reading = Reading::for_rows(b"cloth", &rows);
    let (start, (tx, rx)) = (Barrier::new(2), mpsc::channel());
    thread::scope(|s| {
        s.spawn(|| {
            start.wait();
            tx.send(persist(&home, &pin, ids[0])).unwrap();
        });
        let leader = catch_unwind(AssertUnwindSafe(|| {
            home.save::<Cloth>(&pin, reading, |reads, _| {
                start.wait();
                let early = rx.recv_timeout(Duration::from_millis(100));
                assert!(early.is_err(), "the other reader waits for this one");
                let woven = weave(reads, ids[0]);
                armed.store(true, Ordering::SeqCst);
                Ok(woven?)
            })
        }));
        assert!(leader.is_err() && !armed.load(Ordering::SeqCst));
        assert_eq!(rx.recv_timeout(PATIENCE).unwrap(), (cloth(100), true));
    });
    assert_eq!(persist(&home, &pin, ids[0]), (cloth(100), false));
    drop((pin, weaver));
    assert_eq!(reopened(&disk, home, &ids), [(cloth(100), false)]);
}

/// Holds a writer at every slot it reads until the other one reads a slot
/// too, or for long enough to show that it cannot.
#[derive(Default)]
struct Crossing {
    armed: AtomicBool,
    reading: Mutex<Vec<thread::ThreadId>>,
    came: Condvar,
}

impl Crossing {
    fn meet(&self) {
        let mut reading = self.reading.lock().unwrap();
        let me = thread::current().id();
        if !self.armed.load(Ordering::SeqCst) {
            return;
        }
        if !reading.contains(&me) {
            reading.push(me);
        }
        self.came.notify_all();
        let alone = |reading: &mut Vec<_>| reading.len() < 2;
        let patience = Duration::from_millis(200);
        drop(
            self.came
                .wait_timeout_while(reading, patience, alone)
                .unwrap(),
        );
    }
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
    let home = open(media);
    let weaver = session(&home);
    let pin = weaver.pin().unwrap();
    let computed = Barrier::new(2);
    let before = home.media_counters();
    // A typed parent releases its children with itself, as one batch.
    let batch = |name: &[u8], order: [Id; 2]| {
        home.persist::<Bale>(&pin, Reading::for_rows(name, &[]), |reads, _| {
            for id in order {
                let rows = [id.id()];
                let child = Reading::for_rows(b"cloth", &rows);
                let woven = reads.produce::<Cloth>(child, |r, _| Ok(weave(r, id)?));
                woven.map_err(Demanded::widen)?;
            }
            computed.wait();
            crossing.armed.store(true, Ordering::SeqCst);
            Ok(InlineBytes::try_new(name.to_vec())?)
        })
        .map(|answer| answer.as_bytes().to_vec())
    };
    thread::scope(|s| {
        let one = s.spawn(|| batch(b"one", [ids[0], ids[1]]));
        let two = s.spawn(|| batch(b"two", [ids[1], ids[0]]));
        assert_eq!(one.join().unwrap().unwrap(), b"one");
        assert_eq!(two.join().unwrap().unwrap(), b"two");
    });
    // The first keeps every slot it claimed until its batch is written.
    assert_eq!(crossing.reading.lock().unwrap().len(), 1);
    let written = home.media_counters().since(&before).write_bytes;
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
    use worth_query_host::MemoBudget;
    let config = config().memo_budget(MemoBudget::entries(NonZeroUsize::MIN));
    let home = Home::<Loom>::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0;
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    let pin = weaver.pin().unwrap();
    let stats = || home.diagnostics().reading_stats();
    let result = catch_unwind(AssertUnwindSafe(|| {
        home.persist::<Bale>(&pin, Reading::for_rows(b"parent", &[]), |parent, _| {
            for key in [b"child-a", b"child-b"] {
                let rows = [id.id()];
                let child = Reading::for_rows(key, &rows);
                let woven = parent.produce::<Cloth>(child, |child, _| Ok(weave(child, id)?));
                woven.map_err(Demanded::widen)?;
                assert!((BYTES..2 * BYTES).contains(&stats().answer_bytes));
                assert_eq!(
                    (stats().nodes, stats().staged, stats().read_units),
                    // One staged child, the parent's deduplicated read and
                    // what it holds to find that child again. The other
                    // found no room, so the parent will not be saved.
                    (0, 1, 4)
                );
            }
            assert_eq!(stats().not_admitted, 1);
            panic!("abandon both children");
        })
    }));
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
fn gesture_adoption_budgets_each_demand_tree_independently() {
    let limit = BYTES + 1024;
    let budget = worth_query_host::MemoBudget::default().resident_bytes(limit);
    let disk = RamDisk::new();
    let home = Home::<Loom>::open(RamMedia::new(&disk), config().memo_budget(budget))
        .unwrap()
        .0;
    let weaver = session(&home);
    let drag = weaver.begin_gesture().unwrap();
    let pin = drag.pin().unwrap();
    for key in 0..4u8 {
        home.save::<Cloth>(&pin, Reading::for_rows(&[key], &[]), |_, _| {
            Ok(cloth(key.into()))
        })
        .unwrap();
    }
    let large = Reading::for_rows(b"large", &[]);
    let wide = || InlineBytes::try_new(vec![7; 2 * BYTES]).unwrap();
    home.save::<Cloth>(&pin, large, |_, _| Ok(wide())).unwrap();
    // The gesture really persisted this spill despite refusing it residency.
    assert_eq!(
        pin.ask_once::<Cloth>(large, |_, _| panic!("missing spill"))
            .unwrap(),
        wide()
    );

    let pair = Reading::for_rows(b"pair", &[]);
    home.save::<Cloth>(&pin, pair, |reads, _| {
        reads.produce::<Cloth>(Reading::for_rows(&[0], &[]), |_, _| panic!("missing child"))?;
        Ok(cloth(5))
    })
    .unwrap();
    drop(pin);
    drag.adopt().unwrap();
    let stats = home.diagnostics().reading_stats();
    assert_eq!(stats.staged, 0);
    assert!(stats.answer_bytes <= limit);
    let pin = weaver.pin().unwrap();
    for key in 0..4u8 {
        let answer = pin
            .ask_once::<Cloth>(Reading::for_rows(&[key], &[]), |_, _| panic!("lost {key}"))
            .unwrap();
        assert_eq!(answer, cloth(key.into()));
    }
    // Each exceeded the budget on its own, either directly or with its child.
    for (reading, expected) in [(large, wide()), (pair, cloth(5))] {
        let mut ran = false;
        let actual = pin
            .ask_once::<Cloth>(reading, |_, _| {
                ran = true;
                Ok(expected.clone())
            })
            .unwrap();
        assert!(ran, "oversized reading carried: {reading:?}");
        assert_eq!(actual, expected);
    }
}

#[test]
fn gesture_adoption_respects_another_readings_staged_bytes() {
    let budget = worth_query_host::MemoBudget::default().resident_bytes(BYTES + 1024);
    let home = Home::<Loom>::open(RamMedia::new(&RamDisk::new()), config().memo_budget(budget))
        .unwrap()
        .0;
    let weaver = session(&home);
    let drag = weaver.begin_gesture().unwrap();
    let offer = Reading::for_rows(b"offer", &[]);
    home.save::<Cloth>(&drag.pin().unwrap(), offer, |_, _| Ok(cloth(1)))
        .unwrap();
    let pin = weaver.pin().unwrap();
    home.persist::<Bale>(&pin, Reading::for_rows(b"loom", &[]), |parent, _| {
        let held = Reading::for_rows(b"held", &[]);
        let held = parent.produce::<Cloth>(held, |_, _| Ok(cloth(2)));
        held.map_err(Demanded::widen)?;
        let before = home.diagnostics().reading_stats();
        assert_eq!(before.staged, 1);
        assert!(before.answer_bytes >= BYTES);
        thread::scope(|scope| scope.spawn(move || drag.adopt()).join().unwrap().unwrap());
        let after = home.diagnostics().reading_stats();
        assert_eq!(after.staged, 1);
        assert_eq!(after.answer_bytes, before.answer_bytes);
        assert_eq!(after.not_admitted, before.not_admitted + 1);
        Ok(cloth(3))
    })
    .unwrap();
    assert_eq!(home.diagnostics().reading_stats().staged, 0);
    let mut ran = false;
    weaver
        .pin()
        .unwrap()
        .ask_once::<Cloth>(offer, |_, _| {
            ran = true;
            Ok(cloth(1))
        })
        .unwrap();
    assert!(ran);
}

mod memory;
mod reopen;
