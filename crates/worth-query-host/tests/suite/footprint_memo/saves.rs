//! A durable slot has one writer at a time, and a row it no longer needs to
//! write is left alone: readers of one reading save it once, an older pin
//! never replaces a newer row, batches that share slots never wait on each
//! other, and a writer that is gone holds up nobody.

use crate::suite::one_job::{runs, taken, AskOnce, SaveOnce};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Barrier, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue,
    WorthProducer, WorthQuestion, WorthSchema,
};
use worth_query_host::{
    Acted, Error, Home, HomeConfig, InlineBytes, Media, PinnedSnapshot, RamDisk, RamMedia, Run,
    Session,
};

use crate::suite::fixture::{
    answered, config, packed, principal, unpacked, Interlude, ParkedReads, TurnedDown, OWNER,
};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "loom.thread")]
pub struct Thread {
    pub size: i64,
}

#[derive(WorthAction)]
#[worth(action = "loom.spin", writes(Thread))]
pub struct Spin {}

/// What a cloth is woven of.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "loom.weft")]
#[repr(u8)]
pub enum Weft {
    /// The size of this thread.
    Thread(Id) = 1,
    /// This size, whatever is stored.
    Sized(i64) = 2,
    /// This many bytes.
    Wide(u32) = 3,
    /// What each of these packed wefts is made of, then this size.
    Over(Vec<InlineBytes>, i64) = 4,
}

impl Weft {
    fn over(under: impl IntoIterator<Item = Weft>, size: i64) -> Self {
        Self::Over(under.into_iter().map(|weft| packed(&weft)).collect(), size)
    }
}

impl WorthQuestion for Weft {}

/// Cloths to bring together, in order.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "loom.baling")]
pub struct Baling {
    pub of: Vec<Weft>,
    pub label: u8,
}

impl WorthQuestion for Baling {}

/// Long enough that its output spills, so a slot that holds one is read
/// from the media.
#[derive(WorthProducer)]
#[worth(producer = "loom.cloth", evaluation = fresh, question = Weft, output = InlineBytes, reads(Thread::SIZE), uses(Cloth))]
pub struct Cloth;

/// The first cloth of a bale, or its label where there are more. It may
/// decline.
#[derive(WorthProducer)]
#[worth(producer = "loom.bale", evaluation = fresh, question = Baling, output = InlineBytes, refusal = TurnedDown, reads(Thread::SIZE), uses(Cloth))]
pub struct Bale;

