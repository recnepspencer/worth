//! A seeded workload and the oracle every recovery is checked against.
//!
//! The oracle records every stamp the store issued (or was about to issue
//! when it crashed), every commit it acknowledged as durable, and every
//! checkpoint it attempted. A recovery must then show: a checkpoint no older
//! than the last one acknowledged, whose pages read back; records that
//! continue it without a gap, each the payload issued under its stamp; every
//! acknowledged durable commit beyond the checkpoint; and a recovery epoch
//! newer than every earlier open's, so no stamp is issued twice.

use std::collections::{BTreeMap, BTreeSet};

use worth_store::{
    Commit, Durability, Error, PendingCommit, Recovery, StorageBudgetEnvelope, Store, StoreConfig,
};

use crate::{home, Seed};

const TIERS: [Durability; 4] = [
    Durability::StrictFullSync,
    Durability::BarrierSync,
    Durability::CheckpointSync,
    Durability::MemoryOnly,
];

/// Small segments and a small WAL tail, so rolls, retirements and tail
/// spills all happen within a few dozen commits.
pub fn crash_config() -> StoreConfig {
    let envelope =
        StorageBudgetEnvelope::new(256 << 10, 32 << 10, 64 << 10, 2 << 10).expect("valid envelope");
    StoreConfig::new(home(9))
        .with_segment_bytes(4096)
        .with_envelope(envelope)
}

fn root_bytes(through: u64) -> Vec<u8> {
    [b"root:".as_slice(), &through.to_le_bytes()].concat()
}

fn child_bytes(through: u64) -> Vec<u8> {
    [b"child:".as_slice(), &through.to_le_bytes(), &[7; 300]].concat()
}

#[derive(Default)]
pub struct Oracle {
    issued: BTreeMap<(u32, u64), Vec<u8>>,
    durable: BTreeSet<(u32, u64)>,
    attempted_checkpoints: BTreeSet<u64>,
    published: u64,
    last_epoch: u32,
    pub recoveries: usize,
}

impl Oracle {
    /// Checks a fresh open against everything acknowledged so far. Reading
    /// the checkpoint's pages back may itself hit the round's crash point,
    /// which is returned; any other refusal is a failure.
    pub fn verify(&mut self, store: &Store, recovery: &Recovery) -> Result<(), Error> {
        let report = recovery.report();
        assert!(
            report.epoch.get() > self.last_epoch,
            "epoch {} was not fresh",
            report.epoch.get()
        );
        self.last_epoch = report.epoch.get();
        self.recoveries += 1;
        let checkpoint = report.checkpoint_lsn.get();
        assert!(
            checkpoint >= self.published,
            "the checkpoint went back from {} to {checkpoint}",
            self.published
        );
        self.published = checkpoint;
        for (offset, record) in recovery.records().iter().enumerate() {
            assert_eq!(
                record.lsn().get(),
                checkpoint + 1 + offset as u64,
                "records must continue the checkpoint"
            );
            let key = (record.stamp().epoch().get(), record.lsn().get());
            assert_eq!(
                self.issued.get(&key).map(Vec::as_slice),
                Some(record.payload()),
                "record {key:?}"
            );
        }
        let cut = checkpoint + recovery.records().len() as u64;
        assert_eq!(report.recovery_cut.get(), cut);
        assert_eq!(store.last_lsn().get(), cut);
        for &(epoch, lsn) in &self.durable {
            if lsn > checkpoint {
                let record = recovery.records().get((lsn - checkpoint - 1) as usize);
                let found = record.map(|record| (record.stamp().epoch().get(), record.lsn().get()));
                assert_eq!(
                    found,
                    Some((epoch, lsn)),
                    "durable commit ({epoch}, {lsn}) was lost"
                );
            }
        }
        let Some(&root) = recovery.roots().first() else {
            assert_eq!(checkpoint, 0, "a checkpoint was published without its root");
            return Ok(());
        };
        assert!(
            self.attempted_checkpoints.contains(&checkpoint),
            "unknown checkpoint {checkpoint}"
        );
        let child = store.pages().children(root).expect("the root is live")[0];
        for (page, expected) in [
            (root, root_bytes(checkpoint)),
            (child, child_bytes(checkpoint)),
        ] {
            match store.pages().read(page) {
                Ok(bytes) => assert_eq!(&*bytes, expected.as_slice()),
                Err(Error::Crashed) => return Err(Error::Crashed),
                Err(error) => panic!("checkpointed page {page:?} is unreadable: {error}"),
            }
        }
        Ok(())
    }

    /// Runs `ops` seeded operations; stops at the first refusal (a crash).
    pub fn workload(&mut self, store: &Store, seed: &mut Seed, ops: usize) -> Result<(), Error> {
        let mut pending: Vec<PendingCommit<()>> = Vec::new();
        for _ in 0..ops {
            match seed.below(10) {
                0..=6 => {
                    if let Some(open) = self.commit(store, seed)? {
                        pending.push(open);
                    }
                }
                7 if !pending.is_empty() => {
                    let open = pending.swap_remove(seed.below(pending.len() as u64) as usize);
                    let stamp = open.stamp();
                    store.make_durable(open)?;
                    self.durable
                        .insert((stamp.epoch().get(), stamp.seq().get()));
                }
                _ => self.checkpoint(store)?,
            }
        }
        Ok(())
    }

    fn commit(
        &mut self,
        store: &Store,
        seed: &mut Seed,
    ) -> Result<Option<PendingCommit<()>>, Error> {
        let len = if seed.below(6) == 0 {
            1500 + seed.below(2500)
        } else {
            seed.below(120)
        };
        let payload = seed.bytes(len as usize);
        let tier = TIERS[seed.below(4) as usize];
        let stamp = (store.epoch().get(), store.last_lsn().get() + 1);
        assert!(
            self.issued.insert(stamp, payload.clone()).is_none(),
            "stamp {stamp:?} issued twice"
        );
        match store.commit(&payload, tier, ())? {
            Commit::Durable(proof) => {
                assert_eq!((proof.stamp().epoch().get(), proof.lsn().get()), stamp);
                self.durable.insert(stamp);
                Ok(None)
            }
            Commit::Pending(open) => {
                assert_eq!((open.stamp().epoch().get(), open.lsn().get()), stamp);
                Ok(Some(open))
            }
        }
    }

    pub fn checkpoint(&mut self, store: &Store) -> Result<(), Error> {
        let through = store.last_lsn();
        let child = store.pages().write(&child_bytes(through.get()), &[])?;
        let root = store.pages().write(&root_bytes(through.get()), &[child])?;
        self.attempted_checkpoints.insert(through.get());
        store.checkpoint(&[root], through)?;
        self.published = through.get();
        let epoch = store.epoch().get();
        let sealed: Vec<_> = self
            .issued
            .range((epoch, 0)..=(epoch, through.get()))
            .map(|(key, _)| *key)
            .collect();
        self.durable.extend(sealed);
        Ok(())
    }

    /// The durable commits acknowledged so far.
    pub fn durable_commits(&self) -> usize {
        self.durable.len()
    }
}
