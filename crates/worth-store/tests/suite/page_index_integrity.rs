//! Adversarial `WRSTPIX3` CoW index hardening proofs:
//! - O(1) cold open for 512-child high-fan-out manifest roots, plus
//!   malformed/oversized count headers rejected before allocation.
//! - Demoting a former manifest root whose external child record is corrupted
//!   fails closed during checkpoint instead of silently losing corruption.
//! - Valid-record substitution across child records and 4 KiB CoW blocks fails
//!   CRC, and forged free-slot hints fail closed on allocation.
//! - `u64::MAX` generation tail slot refuses truncation and never re-mints
//!   `(slot, u64::MAX)`.

use worth_store::{Durability, Error, Media, PageRef, RamDisk, RamMedia, Store};

use crate::{config, open_ram};

const HEADER_BYTES: usize = 96;
const BLOCK_BYTES: usize = 4096;

fn crc32c(slices: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for slice in slices {
        for &byte in *slice {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(crc & 1));
            }
        }
    }
    !crc
}

fn find_page_file(disk: &RamDisk, prefix: &str) -> String {
    let base = RamMedia::new(disk)
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with(prefix))
        .unwrap_or_else(|| panic!("missing pages/{prefix}*"));
    format!("pages/{base}")
}

fn read_all(disk: &RamDisk, name: &str) -> Vec<u8> {
    let m = RamMedia::new(disk);
    let len = m.stat(name).unwrap().unwrap() as usize;
    m.read_range(name, 0, len).unwrap()
}

fn replace_file(disk: &RamDisk, name: &str, bytes: &[u8]) {
    let m = RamMedia::new(disk);
    m.truncate(name, 0).unwrap();
    m.write_at(name, 0, bytes).unwrap();
}

fn resign_header(buf: &mut [u8], home: &[u8; 16]) {
    let hcrc = crc32c(&[b"WPIX3H\0\0", home, &buf[..HEADER_BYTES - 4]]);
    buf[HEADER_BYTES - 4..HEADER_BYTES].copy_from_slice(&hcrc.to_le_bytes());
}

#[test]
fn high_fanout_512_child_root_opens_in_one_4k_read_and_resolves_lazily() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(41));
    let children: Vec<PageRef> = (0..512)
        .map(|i| store.pages().write(&[(i & 0xff) as u8; 64], &[]).unwrap())
        .collect();
    let root = store.pages().write(b"wide-root", &children).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let media = RamMedia::new(&disk);
    let observer = media.observer();
    let (reopened, recovery) = Store::open(media, config(41)).unwrap();
    let after_open = observer.snapshot();
    assert!(
        after_open.read_bytes <= 8192,
        "cold open read too much for 512-child root: {} B",
        after_open.read_bytes
    );
    assert_eq!(recovery.roots(), &[root]);
    assert_eq!(reopened.pages().children(root).unwrap(), children);
}

#[test]
fn malformed_and_oversized_wrstpix3_headers_fail_closed() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(42));
    let leaf = store.pages().write(b"leaf", &[]).unwrap();
    let root = store.pages().write(b"root", &[leaf]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let idx_name = find_page_file(&disk, "index-");
    let orig = read_all(&disk, &idx_name);
    let home = [42u8; 16];
    let idx_id = &orig[48..56];
    let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;

    // 1. Oversized root_count in header with valid header CRC -> rejected before loop.
    let mut bad_root_count = orig.clone();
    bad_root_count[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    resign_header(&mut bad_root_count, &home);
    replace_file(&disk, &idx_name, &bad_root_count);
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(42)),
        Err(Error::Corrupt { .. })
    ));

    // 2. Forged hint_count = 65 (> MAX_INLINE_FREE_HINTS = 64) with valid roots & header CRC.
    let mut rbody = orig[HEADER_BYTES..HEADER_BYTES + roots_bytes - 4].to_vec();
    let hc_pos = rbody.len() - 4;
    rbody[hc_pos..].copy_from_slice(&65u32.to_le_bytes());
    for i in 0..65u64 {
        rbody.extend_from_slice(&(i % 2).to_le_bytes());
        rbody.extend_from_slice(&1u64.to_le_bytes());
    }
    let rcrc = crc32c(&[b"WPIX3R\0\0", &home, idx_id, &rbody]);
    rbody.extend_from_slice(&rcrc.to_le_bytes());
    let mut forged_hints = orig[..HEADER_BYTES].to_vec();
    forged_hints[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
    resign_header(&mut forged_hints, &home);
    forged_hints.extend_from_slice(&rbody);
    replace_file(&disk, &idx_name, &forged_hints);
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(42)),
        Err(Error::Corrupt { .. })
    ));

    // 3. Forged inline root child_count = 20 (> MAX_INLINE_ROOT_CHILDREN = 16) with valid CRCs.
    let mut bad_inline = orig.clone();
    let rsec = &mut bad_inline[HEADER_BYTES..HEADER_BYTES + roots_bytes - 4];
    rsec[20..24].copy_from_slice(&20u32.to_le_bytes());
    let rcrc = crc32c(&[b"WPIX3R\0\0", &home, idx_id, rsec]);
    bad_inline[HEADER_BYTES + roots_bytes - 4..HEADER_BYTES + roots_bytes]
        .copy_from_slice(&rcrc.to_le_bytes());
    replace_file(&disk, &idx_name, &bad_inline);
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(42)),
        Err(Error::Corrupt { .. })
    ));
}

