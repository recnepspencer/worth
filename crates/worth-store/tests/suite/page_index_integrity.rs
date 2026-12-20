//! Adversarial `WRSTPIX2` hardening proofs:
//! - Blocker 4: O(1) cold open for 512-child high-fan-out manifest roots, plus
//!   malformed/oversized count headers rejected before allocation.
//! - Blocker 5: Demoting a former manifest root whose external child record is
//!   corrupted fails closed during checkpoint instead of copying corruption.
//! - Blocker 6: Valid-record substitution across child records and directory
//!   blocks fails CRC, and forged free-slot hints fail closed on allocation.
//! - Blocker 7: `u64::MAX` generation tail slot refuses truncation and never
//!   re-mints `(slot, u64::MAX)`.

use worth_store::{Durability, Error, Media, PageRef, RamDisk, RamMedia, Store};

use crate::{config, open_ram};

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

fn find_index(disk: &RamDisk) -> String {
    let base = RamMedia::new(disk)
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with("index-"))
        .expect("published index");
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
    // Cold open reads manifest + single <= 4 KiB WRSTPIX2 prefix (never 8 KiB+ child list).
    assert!(
        after_open.read_bytes <= 8192,
        "cold open read too much for 512-child root: {} B",
        after_open.read_bytes
    );
    assert_eq!(recovery.roots(), &[root]);
    // Lazy children read verifies authenticated external record and returns all 512 refs.
    assert_eq!(reopened.pages().children(root).unwrap(), children);
}

