use super::*;

fn stamp() -> PersistedMultikeyIndexStamp {
    PersistedMultikeyIndexStamp {
        basis_version: 5,
        branch_incarnation: 2,
        branch_lineage: [3; 32],
        domain_identity: "search".into(),
        domain_version: 1,
    }
}

fn authority() -> AuthorityReopenContext {
    AuthorityReopenContext {
        expected_incarnation: 2,
        expected_lineage: [3; 32],
        expected_domain_identity: "search".into(),
        expected_domain_version: 1,
        authoritative_data_basis: 5,
    }
}

#[test]
fn small_lists_share_pages_and_a_large_list_spans_bounded_pages() {
    let index = MultikeyPostingIndex::rebuild((1..=4500).map(|offset| {
        let terms = if offset == 1 {
            [(1, 1), (2, 2), (9, u64::MAX), (20, 1)].as_slice()
        } else {
            [(9, u64::MAX)].as_slice()
        };
        (u64::MAX - 4500 + offset, terms, u64::MAX)
    }));
    let root = seal_persisted_pages(&index, stamp()).unwrap();
    assert!(root.posting_pages.len() > 1);
    assert!(root.posting_pages.iter().all(|page| page.len() <= 65_536));
    let first_page =
        &root.manifest.posting_headers[..root.manifest.posting_directory[0].block_count as usize];
    assert_eq!(
        [first_page[0].key, first_page[1].key, first_page[2].key],
        [1, 2, 9]
    );
    let first_later_page = &root.manifest.posting_headers[first_page.len()];
    assert_eq!(first_later_page.key, 9);
    assert!(first_later_page.block_ordinal > 0);

    let bytes = root.encode().unwrap();
    let persisted = PersistedMultikeyIndexRoot::decode(&bytes).unwrap();
    let PersistedIndexReopenOutcome::Ready(reopened) =
        reopen_persisted_pages(&authority(), Some(&persisted), &[])
    else {
        panic!("valid packed posting pages were refused");
    };
    assert_eq!(reopened, index);
    let resealed = seal_persisted_pages(&reopened, stamp()).unwrap();
    assert_eq!(resealed.encode().unwrap(), bytes);
}

#[test]
fn encoded_image_carries_page_bodies_as_binary_strings() {
    let rows: Vec<_> = (1..=6000u64)
        .map(|row| [(row % 7, row), (u64::MAX - row % 3, u64::MAX)])
        .collect();
    let index = MultikeyPostingIndex::rebuild(
        (1..)
            .zip(&rows)
            .map(|(row, terms)| (u64::MAX - row, terms.as_slice(), u64::MAX - row)),
    );
    let root = seal_persisted_pages(&index, stamp()).unwrap();
    let bodies: Vec<_> = root.docs_pages.iter().chain(&root.posting_pages).collect();
    assert!(bodies.len() > 4, "the image spans several pages");
    let body_bytes: usize = bodies.iter().map(|page| page.len()).sum();
    // High row ids and term frequencies make most body bytes >= 0x80, which
    // an integer-sequence encoding would spend two bytes on.
    let high = bodies
        .iter()
        .flat_map(|page| page.iter())
        .filter(|byte| **byte >= 0x80);
    assert!(high.count() * 3 > body_bytes);

    let encoded = root.encode().unwrap();
    let manifest = rmp_serde::to_vec(&root.manifest).unwrap().len();
    // Two list headers, then one binary header (at most 5 bytes) per body.
    let ceiling = 1 + manifest + 2 * 5 + body_bytes + 5 * bodies.len();
    assert!(encoded.len() <= ceiling, "{} > {ceiling}", encoded.len());
    assert_eq!(encoded.capacity(), encoded.len());
    assert_eq!(PersistedMultikeyIndexRoot::decode(&encoded).unwrap(), root);
}

#[test]
fn empty_index_seals_and_reopens_without_pages() {
    let index = MultikeyPostingIndex::<u32, u64>::new();
    let root = seal_persisted_pages(&index, stamp()).unwrap();
    assert!(root.posting_pages.is_empty());
    assert!(root.docs_pages.is_empty());
    assert_eq!(
        reopen_persisted_pages(&authority(), Some(&root), &[]),
        PersistedIndexReopenOutcome::Ready(index),
    );
}

#[test]
fn packed_page_routing_is_committed_and_must_consume_every_frame() {
    let index = MultikeyPostingIndex::rebuild([(1u64, [(1u32, 1), (2, 1)].as_slice(), 2)]);
    let root = seal_persisted_pages(&index, stamp()).unwrap();
    assert_eq!(root.posting_pages.len(), 1);
    let mut misrouted = root.clone();
    misrouted.manifest.posting_directory[0].block_count = 1;
    assert!(!misrouted.manifest.admits(&authority()));

    // A valid digest alone cannot admit a page with unclaimed frames.
    let mut trailing = root.clone();
    trailing.posting_pages[0].extend_from_within(..);
    trailing.manifest.posting_directory[0].sha256 =
        Sha256::digest(&trailing.posting_pages[0]).into();
    trailing.manifest.root_digest = trailing.manifest.compute_root_digest().unwrap();
    assert!(trailing.manifest.admits(&authority()));
    assert_eq!(
        reopen_persisted_pages(&authority(), Some(&trailing), &[]),
        PersistedIndexReopenOutcome::Rebuilding,
    );

    // A valid page digest cannot substitute for a missing physical body.
    let mut missing = root;
    missing.posting_pages.clear();
    assert_eq!(
        reopen_persisted_pages(&authority(), Some(&missing), &[]),
        PersistedIndexReopenOutcome::Rebuilding,
    );
}

#[test]
fn retired_manifest_format_is_refused() {
    // The old tuple started with the authority stamp and carried no format tag.
    let root = seal_persisted_pages(&MultikeyPostingIndex::<u32, u64>::new(), stamp()).unwrap();
    let empty = [(); 0];
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.multikey-root.v1\0");
    rmp_serde::encode::write(&mut hash, &(&root.manifest.stamp, empty, empty)).unwrap();
    let digest: [u8; 32] = hash.finalize().into();
    let old_manifest = (&root.manifest.stamp, empty, empty, digest);
    let old_root = rmp_serde::to_vec(&(old_manifest, empty, empty)).unwrap();
    assert!(rmp_serde::from_slice::<PersistedMultikeyIndexRoot<u32, u64>>(&old_root).is_err());

    let mut unsupported = root;
    unsupported.manifest.format_version = 1;
    unsupported.manifest.root_digest = unsupported.manifest.compute_root_digest().unwrap();
    assert_eq!(
        reopen_persisted_pages(&authority(), Some(&unsupported), &[]),
        PersistedIndexReopenOutcome::Rebuilding,
    );
}
