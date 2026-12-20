//! Adversarial `WRSTPIX2` cap and cross-checkpoint replay proofs:
//! - Blocker 4: strict <= 4 KiB prefix cap (rejecting forged `roots_bytes = u32::MAX`
//!   before allocating), aggregate <= 128 inline-children decode enforcement,
//!   external child record byte cap before `Media::read_range`, and 150-root
//!   checkpoint cold-opening in one <= 4 KiB index read.
//! - Blocker 6: cross-checkpoint replay of a valid header (generation-floor
//!   downgrade) and a valid directory block (stale free slots) both fail closed
//!   with `Error::Corrupt`.

use worth_store::{Durability, Error, Media, PageRef, RamDisk, RamMedia, Store, MAX_PAGE_CHILDREN};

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
fn hundred_fifty_root_checkpoint_cold_opens_in_single_4k_index_read() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(51));
    let roots: Vec<PageRef> = (0..150)
        .map(|i| store.pages().write(&[(i & 0xff) as u8; 48], &[]).unwrap())
        .collect();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&roots, store.last_lsn()).unwrap();
    drop(store);

    let media = RamMedia::new(&disk);
    let observer = media.observer();
    let (reopened, recovery) = Store::open(media, config(51)).unwrap();
    let after_open = observer.snapshot();
    // Manifest (~2.5 KiB for 150 roots) + single <= 4 KiB WRSTPIX2 prefix read.
    assert!(
        after_open.read_bytes <= 8192,
        "150-root cold open read too much: {} B (ops={})",
        after_open.read_bytes,
        after_open.reads
    );
    assert_eq!(recovery.roots().len(), 150);
    // Every root — both inline and lazily resolved overflow roots — reads intact.
    for (i, &root) in roots.iter().enumerate() {
        let data = reopened.pages().read(root).unwrap();
        assert_eq!(&*data, &[(i & 0xff) as u8; 48]);
    }
}

