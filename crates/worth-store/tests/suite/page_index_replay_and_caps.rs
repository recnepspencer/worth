//! Adversarial `WRSTPIX3` cap and cross-checkpoint replay proofs:
//! - Strict <= 4 KiB index-root cap (rejecting forged `roots_bytes = u32::MAX`
//!   before allocating), aggregate <= 128 inline-children decode enforcement,
//!   external child record byte cap before `Media::read_range`, and 150-root
//!   checkpoint cold-opening in one <= 4 KiB index read.
//! - Cross-checkpoint replay of a valid header (generation-floor downgrade)
//!   and a valid 4 KiB CoW block (stale `written_gen` / `block_id`) both fail
//!   closed with `Error::Corrupt`.

use worth_store::{Durability, Error, Media, PageRef, RamDisk, RamMedia, Store, MAX_PAGE_CHILDREN};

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
    assert!(
        after_open.read_bytes <= 8192,
        "150-root cold open read too much: {} B (ops={})",
        after_open.read_bytes,
        after_open.reads
    );
    assert_eq!(recovery.roots().len(), 150);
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

        let idx = find_page_file(&disk, "index-");
        let mut bytes = read_all(&disk, &idx);
        let home = [52u8; 16];
        bytes[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        resign_header(&mut bytes, &home);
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

        let idx = find_page_file(&disk, "index-");
        let orig = read_all(&disk, &idx);
        let blocks = read_all(&disk, &find_page_file(&disk, "blocks-"));
        let home = [53u8; 16];
        let idx_id: [u8; 8] = orig[48..56].try_into().unwrap();
        let mut rbody = Vec::new();
        for root in &roots {
            let slot = root.slot();
            let off = 32 + (slot as usize) * 24;
            rbody.extend_from_slice(&slot.to_le_bytes());
            rbody.extend_from_slice(&blocks[off..off + 24]);
            rbody.push(1);
            for leaf in &leaves {
                rbody.extend_from_slice(&leaf.to_bytes());
            }
        }
        rbody.extend_from_slice(&0u32.to_le_bytes()); // hint_count = 0
        let rcrc = crc32c(&[b"WPIX3R\0\0", &home, &idx_id, &rbody]);
        rbody.extend_from_slice(&rcrc.to_le_bytes());
        assert!(rbody.len() <= 4096 - HEADER_BYTES);

        let mut forged = orig[..HEADER_BYTES].to_vec();
        forged[32..36].copy_from_slice(&9u32.to_le_bytes());
        forged[36..40].copy_from_slice(&(rbody.len() as u32).to_le_bytes());
        resign_header(&mut forged, &home);
        forged.extend_from_slice(&rbody);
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

        let home = [54u8; 16];
        let bname = find_page_file(&disk, "blocks-");
        let mut blk = read_all(&disk, &bname);
        let block_id = blk[8..16].to_vec();
        let slot_group = blk[16..24].to_vec();
        let written_gen = blk[24..32].to_vec();
        // Set slot 0 (leaf) child_count = 20_000, child_offset = 0 inside leaf block 0.
        blk[32 + 12..32 + 16].copy_from_slice(&20_000u32.to_le_bytes());
        let bcrc = crc32c(&[
            b"WPIX3L\0\0",
            &home,
            &block_id,
            &slot_group,
            &written_gen,
            &blk[..BLOCK_BYTES - 4],
        ]);
        blk[BLOCK_BYTES - 4..BLOCK_BYTES].copy_from_slice(&bcrc.to_le_bytes());
        replace_file(&disk, &bname, &blk);

        let idx = find_page_file(&disk, "index-");
        let mut hdr = read_all(&disk, &idx);
        let need_children = 20_000u64 * 16 + 4;
        hdr[40..48].copy_from_slice(&need_children.to_le_bytes());
        resign_header(&mut hdr, &home);
        replace_file(&disk, &idx, &hdr);

        let (reopened, _) = Store::open(RamMedia::new(&disk), config(54)).unwrap();
        assert!(matches!(
            reopened.pages().read(leaf),
            Err(Error::Corrupt { .. })
        ));
    }
}

#[test]
fn cross_checkpoint_header_and_cow_block_replay_fails_closed() {
    // 1. Replay checkpoint 1's valid 96-byte header (min_new_gen = 1) into checkpoint 3
    //    (min_new_gen = 2, identical slot/roots layout) -> rejected by index_id + CRC.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(55));
        let r1 = store.pages().write(b"v1", &[]).unwrap();
        assert_eq!(r1.slot(), 0);
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r1], store.last_lsn()).unwrap();
        let ckpt1_bytes = read_all(&disk, &find_page_file(&disk, "index-"));

        let tail = store.pages().write(b"tail", &[]).unwrap();
        let r2 = store.pages().write(b"v2", &[tail]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        store.reclaim_pages(&[r2], store.last_lsn()).unwrap();
        let r3 = store.pages().write(b"v3", &[]).unwrap();
        assert_eq!(r3.slot(), 0);
        drop(store.commit(b"c3", Durability::StrictFullSync, ()).unwrap());
        store.reclaim_pages(&[r3], store.last_lsn()).unwrap();
        drop(store);

        let idx3_name = find_page_file(&disk, "index-");
        let mut ckpt3_bytes = read_all(&disk, &idx3_name);
        assert_eq!(ckpt1_bytes.len(), ckpt3_bytes.len());
        ckpt3_bytes[..HEADER_BYTES].copy_from_slice(&ckpt1_bytes[..HEADER_BYTES]);
        replace_file(&disk, &idx3_name, &ckpt3_bytes);
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(55)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 2. Replay checkpoint 1's valid 4 KiB CoW block 0 (marking slots 0..9 free) over
    //    checkpoint 2's CoW block 1 (where slot 0 is live at gen 2) -> rejected by
    //    `(block_id, written_gen)` domain CRC.
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(56));
        let mut leaves: Vec<PageRef> = (0..10)
            .map(|i| store.pages().write(&[i; 32], &[]).unwrap())
            .collect();
        let anchor = leaves.pop().unwrap();
        let r1 = store.pages().write(b"r1", &[anchor]).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.reclaim_pages(&[r1], store.last_lsn()).unwrap();
        let bname = find_page_file(&disk, "blocks-");
        let ckpt1_blk0 = read_all(&disk, &bname)[0..BLOCK_BYTES].to_vec();

        // Allocate live slot 0 at generation 2 and incremental-checkpoint 2 in same arena.
        let reused0 = store.pages().write(b"live-slot-0-gen-2", &[]).unwrap();
        assert_eq!((reused0.slot(), reused0.generation()), (0, 2));
        let r2 = store.pages().write(b"r2", &[anchor, reused0]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[r2], store.last_lsn()).unwrap();
        drop(store);

        let mut arena_bytes = read_all(&disk, &bname);
        assert!(arena_bytes.len() >= 2 * BLOCK_BYTES);
        // Overwrite checkpoint 2's CoW block (block_id = 1) with checkpoint 1's valid block 0.
        arena_bytes[BLOCK_BYTES..2 * BLOCK_BYTES].copy_from_slice(&ckpt1_blk0);
        replace_file(&disk, &bname, &arena_bytes);
        let (reopened, _) = Store::open(RamMedia::new(&disk), config(56)).unwrap();
        assert!(matches!(
            reopened.pages().read(reused0),
            Err(Error::Corrupt { .. })
        ));
    }
}

#[test]
fn page_write_refuses_children_above_cap_and_checkpoints_exact_cap_cleanly() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(57));
    let leaf = store.pages().write(b"shared-leaf", &[]).unwrap();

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
