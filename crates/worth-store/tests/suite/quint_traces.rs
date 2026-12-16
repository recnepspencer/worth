//! Rust ITF observations for the store models. Set `WORTH_BLESS_TRACES=1` only
//! to record intended changes, then replay them through the models.

mod checkpoint;
mod chunked;
mod pinned_pages;

use worth_store::{BlobId, BlobWriter, LeaseId, RamDisk, ReclaimLimits, Store};

use crate::suite::blob_disk::sha256;
use crate::{config, open_ram};

const BLOB_TRACE: &str = include_str!("../../../../proofs/quint/store/blob_gc.itf.json");

/// Bytes of one chunk; a chunk's content is its model id repeated.
const CHUNK: usize = 64 << 10;

pub(super) fn int(value: u64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

fn set(values: impl IntoIterator<Item = u64>) -> String {
    let items: Vec<String> = values.into_iter().map(int).collect();
    format!("{{ \"#set\": [{}] }}", items.join(", "))
}

fn list(values: impl IntoIterator<Item = u64>) -> String {
    let items: Vec<String> = values.into_iter().map(int).collect();
    format!("[{}]", items.join(", "))
}

/// An ITF trace whose states are flat records, one per line.
pub(super) fn itf(source: &str, states: &[Vec<(&str, String)>]) -> String {
    let lines: Vec<String> = states
        .iter()
        .enumerate()
        .map(|(index, fields)| {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("\"{name}\": {value}"))
                .collect();
            format!(
                "    {{ \"#meta\": {{ \"index\": {index} }}, {} }}",
                fields.join(", ")
            )
        })
        .collect();
    format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\", \"source\": \"crates/worth-store/tests/suite/{source}.rs\" }},\n  \"vars\": [\"s\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

pub(super) fn same_as_committed(name: &str, committed: &str, produced: &str) {
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!(
            "{}/../../proofs/quint/store/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, produced).expect("bless trace");
        return;
    }
    assert_eq!(
        produced, committed,
        "{name} no longer matches production; replay it through the model and bless"
    );
}

/// A full chunk whose content names model chunk `id`.
fn chunk(id: u64) -> Vec<u8> {
    vec![id as u8; CHUNK]
}

/// The model stores each staged chunk durably as it is pushed: production
/// with one-chunk upload batches.
fn per_chunk(tag: u8) -> worth_store::StoreConfig {
    config(tag).with_blob_batch_bytes(CHUNK)
}

/// The blob-trace store: two writer slots, their leases, the committed ids
/// of model blobs 1 and 2, and the caller's live set.
struct Blobs {
    disk: RamDisk,
    store: Option<Store>,
    writers: [Option<BlobWriter>; 2],
    leases: [Option<LeaseId>; 2],
    ids: [Option<BlobId>; 2],
    live: Vec<u64>,
    reader: Option<worth_store::BlobReader>,
}

impl Blobs {
    fn store(&self) -> &Store {
        self.store.as_ref().expect("an open store")
    }

    /// The model chunks stored: each digest the store lists, matched to
    /// the model chunk whose bytes hash to it.
    fn present(&self) -> Vec<u64> {
        let stored = self.store().blobs().chunk_digests();
        let found: Vec<u64> = (1..=3)
            .filter(|&id| stored.contains(&sha256(&chunk(id))))
            .collect();
        assert_eq!(found.len(), stored.len(), "every chunk is a model chunk");
        found
    }

    fn objects(&self) -> Vec<u64> {
        let blobs = self.store().blobs();
        let stored: Vec<u64> = (1..=2)
            .filter(|&b| self.ids[b as usize - 1].is_some_and(|id| blobs.contains(id).unwrap()))
            .collect();
        assert_eq!(
            blobs.blob_ids().len(),
            stored.len(),
            "every object record is a model blob"
        );
        stored
    }

    fn observe(&self, op: &str, writer: u64, chunk: u64, blob: u64) -> Vec<(&'static str, String)> {
        let leased = self
            .writers
            .iter()
            .map(|slot| slot.as_ref().map_or(0, |w| w.durable_len() / CHUNK as u64));
        vec![
            ("op", format!("\"{op}\"")),
            ("writer", int(writer)),
            ("chunk", int(chunk)),
            ("blob", int(blob)),
            ("present", set(self.present())),
            ("objects", set(self.objects())),
            ("leased", list(leased.collect::<Vec<_>>())),
        ]
    }

    /// Power loss and reopen; every resumable lease is resumed at once.
    fn crash(&mut self) {
        self.reader = None;
        self.writers = [None, None];
        drop(self.store.take());
        self.disk.crash();
        let (store, _) = open_ram(&self.disk, per_chunk(1));
        for (slot, lease) in self.leases.iter().enumerate() {
            if let Some(lease) = lease {
                self.writers[slot] = Some(store.blobs().resume(*lease).expect("the lease resumes"));
            }
        }
        self.store = Some(store);
    }

    fn step(&mut self, op: &str, writer: u64, chunk_id: u64, blob: u64) {
        let slot = writer.saturating_sub(1) as usize;
        match op {
            "stage" => {
                if self.writers[slot].is_none() {
                    let fresh = self.store().blobs().writer().unwrap();
                    self.leases[slot] = Some(fresh.lease());
                    self.writers[slot] = Some(fresh);
                }
                self.writers[slot]
                    .as_mut()
                    .unwrap()
                    .push(&chunk(chunk_id))
                    .unwrap();
            }
            "commit" => {
                let id = self.writers[slot].take().unwrap().commit().unwrap();
                // Model blob 1 is chunks 1 and 2, blob 2 chunks 2 and 3.
                let parts = if blob == 1 { [1, 2] } else { [2, 3] };
                let bytes: Vec<u8> = parts.iter().flat_map(|&c| chunk(c)).collect();
                assert_eq!(self.store().blobs().read_all(id).unwrap(), bytes);
                self.ids[blob as usize - 1] = Some(id);
                self.leases[slot] = None;
            }
            "abort" => {
                self.writers[slot].take().unwrap().abort().unwrap();
                self.leases[slot] = None;
            }
            "reap" => {
                drop(self.writers[slot].take());
                let lease = self.leases[slot].take().unwrap();
                self.store().blobs().abort_staged(lease).unwrap();
            }
            "pin" => {
                let id = self.ids[blob as usize - 1].unwrap();
                self.reader = Some(self.store().blobs().reader(id).unwrap());
            }
            "release" => self.reader = None,
            "reference" => self.live.push(blob),
            "unreference" => self.live.retain(|&held| held != blob),
            "checkpoint" => {
                let store = self.store();
                store.checkpoint(&[], store.last_lsn()).unwrap();
            }
            "crash" => self.crash(),
            "collect" => {
                let live: Vec<BlobId> = self
                    .live
                    .iter()
                    .filter_map(|&b| self.ids[b as usize - 1])
                    .collect();
                self.store()
                    .blobs()
                    .reclaim_within_budget(&live, ReclaimLimits::UNBOUNDED)
                    .unwrap();
            }
            other => panic!("unscripted {other}"),
        }
    }
}

#[test]
fn blob_gc_trace_matches_the_committed_model_trace() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, per_chunk(1));
    let mut run = Blobs {
        disk,
        store: Some(store),
        writers: [None, None],
        leases: [None, None],
        ids: [None, None],
        live: Vec::new(),
        reader: None,
    };
    // Each step is `op:writer:chunk:blob`.
    let script = "stage:1:1:0 stage:1:2:0 commit:1:0:1 reference:0:0:1 stage:2:2:0 \
        checkpoint:0:0:0 collect:0:0:0 pin:0:0:1 unreference:0:0:1 collect:0:0:0 release:0:0:1 collect:0:0:0 crash:0:0:0 \
        stage:2:3:0 commit:2:0:2 collect:0:0:0 stage:1:1:0 abort:1:0:0 collect:0:0:0 \
        stage:1:1:0 crash:0:0:0 reap:1:0:0 collect:0:0:0";
    let mut states = vec![run.observe("open", 0, 0, 0)];
    for step in script.split_whitespace() {
        let mut parts = step.split(':');
        let op = parts.next().expect("an operation");
        let [writer, chunk_id, blob] = [(); 3].map(|()| {
            let field = parts.next().expect("three arguments");
            field.parse::<u64>().expect("a number")
        });
        run.step(op, writer, chunk_id, blob);
        states.push(run.observe(op, writer, chunk_id, blob));
    }
    same_as_committed(
        "blob_gc.itf.json",
        BLOB_TRACE,
        &itf("quint_traces", &states),
    );
}