worth_program! {
    pub struct Loom;
    name: "loom.floor", entities: [Thread], actions: [Spin], producers: [Cloth, Bale],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub type Id = EntityRef<Thread>;

const BYTES: usize = 20 << 10;

/// Where a running recipe stands.
enum Moment {
    /// It read all that this cloth is woven of.
    Wove,
    /// A bale was given this many of its cloths.
    Given(usize),
}

fn open(media: impl Media + 'static) -> Home<Loom> {
    watched(media, config(), |_| ())
}

fn watched(
    media: impl Media + 'static,
    config: HomeConfig,
    during: impl Fn(Moment) + Clone + Send + Sync + 'static,
) -> Home<Loom> {
    let wove = during.clone();
    let home = Home::<Loom>::builder(media, config).recipe::<Cloth>(move |reads, weft| {
        let woven = match weft {
            Weft::Thread(id) => cloth(reads.row(*id)?.size),
            Weft::Sized(size) => cloth(*size),
            Weft::Wide(bytes) => InlineBytes::try_new(vec![7; usize::try_from(*bytes).unwrap()])?,
            Weft::Over(under, size) => {
                for weft in under {
                    answered(reads.ask::<Cloth>(&unpacked(weft))?);
                }
                cloth(*size)
            }
        };
        wove(Moment::Wove);
        Ok(woven)
    });
    let home = home.recipe::<Bale>(move |reads, baling| {
        let mut cloths = Vec::new();
        for weft in &baling.of {
            cloths.push(answered(reads.ask::<Cloth>(weft)?));
            during(Moment::Given(cloths.len()));
        }
        Ok(match <[_; 1]>::try_from(cloths) {
            Ok([only]) => only,
            Err(_) => InlineBytes::try_new(vec![baling.label])?,
        })
    });
    home.open().unwrap().0
}

/// The loom, holding a bale each time it was given a cloth.
fn held(disk: &RamDisk, config: HomeConfig) -> (Home<Loom>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = watched(RamMedia::new(disk), config, move |moment| {
        if matches!(moment, Moment::Given(_)) {
            hold.pause();
        }
    });
    (home, interlude)
}

fn bale(of: Vec<Weft>) -> Baling {
    Baling { of, label: 0 }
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

/// Persists `weft` on `pin`; the answer and whether it ran.
fn persist_weft(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, weft: Weft) -> (InlineBytes, bool) {
    let save = || home.save::<Cloth>(pin, weft).unwrap();
    let (answer, ran) = runs::<Loom, Cloth, _>(home, pin, save);
    (answer, ran > 0)
}

/// Persists the cloth of `id` on `pin`; the answer and whether it ran.
fn persist(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, id: Id) -> (InlineBytes, bool) {
    persist_weft(home, pin, Weft::Thread(id))
}

/// `weft` as `pin` answers it, and whether it ran.
fn seen(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, weft: &Weft) -> (InlineBytes, bool) {
    let ask = || pin.once::<Cloth>(weft.clone()).unwrap();
    let (answer, ran) = runs::<Loom, Cloth, _>(home, pin, ask);
    (answer, ran > 0)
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
    let start = Barrier::new(16);
    let sixteen = || {
        thread::scope(|s| {
            for _ in 0..16 {
                s.spawn(|| {
                    start.wait();
                    let answer = home.save::<Cloth>(&pin, Weft::Thread(ids[1]));
                    assert_eq!(answer.unwrap(), cloth(2));
                });
            }
        });
    };
    assert_eq!(runs::<Loom, Cloth, _>(&home, &pin, sixteen).1, 1);
    assert_eq!(home.media_counters().since(&before).writes, one);
}

#[test]
fn a_reader_at_an_older_pin_leaves_the_newer_row_in_the_slot() {
    let disk = RamDisk::new();
    let (home, interlude) = held(&disk, config());
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    let older = weaver.pin().unwrap();
    // The old child finishes computing before the new pin asks the same
    // question. Its parent still holds the unpublished save.
    let baled = || home.persist::<Bale>(&older, &bale(vec![Weft::Thread(id)]));
    let answer = interlude.during(baled, || {
        // The slot was empty when this reader looked. It fills meanwhile.
        spin(&weaver, |w| w.set(id, Thread::SIZE, 2));
        let newer = weaver.pin().unwrap();
        assert_eq!(persist(&home, &newer, id), (cloth(2), true));
    });
    assert_eq!(taken(answer.unwrap()), cloth(1));
    drop((older, weaver));
    assert_eq!(reopened(&disk, home, &[id]), [(cloth(2), false)]);
}

#[test]
fn a_reader_of_undone_work_leaves_the_row_of_the_history_that_replaced_it() {
    let disk = RamDisk::new();
    let (home, interlude) = held(&disk, config());
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    spin(&weaver, |w| w.set(id, Thread::SIZE, 2));
    let undone = weaver.pin().unwrap();
    let baled = || home.persist::<Bale>(&undone, &bale(vec![Weft::Thread(id)]));
    let answer = interlude.during(baled, || {
        let head = weaver.branch_head().unwrap();
        weaver.history().undo(&head).unwrap();
        spin(&weaver, |w| w.set(id, Thread::SIZE, 3));
        let head = weaver.pin().unwrap();
        assert_eq!(persist(&home, &head, id), (cloth(3), true));
    });
    assert_eq!(taken(answer.unwrap()), cloth(2));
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
    let (computed, both) = (Arc::new(Barrier::new(2)), crossing.clone());
    let home = watched(media, config(), move |moment| {
        if matches!(moment, Moment::Given(2)) {
            computed.wait();
            both.armed.store(true, Ordering::SeqCst);
        }
    });
    let weaver = session(&home);
    let pin = weaver.pin().unwrap();
    let before = home.media_counters();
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
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = watched(RamMedia::new(&RamDisk::new()), config, move |moment| {
        if let Moment::Given(given) = moment {
            hold.pause();
            assert!(given < 2, "abandon both children");
        }
    });
    let weaver = session(&home);
    let id = spin(&weaver, |w| w.insert(Thread { size: 1 }));
    let pin = weaver.pin().unwrap();
    let stats = || home.diagnostics().reading_stats();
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
    let budget = worth_query_host::MemoBudget::default().resident_bytes(limit);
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
    drag.adopt().unwrap();
    let stats = home.diagnostics().reading_stats();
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
    let budget = worth_query_host::MemoBudget::default().resident_bytes(BYTES + 1024);
    let (home, interlude) = held(&RamDisk::new(), config().memo_budget(budget));
    let weaver = session(&home);
    let drag = weaver.begin_gesture().unwrap();
    let offer = Weft::Sized(1);
    home.save::<Cloth>(&drag.pin().unwrap(), offer.clone())
        .unwrap();
    let pin = weaver.pin().unwrap();
    let baled = || home.persist::<Bale>(&pin, &bale(vec![Weft::Sized(2)]));
    let answer = interlude.during(baled, || {
        let before = home.diagnostics().reading_stats();
        assert_eq!(before.staged, 1);
        assert!(before.answer_bytes >= BYTES);
        drag.adopt().unwrap();
        let after = home.diagnostics().reading_stats();
        assert_eq!(after.staged, 1);
        assert_eq!(after.answer_bytes, before.answer_bytes);
        assert_eq!(after.not_admitted, before.not_admitted + 1);
    });
    answer.unwrap();
    assert_eq!(home.diagnostics().reading_stats().staged, 0);
    assert!(seen(&home, &weaver.pin().unwrap(), &offer).1);
}

mod memory;
mod reopen;