#[test]
fn oversized_roots_bytes_and_aggregate_inline_children_and_child_cap_fail_closed() {
    // 1. Forged roots_bytes = u32::MAX (exceeding 4 KiB prefix cap) -> rejected before read/alloc.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(52));
        let root = store.pages().write(b"r", &[]).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root], store.last_lsn()).unwrap();
        drop(store);

        let idx = find_index(&disk);
        let mut bytes = read_all(&disk, &idx);
        let home = [52u8; 16];
        bytes[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &bytes[..56]]);
        bytes[56..60].copy_from_slice(&hcrc.to_le_bytes());
        replace_file(&disk, &idx, &bytes);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(52)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 2. Aggregate > 128 inline children across 9 roots (9 * 16 = 144 > 128) with valid CRCs.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(53));
        let leaves: Vec<PageRef> = (0..16)
            .map(|i| store.pages().write(&[i; 16], &[]).unwrap())
            .collect();
        let roots: Vec<PageRef> = (0..9)
            .map(|i| store.pages().write(&[i; 16], &leaves).unwrap())
            .collect();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&roots, store.last_lsn()).unwrap();
        drop(store);

        let idx = find_index(&disk);
        let orig = read_all(&disk, &idx);
        let home = [53u8; 16];
        let idx_id: [u8; 8] = orig[48..56].try_into().unwrap();
        let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;
        // Rebuild roots section with ALL 9 roots marked inline=1 (144 total > 128).
        let entries_off = 60 + roots_bytes;
        let mut rbody = Vec::new();
        for root in &roots {
            let slot = root.slot();
            let block = (slot / 8) as usize;
            let in_block = (slot % 8) as usize;
            let off = entries_off + block * 196 + in_block * 24;
            rbody.extend_from_slice(&slot.to_le_bytes());
            rbody.extend_from_slice(&orig[off..off + 24]);
            rbody.push(1);
            for leaf in &leaves {
                rbody.extend_from_slice(&leaf.to_bytes());
            }
        }
        rbody.extend_from_slice(&0u32.to_le_bytes()); // hint_count = 0
        let rcrc = crc32c(&[b"WPIX2R\0\0", &home, &idx_id, &rbody]);
        rbody.extend_from_slice(&rcrc.to_le_bytes());
        assert!(rbody.len() <= 4036);

        let mut forged = orig[..60].to_vec();
        forged[32..36].copy_from_slice(&9u32.to_le_bytes());
        forged[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
        let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &forged[..56]]);
        forged[56..60].copy_from_slice(&hcrc.to_le_bytes());
        forged.extend_from_slice(&rbody);
        forged.extend_from_slice(&orig[entries_off..]);
        replace_file(&disk, &idx, &forged);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(53)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 3. Forged external child_count = 20_000 (> MAX_PAGE_CHILDREN = 16_384) rejected on decode.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(54));
        let leaf = store.pages().write(b"leaf", &[]).unwrap();
        let root = store.pages().write(b"root", &[leaf]).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root], store.last_lsn()).unwrap();
        drop(store);

        let idx = find_index(&disk);
        let orig = read_all(&disk, &idx);
        let home = [54u8; 16];
        let idx_id: [u8; 8] = orig[48..56].try_into().unwrap();
        let roots_bytes = u32::from_le_bytes(orig[36..40].try_into().unwrap()) as usize;
        let entries_off = 60 + roots_bytes;
        let mut forged = orig.clone();
        // Set slot 0 (leaf) child_count = 20_000, child_offset = 0 in directory block 0.
        forged[entries_off + 12..entries_off + 16].copy_from_slice(&20_000u32.to_le_bytes());
        let block_body_len = 2 * 24;
        let bcrc = crc32c(&[
            b"WPIX2B\0\0",
            &home,
            &idx_id,
            &0u64.to_le_bytes(),
            &forged[entries_off..entries_off + block_body_len],
        ]);
        forged[entries_off + block_body_len..entries_off + block_body_len + 4]
            .copy_from_slice(&bcrc.to_le_bytes());
        // Pad children_bytes to match 20_000 * 16 + 4 so header length check passes.
        let need_children = 20_000u64 * 16 + 4;
        let cur_children = u64::from_le_bytes(forged[40..48].try_into().unwrap());
        forged.resize(forged.len() + (need_children - cur_children) as usize, 0);
        forged[40..48].copy_from_slice(&need_children.to_le_bytes());
        let hcrc = crc32c(&[b"WPIX2H\0\0", &home, &forged[..56]]);
        forged[56..60].copy_from_slice(&hcrc.to_le_bytes());
        replace_file(&disk, &idx, &forged);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(54)),
            Err(Error::Corrupt { .. })
        ));
    }
}

#[test]
fn cross_checkpoint_header_and_directory_block_replay_fails_closed() {
    // 1. Replay checkpoint 1's valid 60-byte header (min_new_gen = 1) into checkpoint 3
    //    (min_new_gen = 2, identical slot/roots/children layout) -> rejected by index_id + CRC.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(55));
        let r1 = store.pages().write(b"v1", &[]).unwrap();
        assert_eq!(r1.slot(), 0);
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r1], store.last_lsn()).unwrap();
        let ckpt1_bytes = read_all(&disk, &find_index(&disk));

        // Checkpoint 2 extends past slot 0, then checkpoint 3 reuses slot 0 and trims the
        // tail -> identical file length & slot_count = 1, but min_new_gen = 2 instead of 1!
        let tail = store.pages().write(b"tail", &[]).unwrap();
        let r2 = store.pages().write(b"v2", &[tail]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r2], store.last_lsn()).unwrap();
        let r3 = store.pages().write(b"v3", &[]).unwrap();
        assert_eq!(r3.slot(), 0);
        drop(store.commit(b"c3", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r3], store.last_lsn()).unwrap();
        drop(store);

        let idx3_name = find_index(&disk);
        let mut ckpt3_bytes = read_all(&disk, &idx3_name);
        assert_eq!(ckpt1_bytes.len(), ckpt3_bytes.len());
        // Overwrite checkpoint 3's valid 60-byte header with checkpoint 1's valid header.
        ckpt3_bytes[..60].copy_from_slice(&ckpt1_bytes[..60]);
        replace_file(&disk, &idx3_name, &ckpt3_bytes);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(55)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 2. Replay checkpoint 1's valid directory block 0 (marking slots 0..7 free) into
    //    checkpoint 2 (where slot 0 is live at generation 2) -> rejected by index_id CRC.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(56));
        let mut leaves: Vec<PageRef> = (0..10)
            .map(|i| store.pages().write(&[i; 32], &[]).unwrap())
            .collect();
        let anchor = leaves.pop().unwrap();
        let r1 = store.pages().write(b"r1", &[anchor]).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        // Checkpoint 1 retires slots 0..9 -> directory block 0 (slots 0..7) is ALL FREE!
        store.checkpoint(&[r1], store.last_lsn()).unwrap();
        let ckpt1_bytes = read_all(&disk, &find_index(&disk));
        let rb1 = u32::from_le_bytes(ckpt1_bytes[36..40].try_into().unwrap()) as usize;
        let block0_ckpt1 = ckpt1_bytes[60 + rb1..60 + rb1 + 196].to_vec();

        // Allocate live slot 0 at generation 2 and checkpoint 2 keeping slot 0 + anchor.
        let reused0 = store.pages().write(b"live-slot-0-gen-2", &[]).unwrap();
        assert_eq!((reused0.slot(), reused0.generation()), (0, 2));
        let r2 = store.pages().write(b"r2", &[anchor, reused0]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r2], store.last_lsn()).unwrap();
        drop(store);

        let idx2_name = find_index(&disk);
        let mut ckpt2_bytes = read_all(&disk, &idx2_name);
        let rb2 = u32::from_le_bytes(ckpt2_bytes[36..40].try_into().unwrap()) as usize;
        ckpt2_bytes[60 + rb2..60 + rb2 + 196].copy_from_slice(&block0_ckpt1);
        replace_file(&disk, &idx2_name, &ckpt2_bytes);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(56)),
            Err(Error::Corrupt { .. })
        ));
    }
}

