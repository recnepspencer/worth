//! Large relational bodies (`> MAX_PAGE_CHILDREN` chunks, including a full
//! 64 MiB `DecodeBudget::STORED` body) and large link lists (`> 16,384` links)
//! fold cleanly through bounded `LINK_GROUP` intermediate pages so every store
//! page stays within `MAX_PAGE_CHILDREN`, checkpoints, cold-reopens, and
//! transplants intact.

use std::collections::BTreeMap;

use worth_id::HomeId;
use worth_relational::{read_body, transplant, write_body, Pages};
use worth_store::{Durability, PageRef, RamDisk, RamMedia, Store, StoreConfig, MAX_PAGE_CHILDREN};

fn open_store(disk: &RamDisk, tag: u8) -> Store {
    let config = StoreConfig::new(HomeId::from_bytes([tag; 16]));
    Store::open(RamMedia::new(disk), config).unwrap().0
}

#[test]
fn sixty_four_mib_body_folds_through_link_groups_checkpoints_and_reopens_intact() {
    let disk = RamDisk::new();
    let store = open_store(&disk, 0x61);

    // 64 MiB body (67,108,864 B -> 16,481 chunks, strictly exceeding
    // MAX_PAGE_CHILDREN = 16,384) plus 3 trailing store links.
    let len = 64 * 1024 * 1024;
    assert!(len <= worth_value::DecodeBudget::STORED.bytes());
    let mut payload = vec![0u8; len];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = ((i.wrapping_mul(31) ^ (i >> 12)) & 0xff) as u8;
    }
    let extra_links: Vec<PageRef> = (0..3u8)
        .map(|i| store.pages().write(&[i; 32], &[]).unwrap())
        .collect();

    let root = write_body(store.pages(), &payload, &extra_links).unwrap();
    // Root itself must stay strictly bounded (<= MAX_PAGE_CHILDREN, here 5 LINK_GROUP pages).
    let root_children = store.pages().children(root).unwrap();
    assert!(root_children.len() <= MAX_PAGE_CHILDREN);
    assert!(
        root_children.len() < 16,
        "expected ~5 group pages, got {}",
        root_children.len()
    );

    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // Cold reopen and read back through both normal Pages and inspecting Pages.
    let reopened = open_store(&disk, 0x61);
    let pages = Pages::inspection(reopened.pages().clone(), 1, None);
    let (decoded, links) = read_body(&pages, root).unwrap();
    assert_eq!(decoded.len(), payload.len());
    assert_eq!(decoded, payload);
    assert_eq!(links, extra_links);

    // Transplant into a second store (backup/replica path) without decoding bodies.
    let dst_disk = RamDisk::new();
    let dst = open_store(&dst_disk, 0x62);
    let mut copied = BTreeMap::new();
    let dst_root = transplant(reopened.pages(), root, &mut copied, |bytes, kids| {
        Ok(dst.pages().write(bytes, kids)?)
    })
    .unwrap();
    drop(dst.commit(b"copy", Durability::StrictFullSync, ()).unwrap());
    dst.checkpoint(&[dst_root], dst.last_lsn()).unwrap();
    drop(dst);

    let dst_reopened = open_store(&dst_disk, 0x62);
    let dst_pages = Pages::inspection(dst_reopened.pages().clone(), 1, None);
    let (dst_decoded, dst_links) = read_body(&dst_pages, dst_root).unwrap();
    assert_eq!(dst_decoded, payload);
    assert_eq!(dst_links.len(), extra_links.len());
}

