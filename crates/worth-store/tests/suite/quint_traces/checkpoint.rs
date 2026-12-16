//! `checkpoint.itf.json`: strict, memory-only and chunked commits, checkpoints
//! (whole, or stopped just before or just after the manifest publication) and
//! power losses on 4 KiB WAL segments, as `UnifiedCheckpointTrace` in
//! `UnifiedCheckpoint.qnt` replays them, with where every WAL frame landed.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_store::{Durability, Error, Lsn, Media, MediaOp, RamDisk, RamMedia, Store};

use super::{int, itf, list, same_as_committed};
use crate::suite::chunked_wal::{frames, payload, MIB};
use crate::suite::recovery_oracle::crash_config;
use crate::{Landing, ScriptedMedia};

const CHECKPOINT_TRACE: &str =
    include_str!("../../../../../proofs/quint/store/checkpoint.itf.json");

/// A record of five chunk frames, far past one 4 KiB segment.
const WIDE: usize = 17 * MIB;

/// Where the next checkpoint's media stops: nowhere, at the manifest
/// publication (nothing lands), or at the first retired segment's removal
/// (the publication landed).
#[derive(Clone, Copy, Eq, PartialEq)]
enum Fault {
    None,
    BeforePublish,
    AfterPublish,
}

/// Opens the store over media that stops where `fault` says.
fn open_faulty(disk: &RamDisk, fault: &Arc<Mutex<Fault>>) -> (Store, u64) {
    let armed = Arc::clone(fault);
    let media = ScriptedMedia::new(RamMedia::new(disk)).with_hook(move |op, name, landing| {
        let stop = match *armed.lock().unwrap() {
            Fault::None => false,
            Fault::BeforePublish => op == MediaOp::AtomicReplace && name == "manifest",
            Fault::AfterPublish => op == MediaOp::Remove && name.starts_with("wal/"),
        };
        if stop && landing == Landing::Before {
            Err(Error::Crashed)
        } else {
            Ok(())
        }
    });
    let (store, recovery) = Store::open(media, crash_config()).expect("the store opens");
    (store, recovery.report().checkpoint_lsn.get())
}

/// The indices of `dir`'s files named `<prefix><16 hex digits><suffix>`.
fn listed(disk: &RamDisk, dir: &str, prefix: &str, suffix: &str) -> Vec<u64> {
    let mut found: Vec<u64> = RamMedia::new(disk)
        .list(dir)
        .unwrap()
        .iter()
        .filter_map(|file| {
            file.strip_prefix(prefix)?
                .strip_suffix(suffix)
                .map(str::to_owned)
        })
        .map(|hex| u64::from_str_radix(&hex, 16).expect("a hex index"))
        .collect();
    found.sort_unstable();
    found
}

/// Where each frame on the media landed, walked from the frame headers: per
/// WAL segment in index order, the LSN of each of its frames. No LSN has
/// frames in two segments.
fn placement(disk: &RamDisk) -> Vec<Vec<u64>> {
    let mut names: Vec<String> = RamMedia::new(disk)
        .list("wal")
        .unwrap()
        .into_iter()
        .filter(|name| name.ends_with(".wal"))
        .collect();
    names.sort();
    let placed: Vec<Vec<u64>> = names
        .iter()
        .map(|name| {
            let bytes = disk.contents(&format!("wal/{name}")).unwrap();
            frames(&bytes).iter().map(|frame| frame.lsn).collect()
        })
        .collect();
    let mut owner = BTreeMap::new();
    for (segment, lsns) in placed.iter().enumerate() {
        for &lsn in lsns {
            let first = *owner.entry(lsn).or_insert(segment);
            assert_eq!(
                first, segment,
                "LSN {lsn} has frames in two segments: {placed:?}"
            );
        }
    }
    placed
}

/// One checkpoint-trace step and the model's view after it.
struct Checkpointing {
    disk: RamDisk,
    fault: Arc<Mutex<Fault>>,
    store: Option<Store>,
    /// The published checkpoint: the last receipt's, or the last recovery's.
    checkpoint: u64,
}

impl Checkpointing {
    fn store(&self) -> &Store {
        self.store.as_ref().expect("an open store")
    }