#[test]
fn demoting_root_with_corrupted_external_children_fails_checkpoint_closed() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(43));
    let leaf = store.pages().write(b"leaf-a", &[]).unwrap();
    let root = store.pages().write(b"root-a", &[leaf]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // Corrupt ONLY the external children file while leaving the inline root copy intact.
    let cname = find_page_file(&disk, "children-");
    let mut bytes = read_all(&disk, &cname);
    let last = bytes.len() - 1;
    bytes[last] ^= 0x5A;
    replace_file(&disk, &cname, &bytes);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(43)).unwrap();
    let parent = reopened.pages().write(b"parent", &[root]).unwrap();
    drop(
        reopened
            .commit(b"c2", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let err = reopened
        .checkpoint(&[parent], reopened.last_lsn())
        .unwrap_err();
    assert!(
        matches!(err, Error::Corrupt { .. }),
        "checkpoint must refuse corrupted external children of demoted root, got {err:?}"
    );
}

#[test]
fn valid_record_substitution_across_children_and_blocks_fails_crc() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(44));
    let a = store.pages().write(b"leaf-a", &[]).unwrap();
    let b = store.pages().write(b"leaf-b", &[]).unwrap();
    // Two internal pages M and N, each with 1 child (20-byte external child records).
    let m = store.pages().write(b"node-m", &[a]).unwrap();
    let n = store.pages().write(b"node-n", &[b]).unwrap();
    // Pad past 128 slots so the CoW tree has >= 2 full 4 KiB leaf blocks (block 0 and block 1).
    let mut pad = vec![m, n];
    for i in 0..140u16 {
        pad.push(
            store
                .pages()
                .write(&i.to_le_bytes().repeat(16), &[])
                .unwrap(),
        );
    }
    let root = store.pages().write(b"top", &pad).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // 1. Swap M's and N's valid 20-byte child records in children-<arena>.dat.
    let cname = find_page_file(&disk, "children-");
    let orig_c = read_all(&disk, &cname);
    let mut swapped_c = orig_c.clone();
    swapped_c[0..20].copy_from_slice(&orig_c[20..40]);
    swapped_c[20..40].copy_from_slice(&orig_c[0..20]);
    replace_file(&disk, &cname, &swapped_c);
    let (s, _) = Store::open(RamMedia::new(&disk), config(44)).unwrap();
    assert!(matches!(s.pages().children(m), Err(Error::Corrupt { .. })));
    assert!(matches!(s.pages().children(n), Err(Error::Corrupt { .. })));
    drop(s);
    replace_file(&disk, &cname, &orig_c);

    // 2. Swap valid 4 KiB leaf block 0 (slots 0..127) and valid leaf block 1 (slots 128..255).
    let bname = find_page_file(&disk, "blocks-");
    let orig_b = read_all(&disk, &bname);
    let mut swapped_b = orig_b.clone();
    swapped_b[0..BLOCK_BYTES].copy_from_slice(&orig_b[BLOCK_BYTES..2 * BLOCK_BYTES]);
    swapped_b[BLOCK_BYTES..2 * BLOCK_BYTES].copy_from_slice(&orig_b[0..BLOCK_BYTES]);
    replace_file(&disk, &bname, &swapped_b);
    let (s, _) = Store::open(RamMedia::new(&disk), config(44)).unwrap();
    assert!(matches!(s.pages().read(a), Err(Error::Corrupt { .. })));
    assert!(matches!(
        s.pages().read(pad[130]),
        Err(Error::Corrupt { .. })
    ));
}

