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
use worth_query_host::SnapshotRead;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Error, Home, PinnedSnapshot, RawBytes, Session};
use worth_query_open::{HomeConfig, Media, RamDisk, RamMedia};

use crate::suite::fixture::{
    answered, config, packed, principal, unpacked, Interlude, ParkedReads, TurnedDown, OWNER,
};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "loom.thread")]
pub struct Thread {
    pub size: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "loom.spin_op")]
#[repr(u8)]
pub enum SpinOp {
    InsertThreads { sizes: Vec<i64> } = 1,
    SetSize { thread: Id, size: i64 } = 2,
}

pub type Spin = SpinThreads;
#[worth_query_host::action(name = "loom.spin", writes(Thread))]
pub fn spin_threads(
    d: &mut worth_query_host::Draft<'_, Loom, Spin>,
    ops: worth_query_decl::BoundedVec<SpinOp, 4096>,
) -> Result<worth_query_decl::BoundedVec<Id, 65536>, Error> {
    let mut out = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            SpinOp::InsertThreads { sizes } => {
                for size in sizes {
                    out.push(d.insert(Thread { size })?);
                }
            }
            SpinOp::SetSize { thread, size } => d.set(thread, Thread::SIZE, size)?,
        }
    }
    Ok(worth_query_decl::BoundedVec::new(out)?)
}

/// What a cloth is woven of.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "loom.weft")]
#[repr(u8)]
pub enum Weft {
    /// The size of this thread.
    Thread(Id) = 1,
    /// This size, whatever is stored.
    Sized(i64) = 2,
    /// This many bytes.
    Wide(u32) = 3,
    /// What each of these packed wefts is made of, then this size.
    Over(Vec<RawBytes>, i64) = 4,
}

impl Weft {
    fn over(under: impl IntoIterator<Item = Weft>, size: i64) -> Self {
        Self::Over(under.into_iter().map(|weft| packed(&weft)).collect(), size)
    }
}

/// Cloths to bring together, in order.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "loom.baling")]
pub struct Baling {
    pub of: Vec<Weft>,
    pub label: u8,
}

/// Long enough that its output spills, so a slot that holds one is read
/// from the media.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "loom.cloth", question = Weft, output = RawBytes, reads(Thread::SIZE), uses(Cloth), memo = none)]
pub struct Cloth;

/// The first cloth of a bale, or its label where there are more. It may
/// decline.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "loom.bale", question = Baling, output = RawBytes, refusal = TurnedDown, reads(Thread::SIZE), uses(Cloth), memo = none)]
pub struct Bale;