#[test]
fn malformed_and_oversized_wrstpix2_headers_fail_closed() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(42));
    let leaf = store.pages().write(b"leaf", &[]).unwrap();
    let root = store.pages().write(b"root", &[leaf]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let idx_name = find_index(&disk);
    let orig = read_all(&disk, &idx_name);
    let home = [42u8; 16];
    let idx_id = &orig[48..56];
    let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;

    // 1. Oversized root_count in header with valid header CRC -> rejected before loop.
    let mut bad_root_count = orig.clone();
    bad_root_count[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &bad_root_count[..56]]);
    bad_root_count[56..60].copy_from_slice(&hcrc.to_le_bytes());
    replace_file(&disk, &idx_name, &bad_root_count);
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(42)),
        Err(Error::Corrupt { .. })
    ));

    // 2. Forged hint_count = 65 (> MAX_INLINE_FREE_HINTS = 64) with valid roots & header CRC.
    let mut rbody = orig[60..60 + roots_bytes - 4].to_vec();
    let hc_pos = rbody.len() - 4;
    rbody[hc_pos..].copy_from_slice(&65u32.to_le_bytes());
    for i in 0..65u64 {
        rbody.extend_from_slice(&(i % 2).to_le_bytes());
        rbody.extend_from_slice(&1u64.to_le_bytes());
    }
    let rcrc = crc32c(&[b"WPIX2R\0\0", &home, idx_id, &rbody]);
    rbody.extend_from_slice(&rcrc.to_le_bytes());
    let mut forged_hints = orig[..60].to_vec();
    forged_hints[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
    let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &forged_hints[..56]]);
    forged_hints[56..60].copy_from_slice(&hcrc.to_le_bytes());
    forged_hints.extend_from_slice(&rbody);
    forged_hints.extend_from_slice(&orig[60 + roots_bytes..]);
    replace_file(&disk, &idx_name, &forged_hints);
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(42)),
        Err(Error::Corrupt { .. })
    ));

    // 3. Forged inline root child_count = 20 (> MAX_INLINE_ROOT_CHILDREN = 16) with valid CRCs.
    let mut bad_inline = orig.clone();
    let rsec = &mut bad_inline[60..60 + roots_bytes - 4];
    rsec[20..24].copy_from_slice(&20u32.to_le_bytes());
    let rcrc = crc32c(&[b"WPIX2R\0\0", &home, idx_id, rsec]);
    bad_inline[60 + roots_bytes - 4..60 + roots_bytes].copy_from_slice(&rcrc.to_le_bytes());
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

    // Corrupt ONLY the external children section at the end of WRSTPIX2 while
    // leaving the inline root copy intact.
    let idx_name = find_index(&disk);
    let mut bytes = read_all(&disk, &idx_name);
    let last = bytes.len() - 1;
    bytes[last] ^= 0x5A;
    replace_file(&disk, &idx_name, &bytes);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(43)).unwrap();
    // Demote `root` into an internal page under a new root `parent`.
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
    // Pad past 16 slots so directory has >= 2 full 8-entry blocks (b0 and b1).
    let mut pad = vec![m, n];
    for i in 0..14u8 {
        pad.push(store.pages().write(&[i; 32], &[]).unwrap());
    }
    let root = store.pages().write(b"top", &pad).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let idx_name = find_index(&disk);
    let orig = read_all(&disk, &idx_name);
    let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;
    let entries_off = 60 + roots_bytes;
    let slot_count = u64::from_le_bytes(orig[8..16].try_into().unwrap());
    let full_blocks = (slot_count / 8) as usize;
    let rem = (slot_count % 8) as usize;
    let dir_bytes = full_blocks * 196 + if rem == 0 { 0 } else { rem * 24 + 4 };
    let children_off = entries_off + dir_bytes;

    // 1. Swap M's and N's valid 20-byte child records in the children section.
    let mut swapped_children = orig.clone();
    let m_rec = orig[children_off..children_off + 20].to_vec();
    let n_rec = orig[children_off + 20..children_off + 40].to_vec();
    swapped_children[children_off..children_off + 20].copy_from_slice(&n_rec);
    swapped_children[children_off + 20..children_off + 40].copy_from_slice(&m_rec);
    replace_file(&disk, &idx_name, &swapped_children);
    let (s, _) = Store::open(RamMedia::new(&disk), config(44)).unwrap();
    assert!(matches!(s.pages().children(m), Err(Error::Corrupt { .. })));
    assert!(matches!(s.pages().children(n), Err(Error::Corrupt { .. })));
    drop(s);

    // 2. Swap valid directory block 0 (196 B) and valid directory block 1 (196 B).
    let mut swapped_blocks = orig.clone();
    let b0 = orig[entries_off..entries_off + 196].to_vec();
    let b1 = orig[entries_off + 196..entries_off + 392].to_vec();
    swapped_blocks[entries_off..entries_off + 196].copy_from_slice(&b1);
    swapped_blocks[entries_off + 196..entries_off + 392].copy_from_slice(&b0);
    replace_file(&disk, &idx_name, &swapped_blocks);
    // Opening pre-caches block 0 from the 4 KiB prefix and immediately rejects the swapped block!
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(44)),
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

    let idx_name = find_index(&disk);
    let orig = read_all(&disk, &idx_name);
    let home = [45u8; 16];
    let idx_id = &orig[48..56];
    let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;

    // Forge a valid-CRC roots section that lists LIVE slot `leaf.slot()` as a free hint.
    let mut rbody = orig[60..60 + roots_bytes - 4].to_vec();
    let hc_pos = rbody.len() - 4;
    rbody[hc_pos..].copy_from_slice(&1u32.to_le_bytes());
    rbody.extend_from_slice(&leaf.slot().to_le_bytes());
    rbody.extend_from_slice(&leaf.generation().to_le_bytes());
    let rcrc = crc32c(&[b"WPIX2R\0\0", &home, idx_id, &rbody]);
    rbody.extend_from_slice(&rcrc.to_le_bytes());

    let mut forged = orig[..60].to_vec();
    forged[24..32].copy_from_slice(&1u64.to_le_bytes()); // free_count = 1
    forged[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
    let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &forged[..56]]);
    forged[56..60].copy_from_slice(&hcrc.to_le_bytes());
    forged.extend_from_slice(&rbody);
    forged.extend_from_slice(&orig[60 + roots_bytes..]);
    replace_file(&disk, &idx_name, &forged);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(45)).unwrap();
    // Allocation must validate the free hint against the authoritative directory and refuse!
    let err = reopened
        .pages()
        .write(b"overwrite-attempt", &[])
        .unwrap_err();
    assert!(
        matches!(err, Error::Corrupt { .. }),
        "forged live free-hint must fail closed, got {err:?}"
    );
    // Live leaf remains completely intact.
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

    // Patch slot 1 in WRSTPIX2 directory (with valid block CRC) to be FREE at generation u64::MAX,
    // and update root's children to keep only slot 0 (or checkpoint retiring slot 2 -> slot 1 is tail!).
    let idx_name = find_index(&disk);
    let mut bytes = read_all(&disk, &idx_name);
    let home = [46u8; 16];
    let idx_id: [u8; 8] = bytes[48..56].try_into().unwrap();
    let roots_bytes = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let entries_off = 60 + roots_bytes;
    let e1 = entries_off + 24;
    bytes[e1..e1 + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    bytes[e1 + 8..e1 + 24].fill(0);
    let bcrc = crc32c(&[
        b"WPIX2B\0\0",
        &home,
        &idx_id,
        &0u64.to_le_bytes(),
        &bytes[entries_off..entries_off + 72],
    ]);
    bytes[entries_off + 72..entries_off + 76].copy_from_slice(&bcrc.to_le_bytes());
    bytes[24..32].copy_from_slice(&1u64.to_le_bytes());
    let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &bytes[..56]]);
    bytes[56..60].copy_from_slice(&hcrc.to_le_bytes());
    replace_file(&disk, &idx_name, &bytes);

    let (reopened, _) = Store::open(RamMedia::new(&disk), config(46)).unwrap();
    // Checkpoint keeping ONLY slot 0: slot 2 (gen 1) trims cleanly, advancing min_new_gen to 2,
    // while slot 1 (free at u64::MAX) MUST NOT be truncated (retained as permanently exhausted).
    drop(
        reopened
            .commit(b"c2", Durability::StrictFullSync, ())
            .unwrap(),
    );
    reopened.checkpoint(&[keep], reopened.last_lsn()).unwrap();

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
