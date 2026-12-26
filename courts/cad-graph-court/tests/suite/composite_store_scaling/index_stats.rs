//! `WRSTPIX3` copy-on-write page-index statistics reader for `composite_store_scaling`.

use std::fs;
use std::path::Path;

/// Returns `(index_plus_blocks_bytes, slot_count, live_slots, free_slots, live_payload_bytes)`.
pub(super) fn page_index_stats(dir: &Path) -> (u64, u64, u64, u64, u64) {
    let mut indexes: Vec<_> = fs::read_dir(dir.join("pages"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("index-"))
        .collect();
    indexes.sort_by_key(|e| e.file_name());
    let bytes = fs::read(indexes.last().unwrap().path()).unwrap();
    assert_eq!(&bytes[..8], b"WRSTPIX3");
    let u64_at = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let u32_at = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let (count, arena, root_bid, height) = (
        u64_at(&bytes, 8),
        u64_at(&bytes, 56),
        u64_at(&bytes, 64),
        u32_at(&bytes, 88),
    );
    let blocks =
        fs::read(dir.join("pages").join(format!("blocks-{arena:016x}.dat"))).unwrap_or_default();
    let (mut live, mut free, mut payload, mut stack) = (0u64, 0u64, 0u64, vec![(root_bid, height)]);
    while let Some((bid, h)) = stack.pop() {
        if h == 0 || bid == u64::MAX {
            continue;
        }
        let blk = &blocks[usize::try_from(bid).unwrap() * 4096..][..4096];
        if h == 1 {
            assert_eq!(&blk[..4], b"WIBL");
            for i in 0..u32_at(blk, 4) as usize {
                let ls = u32_at(blk, 32 + i * 24 + 8);
                if ls & (1 << 31) == 0 {
                    free += 1;
                } else {
                    live += 1;
                    payload += u64::from(ls & !(1 << 31));
                }
            }
        } else {
            assert_eq!(&blk[..4], b"WIBI");
            let n = u16::from_le_bytes(blk[6..8].try_into().unwrap()) as usize;
            for i in 0..n {
                let child = u64_at(blk, 32 + i * 16);
                if child != u64::MAX {
                    stack.push((child, h - 1));
                }
            }
        }
    }
    (
        bytes.len() as u64 + blocks.len() as u64,
        count,
        live,
        free,
        payload,
    )
}