#[test]
fn small_body_with_more_than_max_page_children_links_checkpoints_and_reopens_intact() {
    let disk = RamDisk::new();
    let store = open_store(&disk, 0x63);
    let leaf = store.pages().write(b"linked-leaf", &[]).unwrap();
    let links = vec![leaf; MAX_PAGE_CHILDREN + 500];

    // Both small non-empty body and empty body with > MAX_PAGE_CHILDREN links must succeed.
    let r_nonempty = write_body(store.pages(), b"small-head-body", &links).unwrap();
    let r_empty = write_body(store.pages(), b"", &links).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store
        .checkpoint(&[r_nonempty, r_empty], store.last_lsn())
        .unwrap();
    drop(store);

    let reopened = open_store(&disk, 0x63);
    let pages = Pages::inspection(reopened.pages().clone(), 1, None);
    let (b1, l1) = read_body(&pages, r_nonempty).unwrap();
    assert_eq!(b1, b"small-head-body");
    assert_eq!(l1, links);
    let (b2, l2) = read_body(&pages, r_empty).unwrap();
    assert!(b2.is_empty());
    assert_eq!(l2, links);
}

#[test]
fn write_body_refuses_combined_refs_above_link_tree_cap_before_writing_any_page() {
    const MAX_TREE_LINKS: usize = 2 << 20;
    let disk = RamDisk::new();
    let store = open_store(&disk, 0x64);
    let leaf = store.pages().write(b"anchor", &[]).unwrap();
    assert_eq!(leaf.slot(), 0);

    // 1 non-empty chunk + MAX_TREE_LINKS trailing links = MAX_TREE_LINKS + 1 combined refs:
    // must be refused before allocating or writing a single chunk/group page.
    let too_many_links = vec![leaf; MAX_TREE_LINKS];
    let err = write_body(store.pages(), b"x", &too_many_links).unwrap_err();
    assert!(
        matches!(
            err,
            worth_relational::Error::Store(worth_store::Error::TooLarge { .. })
        ),
        "expected TooLarge refusal before writing pages, got {err:?}"
    );
    // Also refuse empty body with MAX_TREE_LINKS + 1 links before allocating any group page.
    let too_many_empty = vec![leaf; MAX_TREE_LINKS + 1];
    let err2 = write_body(store.pages(), b"", &too_many_empty).unwrap_err();
    assert!(
        matches!(
            err2,
            worth_relational::Error::Store(worth_store::Error::TooLarge { .. })
        ),
        "expected TooLarge refusal for empty body over link cap, got {err2:?}"
    );

    // Next write must still receive slot 1 (proving zero pages were allocated by either refusal),
    // and the store must checkpoint cleanly.
    let next = store.pages().write(b"healthy-after-refusal", &[]).unwrap();
    assert_eq!(
        next.slot(),
        1,
        "refused write_body must not allocate any page slots"
    );
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[leaf, next], store.last_lsn()).unwrap();
}

#[test]
fn malformed_packed_frames_cannot_expand_past_the_page_budget() {
    let store = open_store(&RamDisk::new(), 0x51);
    let pages = Pages::inspection(store.pages().clone(), u64::MAX, None);
    for length in [0u32, 4096, u32::MAX] {
        let mut bytes = vec![5, 0, 0, 0, 0, 0, 0, 0];
        bytes.extend(length.to_le_bytes());
        bytes.push(0);
        let page = store.pages().write(&bytes, &[]).unwrap();
        assert!(matches!(
            read_body(&pages, page),
            Err(worth_relational::Error::Corrupt("invalid packed page"))
        ));
    }
}

#[test]
fn the_first_overflow_byte_uses_only_one_more_slot_and_preserves_child_links() {
    let disk = RamDisk::new();
    let store = open_store(&disk, 0x52);
    let pages = store.pages();
    let reader = Pages::inspection(pages.clone(), 1, None);
    let child = pages.write(b"child", &[]).unwrap();
    let capacity = worth_store::MAX_PAGE_BYTES - 8;
    for (len, chunks) in [
        (capacity, 0),
        (capacity + 1, 1),
        (2 * capacity - 4, 1),
        (2 * capacity - 3, 2),
    ] {
        let body: Vec<_> = (0..len).map(|i| (i % 251) as u8).collect();
        let page = write_body(pages, &body, &[child]).unwrap();
        assert_eq!(pages.children(page).unwrap().len(), chunks + 1);
        assert_eq!(read_body(&reader, page).unwrap(), (body, vec![child]));
    }
}