    /// The model's frame placement, as the media holds it: the lowest and
    /// highest LSN with a frame in the open (last) segment, `0` and `0` when
    /// it holds none, and the highest LSN with a frame in an earlier segment
    /// still on the media, `0` when none. A `MemoryOnly` commit's frame may
    /// not have landed yet, so its step reports `0`s the model does not check.
    fn placed(&self, op: &str) -> [u64; 3] {
        let placed = placement(&self.disk);
        if op == "memory" {
            return [0; 3];
        }
        let (open, closed) = placed.split_last().expect("an open segment");
        let lo = open.iter().min().copied().unwrap_or(0);
        let hi = open.iter().max().copied().unwrap_or(0);
        [lo, hi, closed.iter().flatten().max().copied().unwrap_or(0)]
    }

    fn observe(&self, op: &str, through: u64) -> Vec<(&'static str, String)> {
        let indexes = listed(&self.disk, "pages", "index-", "");
        assert!(
            indexes.len() <= 1,
            "only the published page index remains: {indexes:?}"
        );
        let [open_lo, open_hi, closed_hi] = self.placed(op);
        vec![
            ("op", format!("\"{op}\"")),
            ("through", int(through)),
            ("committed", int(self.store().last_lsn().get())),
            ("segments", list(listed(&self.disk, "wal", "", ".wal"))),
            ("checkpoint", int(self.checkpoint)),
            ("pageIndex", int(indexes.first().copied().unwrap_or(0))),
            ("openLo", int(open_lo)),
            ("openHi", int(open_hi)),
            ("closedHi", int(closed_hi)),
        ]
    }

    /// Power loss, then a plain reopen.
    fn reopen(&mut self) {
        *self.fault.lock().unwrap() = Fault::None;
        drop(self.store.take());
        self.disk.crash();
        let (store, checkpoint) = open_faulty(&self.disk, &self.fault);
        (self.store, self.checkpoint) = (Some(store), checkpoint);
    }

    fn step(&mut self, op: &str, through: u64) {
        match op {
            "strict" | "memory" => {
                let tier = if op == "strict" {
                    Durability::StrictFullSync
                } else {
                    Durability::MemoryOnly
                };
                let _ = self.store().commit(&[7; 1500], tier, ()).expect("commit");
            }
            "chunked" => {
                let wide = payload(WIDE, 9);
                let _ = self
                    .store()
                    .commit(&wide, Durability::StrictFullSync, ())
                    .expect("chunked commit");
                let lsn = self.store().last_lsn().get();
                let last = placement(&self.disk).pop().expect("an open segment");
                assert_eq!(
                    last,
                    vec![lsn; 5],
                    "the record's five chunks open a fresh segment"
                );
            }
            "checkpoint" => {
                let receipt = self
                    .store()
                    .checkpoint(&[], Lsn::new(through))
                    .expect("checkpoint");
                self.checkpoint = receipt.lsn.get();
            }
            "reopen" | "crashBeforePublish" | "crashAfterPublish" => {
                if op != "reopen" {
                    let fault = if op == "crashBeforePublish" {
                        Fault::BeforePublish
                    } else {
                        Fault::AfterPublish
                    };
                    *self.fault.lock().unwrap() = fault;
                    let refused = self.store().checkpoint(&[], Lsn::new(through));
                    assert!(refused.is_err(), "{op} stops the checkpoint");
                }
                self.reopen();
            }
            other => panic!("unscripted {other}"),
        }
    }
}

#[test]
fn checkpoint_trace_matches_the_committed_model_trace() {
    let disk = RamDisk::new();
    let fault = Arc::new(Mutex::new(Fault::None));
    let (store, checkpoint) = open_faulty(&disk, &fault);
    let mut run = Checkpointing {
        disk,
        fault,
        store: Some(store),
        checkpoint,
    };
    // Each step is `op` or `op:through`. LSN 11 is the chunked record; the
    // checkpoint through it retires the segment that holds it.
    let script = "strict strict strict checkpoint:2 strict memory reopen strict strict \
        crashBeforePublish:5 checkpoint:6 strict strict strict crashAfterPublish:8 strict \
        chunked strict checkpoint:11 strict reopen";
    let mut states = vec![run.observe("open", 0)];
    for step in script.split_whitespace() {
        let (op, through) = step.split_once(':').unwrap_or((step, "0"));
        let through = through.parse().expect("an LSN");
        run.step(op, through);
        states.push(run.observe(op, through));
    }
    assert!(states.iter().any(|s| s[0].1 == "\"chunked\""));
    same_as_committed(
        "checkpoint.itf.json",
        CHECKPOINT_TRACE,
        &itf("quint_traces/checkpoint", &states),
    );
}
