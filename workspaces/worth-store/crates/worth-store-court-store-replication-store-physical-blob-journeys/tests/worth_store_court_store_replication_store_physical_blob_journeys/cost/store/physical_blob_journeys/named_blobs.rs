use std::io::{self, Read};
use std::process::Command;

use worth_store::physical_runtime::{
    BlobKey, BlobNamespace, PhysicalOpenMode, StorageBudgetConfig,
};
use worth_store_physical_backend::MediaOperationRole;
use worth_store_testkit_store::allocation_probe::physical_blob_journeys::peak_live_bytes_by_allocation_size;
use worth_store_testkit_store::fixture::{open_or_recover_with_budget, placement};

const MIB: u64 = 1 << 20;
const CHUNK: u64 = 256 << 10;
const SMALL_BYTES: u64 = 64 * MIB;
const LARGE_BYTES: u64 = 256 * MIB;
const CHILD: &str = "WORTH_NAMED_BLOB_HEAP_CHILD";

#[test]
fn directory_upload_heap_stays_bounded_and_ranges_survive_cold_reopen() {
    if let Ok(bytes) = std::env::var(CHILD) {
        measure_upload(bytes.parse().unwrap());
        return;
    }

    let (_, small_payload_peak) = upload_peaks_in_child(SMALL_BYTES);
    let (large_peak, large_payload_peak) = upload_peaks_in_child(LARGE_BYTES);
    // The process peak includes certification trace history. S4-A2 tightens
    // the Store-wide ceiling to 4 MiB after retiring worth-store-buffer-pool.
    assert!(
        large_peak <= 96 * MIB,
        "256 MiB upload peaked at {large_peak} bytes"
    );
    // Chunk-sized allocations cover the writer buffer and staged payloads.
    assert!(
        large_payload_peak.saturating_sub(small_payload_peak) <= 4 * MIB,
        "chunk-sized allocation peak grew from {small_payload_peak} to {large_payload_peak} bytes"
    );
}

fn upload_peaks_in_child(bytes: u64) -> (u64, u64) {
    let here = "cost::store::physical_blob_journeys::named_blobs::directory_upload_heap_stays_bounded_and_ranges_survive_cold_reopen";
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", here, "--nocapture"])
        .env(CHILD, bytes.to_string())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    print!("{stdout}");
    let measurement = format!("named blob {bytes} byte upload peak ");
    let (process_peak, payload_peak) = stdout
        .lines()
        .find_map(|line| line.strip_prefix(&measurement))
        .and_then(|peaks| peaks.split_once(": "))
        .unwrap_or_else(|| panic!("child did not reach the measurement: {stdout}"));
    (process_peak.parse().unwrap(), payload_peak.parse().unwrap())
}

fn measure_upload(bytes: u64) {
    let directory = tempfile::tempdir().unwrap();
    let runtime =
        open_or_recover_with_budget(directory.path(), budget(), PhysicalOpenMode::CreateNew)
            .runtime;
    assert_eq!(runtime.storage_budget().frame_cache_bytes(), 16 * MIB);
    let namespace = BlobNamespace::parse("assets").unwrap();
    let key = BlobKey::parse("streaming/large").unwrap();
    let store = runtime.blob_store(placement()).unwrap();
    let (head, peak, payload_peak) = peak_live_bytes_by_allocation_size(CHUNK as usize, || {
        let mut source = Synthetic::new(bytes);
        let mut upload = store
            .begin_put(&namespace, &key, Default::default())
            .unwrap();
        assert_eq!(upload.copy_from_reader(&mut source).unwrap(), bytes);
        upload.commit().unwrap()
    });
    println!("named blob {bytes} byte upload peak {peak}: {payload_peak}");
    assert_eq!(head.byte_len, bytes);
    assert_eq!(head.chunk_count, (bytes / CHUNK) as u32);
    if bytes == SMALL_BYTES {
        return;
    }
    drop(runtime.close());
    let opened =
        open_or_recover_with_budget(directory.path(), budget(), PhysicalOpenMode::OpenExisting);
    assert!(opened.report.blob_catalog_verified);
    let runtime = opened.runtime;
    let store = runtime.blob_store(placement()).unwrap();
    assert_eq!(store.head(&namespace, &key).unwrap(), Some(head));
    let mut reader = store.open_read(&namespace, &key).unwrap().unwrap();
    for start in [0, 128 * MIB - 17, LARGE_BYTES - 4096] {
        let mut actual = [0; 4096];
        assert_eq!(
            reader.read_range(start..start + 4096, &mut actual).unwrap(),
            4096
        );
        let mut expected = [0; 4096];
        fill(start, &mut expected);
        assert_eq!(actual, expected);
    }
    println!("named blob cold-reopen ranges matched");
}

#[test]
fn identical_objects_share_extents_and_the_last_delete_reclaims_the_payload() {
    let directory = tempfile::tempdir().unwrap();
    let runtime =
        open_or_recover_with_budget(directory.path(), budget(), PhysicalOpenMode::CreateNew)
            .runtime;
    let namespace = BlobNamespace::parse("dedupe").unwrap();
    let first = BlobKey::parse("a").unwrap();
    let second = BlobKey::parse("b").unwrap();
    let store = runtime.blob_store(placement()).unwrap();
    let length = 16 * MIB;
    let upload = |key: &BlobKey| {
        let mut session = store
            .begin_put(&namespace, key, Default::default())
            .unwrap();
        session
            .copy_from_reader(&mut Synthetic::new(length))
            .unwrap();
        session.commit().unwrap()
    };
    let a = upload(&first);
    let before = runtime
        .media_counters()
        .completed_bytes_for(MediaOperationRole::PositionedWrite);
    let b = upload(&second);
    let outside_wal_writes = runtime
        .media_counters()
        .completed_bytes_for(MediaOperationRole::PositionedWrite)
        - before;
    assert_eq!(a.etag, b.etag);
    assert!(
        outside_wal_writes < length / 2,
        "second put wrote {outside_wal_writes} positioned bytes"
    );
    assert!(store.delete(&namespace, &first).unwrap());
    assert_eq!(store.reclaim_unreferenced(128).unwrap().reclaimed_bytes, 0);
    let mut reader = store.open_read(&namespace, &second).unwrap().unwrap();
    let mut bytes = [0; 8192];
    let mut expected = [0; 8192];
    for offset in (0..length).step_by(bytes.len()) {
        reader.read_exact(&mut bytes).unwrap();
        fill(offset, &mut expected);
        assert_eq!(bytes, expected);
    }
    drop(reader);
    assert!(store.delete(&namespace, &second).unwrap());
    assert_eq!(
        store.reclaim_unreferenced(128).unwrap().reclaimed_bytes,
        length
    );
}

fn budget() -> StorageBudgetConfig {
    StorageBudgetConfig {
        frame_cache_bytes: 16 * MIB,
        max_chunk_bytes: CHUNK,
        ..StorageBudgetConfig::DEFAULT
    }
}

struct Synthetic {
    position: u64,
    end: u64,
}

impl Synthetic {
    fn new(end: u64) -> Self {
        Self { position: 0, end }
    }
}

impl Read for Synthetic {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = output.len().min((self.end - self.position) as usize);
        fill(self.position, &mut output[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

fn fill(start: u64, out: &mut [u8]) {
    for (index, byte) in out.iter_mut().enumerate() {
        let position = start + index as u64;
        let word = (position / 8).wrapping_mul(0x9e3779b97f4a7c15);
        *byte = (word >> ((position % 8) * 8)) as u8;
    }
}