#[test]
fn page_write_refuses_children_above_cap_and_checkpoints_exact_cap_cleanly() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(57));
    let leaf = store.pages().write(b"shared-leaf", &[]).unwrap();

    // 16,385 child refs must be refused at write admission, leaving store healthy.
    let too_many = vec![leaf; MAX_PAGE_CHILDREN + 1];
    let err = store
        .pages()
        .write(b"over-cap-root", &too_many)
        .unwrap_err();
    assert!(
        matches!(err, Error::TooLarge { .. }),
        "expected TooLarge at write admission for {} children, got {err:?}",
        too_many.len()
    );

    // 16,384 child refs (exact cap) must write, checkpoint, and cold-reopen cleanly.
    let exact = vec![leaf; MAX_PAGE_CHILDREN];
    let root = store.pages().write(b"exact-cap-root", &exact).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    let (reopened, rec) = Store::open(RamMedia::new(&disk), config(57)).unwrap();
    assert_eq!(rec.roots(), &[root]);
    assert_eq!(&*reopened.pages().read(root).unwrap(), b"exact-cap-root");
    let kids = reopened.pages().children(root).unwrap();
    assert_eq!(kids.len(), MAX_PAGE_CHILDREN);
    assert!(kids.iter().all(|&p| p == leaf));
}

#[test]
fn post_checkpoint_warm_reads_do_not_issue_redundant_index_io() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    let observer = media.observer();
    let (store, _) = Store::open(media, config(58)).unwrap();
    let leaf = store.pages().write(b"leaf-warm", &[]).unwrap();
    let mid = store.pages().write(b"mid-warm", &[leaf]).unwrap();
    let root = store.pages().write(b"root-warm", &[mid]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();

    // Immediately after checkpoint, reading warm resident frames and their
    // children must hit the seeded O(1) index caches with zero media reads.
    let before = observer.snapshot();
    assert_eq!(&*store.pages().read(root).unwrap(), b"root-warm");
    assert_eq!(&*store.pages().read(mid).unwrap(), b"mid-warm");
    assert_eq!(&*store.pages().read(leaf).unwrap(), b"leaf-warm");
    assert_eq!(store.pages().children(root).unwrap(), vec![mid]);
    assert_eq!(store.pages().children(mid).unwrap(), vec![leaf]);
    assert_eq!(store.pages().children(leaf).unwrap(), Vec::new());
    let after = observer.snapshot();
    assert_eq!(
        after.reads, before.reads,
        "post-checkpoint warm reads issued redundant index I/O"
    );
}