worth_program! {
    pub struct Loom;
    name: "loom.floor",

    declare: [Thread, Spin, Cloth, Bale],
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
    let home = worth_query_open::HomeBuilder::<Loom>::new(media, config).bind_recipe::<Cloth>(
        move |reads, weft| {
            let woven = match weft {
                Weft::Thread(id) => cloth(reads.row(*id)?.size),
                Weft::Sized(size) => cloth(*size),
                Weft::Wide(bytes) => RawBytes::try_new(vec![7; usize::try_from(*bytes).unwrap()])?,
                Weft::Over(under, size) => {
                    for weft in under {
                        answered(reads.ask::<Cloth>(&unpacked(weft))?);
                    }
                    cloth(*size)
                }
            };
            wove(Moment::Wove);
            Ok(woven)
        },
    );
    let home = home.bind_recipe::<Bale>(move |reads, baling| {
        let mut cloths = Vec::new();
        for weft in &baling.of {
            cloths.push(answered(reads.ask::<Cloth>(weft)?));
            during(Moment::Given(cloths.len()));
        }
        Ok(match <[_; 1]>::try_from(cloths) {
            Ok([only]) => only,
            Err(_) => RawBytes::try_new(vec![baling.label])?,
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

fn spin(session: &Session<Loom>, ops: Vec<SpinOp>) -> Vec<Id> {
    let done = session.act(Spin {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    });
    done.unwrap().into_iter().collect()
}

fn cloth(size: i64) -> RawBytes {
    let bytes: Vec<u8> = size.to_le_bytes().into_iter().cycle().take(BYTES).collect();
    RawBytes::try_new(bytes).unwrap()
}

/// Persists `weft` on `pin`; the answer and whether it ran.
fn persist_weft(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, weft: Weft) -> (RawBytes, bool) {
    let save = || home.save::<Cloth>(pin, weft).unwrap();
    let (answer, ran) = runs::<Loom, Cloth, _>(home, pin, save);
    (answer, ran > 0)
}

/// Persists the cloth of `id` on `pin`; the answer and whether it ran.
fn persist(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, id: Id) -> (RawBytes, bool) {
    persist_weft(home, pin, Weft::Thread(id))
}

/// `weft` as `pin` answers it, and whether it ran.
fn seen(home: &Home<Loom>, pin: &PinnedSnapshot<Loom>, weft: &Weft) -> (RawBytes, bool) {
    let ask = || pin.once::<Cloth>(weft.clone()).unwrap();
    let (answer, ran) = runs::<Loom, Cloth, _>(home, pin, ask);
    (answer, ran > 0)
}

/// What the head answers for each of `ids` once nothing is resident.
fn reopened(disk: &RamDisk, home: Home<Loom>, ids: &[Id]) -> Vec<(RawBytes, bool)> {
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
    let ids = spin(
        &weaver,
        vec![SpinOp::InsertThreads {
            sizes: (0..count).collect(),
        }],
    );
    let pin = weaver.pin().unwrap();
    for id in &ids {
        persist(&home, &pin, *id);
    }
    spin(
        &weaver,
        ids.iter()
            .zip(100..)
            .map(|(&thread, size)| SpinOp::SetSize { thread, size })
            .collect(),
    );
    drop((pin, weaver));
    home.close().unwrap();
    (disk, ids)
}

#[test]
fn sixteen_readers_of_one_new_reading_write_its_slot_once() {
    let home = open(RamMedia::new(&RamDisk::new()));
    let weaver = session(&home);
    let ids = spin(&weaver, vec![SpinOp::InsertThreads { sizes: vec![1, 2] }]);
    let pin = weaver.pin().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    persist(&home, &pin, ids[0]);
    let one = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before)
        .writes;
    assert!(one > 0);

    let before = worth_query_ops::OpsHome::new(&home).media_counters();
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
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .writes,
        one
    );
}

#[test]
fn a_reader_at_an_older_pin_leaves_the_newer_row_in_the_slot() {
    let disk = RamDisk::new();
    let (home, interlude) = held(&disk, config());
    let weaver = session(&home);
    let id = spin(&weaver, vec![SpinOp::InsertThreads { sizes: vec![1] }])[0];
    let older = weaver.pin().unwrap();
    // The old child finishes computing before the new pin asks the same
    // question. Its parent still holds the unpublished save.
    let baled = || home.persist::<Bale>(&older, &bale(vec![Weft::Thread(id)]));
    let answer = interlude.during(baled, || {
        // The slot was empty when this reader looked. It fills meanwhile.
        spin(
            &weaver,
            vec![SpinOp::SetSize {
                thread: id,
                size: 2,
            }],
        );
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
    let id = spin(&weaver, vec![SpinOp::InsertThreads { sizes: vec![1] }])[0];
    spin(
        &weaver,
        vec![SpinOp::SetSize {
            thread: id,
            size: 2,
        }],
    );
    let undone = weaver.pin().unwrap();
    let baled = || home.persist::<Bale>(&undone, &bale(vec![Weft::Thread(id)]));
    let answer = interlude.during(baled, || {
        let head = weaver.branch_head().unwrap();
        weaver.history().undo(&head).unwrap();
        spin(
            &weaver,
            vec![SpinOp::SetSize {
                thread: id,
                size: 3,
            }],
        );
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
    let id = spin(&weaver, vec![SpinOp::InsertThreads { sizes: vec![1] }])[0];
    spin(
        &weaver,
        vec![SpinOp::SetSize {
            thread: id,
            size: 2,
        }],
    );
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

mod memory;
mod reopen;
mod staging;