#[test]
fn forged_free_slot_hint_pointing_to_live_slot_fails_closed_on_allocate() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(45));
    let leaf = store.pages().write(b"live-leaf", &[]).unwrap();
    let root = store.pages().write(b"root", &[leaf]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let idx_name = find_page_file(&disk, "index-");
    let orig = read_all(&disk, &idx_name);
    let home = [45u8; 16];
    let idx_id = &orig[48..56];
    let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;

    // Forge a valid-CRC roots section that lists LIVE slot `leaf.slot()` as a free hint.
    let mut rbody = orig[HEADER_BYTES..HEADER_BYTES + roots_bytes - 4].to_vec();
    let hc_pos = rbody.len() - 4;
    rbody[hc_pos..].copy_from_slice(&1u32.to_le_bytes());
    rbody.extend_from_slice(&leaf.slot().to_le_bytes());
    rbody.extend_from_slice(&leaf.generation().to_le_bytes());
    let rcrc = crc32c(&[b"WPIX3R\0\0", &home, idx_id, &rbody]);
    rbody.extend_from_slice(&rcrc.to_le_bytes());

    let mut forged = orig[..HEADER_BYTES].to_vec();
    forged[24..32].copy_from_slice(&1u64.to_le_bytes()); // free_count = 1
    forged[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
    resign_header(&mut forged, &home);
    forged.extend_from_slice(&rbody);
    replace_file(&disk, &idx_name, &forged);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(45)).unwrap();
    let err = reopened
        .pages()
        .write(b"overwrite-attempt", &[])
        .unwrap_err();
    assert!(
        matches!(err, Error::Corrupt { .. }),
        "forged live free-hint must fail closed, got {err:?}"
    );
    assert_eq!(&*reopened.pages().read(leaf).unwrap(), b"live-leaf");
}

#[test]
fn u64_max_tail_slot_is_never_truncated_or_reminted() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(46));
    let keep = store.pages().write(b"keep-slot-0", &[]).unwrap();
    let tail = store.pages().write(b"tail-slot-1", &[]).unwrap();
    assert_eq!((keep.slot(), tail.slot()), (0, 1));
    let root = store.pages().write(b"root-slot-2", &[keep, tail]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // Patch slot 1 in leaf block 0 (with valid WIBL CRC) to be FREE at generation u64::MAX.
    let home = [46u8; 16];
    let bname = find_page_file(&disk, "blocks-");
    let mut blk = read_all(&disk, &bname);
    let block_id = &blk[8..16].to_vec();
    let slot_group = &blk[16..24].to_vec();
    let written_gen = &blk[24..32].to_vec();
    let e1 = 32 + 24; // slot 1 entry inside WIBL block 0
    blk[e1..e1 + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    blk[e1 + 8..e1 + 24].fill(0);
    let bcrc = crc32c(&[
        b"WPIX3L\0\0",
        &home,
        block_id,
        slot_group,
        written_gen,
        &blk[..BLOCK_BYTES - 4],
    ]);
    blk[BLOCK_BYTES - 4..BLOCK_BYTES].copy_from_slice(&bcrc.to_le_bytes());
    replace_file(&disk, &bname, &blk);

    let idx_name = find_page_file(&disk, "index-");
    let mut hdr = read_all(&disk, &idx_name);
    hdr[24..32].copy_from_slice(&1u64.to_le_bytes());
    resign_header(&mut hdr, &home);
    replace_file(&disk, &idx_name, &hdr);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(46)).unwrap();
    drop(
        reopened
            .commit(b"c2", Durability::StrictFullSync, ())
            .unwrap(),
    );
    reopened
        .reclaim_pages(&[keep], reopened.last_lsn())
        .unwrap();

    // `slots.dat` must keep slot 0 and exhausted slot 1 (2 * 4096 = 8192 B), truncating slot 2.
    let slots_len = RamMedia::new(&disk)
        .stat("pages/slots.dat")
        .unwrap()
        .unwrap();
    assert_eq!(
        slots_len,
        2 * 4096,
        "must retain u64::MAX exhausted tail slot 1"
    );

    // Subsequent allocations MUST extend to slot 2+ and NEVER re-mint (1, u64::MAX).
    for i in 0..4u8 {
        let p = reopened.pages().write(&[i; 16], &[]).unwrap();
        assert_ne!(
            p.slot(),
            1,
            "exhausted u64::MAX slot 1 must never be reused"
        );
        assert_ne!((p.slot(), p.generation()), (1, u64::MAX));
    }
    assert_eq!(&*reopened.pages().read(keep).unwrap(), b"keep-slot-0");
}
