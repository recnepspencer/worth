//! Measure resume alone, including any copy of the resident lease log.

use store_perf_court::peak_bytes_during;
use worth_store::RamDisk;

fn peak(chunks: usize) -> usize {
    const CHUNK: usize = 64 * 1024;
    let (store, _) = crate::open_ram(&RamDisk::new());
    let mut writer = store.blobs().writer().unwrap();
    let lease = writer.lease();
    let bytes = vec![23; CHUNK];
    for _ in 0..chunks {
        writer.push(&bytes).unwrap();
    }
    writer.flush().unwrap();
    drop(writer);

    let (resumed, peak) = peak_bytes_during(|| store.blobs().resume(lease).unwrap());
    assert_eq!(resumed.durable_len(), (chunks * CHUNK) as u64);
    peak
}

#[test]
fn ten_times_the_durable_prefix_needs_no_extra_resume_buffers() {
    let (short, long) = (peak(16), peak(160));
    eprintln!("resume peak for 16 and 160 chunks = {short} and {long} bytes");
    assert!(short < 512 * 1024);
    assert!(
        long <= short + 1024,
        "resume copied content or the digest list"
    );
}
