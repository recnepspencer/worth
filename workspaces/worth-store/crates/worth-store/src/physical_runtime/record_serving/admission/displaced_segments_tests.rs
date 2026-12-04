use std::collections::BTreeSet;

use worth_store_physical_format::{
    DurablePhysicalRootManifest, ManifestBlockReference, PersistedRecordIdentity,
    PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId, PhysicalSegmentId,
    SegmentGenerationCell, SegmentManifestBlockReference, SegmentPageKey,
};

use super::collect_segment_candidates;

fn record_id(value: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([0x31; 16], value).unwrap()
}

fn segment_cell(segment: u64, generation: u64) -> SegmentGenerationCell {
    PhysicalGenerationAuthority::for_canonical_physical_format()
        .segment_cell(PhysicalSegmentId::from_raw(segment).unwrap())
        .with_segment_generation(PhysicalGeneration::from_raw(generation).unwrap())
}

fn root_with(
    generation: u64,
    tail: Option<(u64, u64)>,
    membership_span: Option<(u64, u64)>,
) -> DurablePhysicalRootManifest {
    let builder = DurablePhysicalRootManifest::builder(generation, 1, 4, 1);
    if tail.is_none() && membership_span.is_none() {
        return builder.admit().unwrap();
    }
    let routing =
        ManifestBlockReference::new(generation, 1, 0, 1, record_id(1), record_id(1)).unwrap();
    let segment_root = membership_span.map(|(first, last)| {
        SegmentManifestBlockReference::new(
            generation,
            1,
            0,
            2,
            SegmentPageKey::new(
                PhysicalSegmentId::from_raw(first).unwrap(),
                PhysicalPageId::from_raw(1).unwrap(),
            ),
            SegmentPageKey::new(
                PhysicalSegmentId::from_raw(last).unwrap(),
                PhysicalPageId::from_raw(1).unwrap(),
            ),
        )
        .unwrap()
    });
    let builder = builder
        .record_count(1)
        .next_block(2)
        .routing_root(Some(routing))
        .next_segment_block(if segment_root.is_some() { 2 } else { 1 })
        .segment_root(segment_root);
    let builder = match tail {
        Some((segment, seg_gen)) => builder
            .last_inline_record(Some(record_id(1)))
            .last_inline_segment(Some(segment_cell(segment, seg_gen))),
        None => builder,
    };
    builder.admit().unwrap()
}

#[test]
fn bootstrap_empty_root_to_collapsed_multi_segment_chain_discovers_sealed_segments() {
    let bootstrap = root_with(1, None, None);
    let collapsed = root_with(10, Some((3, 1)), Some((1, 3)));
    let repacked = root_with(11, Some((3, 1)), Some((3, 3)));
    let roots = [&bootstrap, &collapsed, &repacked];

    let candidates = collect_segment_candidates(&roots, |root, segment, visit| -> Result<_, ()> {
        let mut gens = BTreeSet::new();
        if root.generation() == 10 {
            match segment {
                1 => {
                    gens.insert(4);
                }
                2 => {
                    gens.insert(2);
                }
                3 => {
                    gens.insert(1);
                }
                _ => {}
            }
        }
        gens.into_iter().for_each(visit);
        Ok(())
    })
    .unwrap();

    assert!(candidates.contains(&(1, (1, 4))));
    assert!(candidates.contains(&(1, (2, 2))));
    assert!(candidates.contains(&(1, (3, 1))));
}

#[test]
fn tail_cleared_collapsed_root_still_scans_sealed_segments_from_membership() {
    let bootstrap = root_with(1, None, None);
    let tail_cleared = root_with(10, None, Some((1, 2)));
    let repacked = root_with(11, None, None);
    let roots = [&bootstrap, &tail_cleared, &repacked];

    let candidates = collect_segment_candidates(&roots, |root, segment, visit| -> Result<_, ()> {
        let mut gens = BTreeSet::new();
        if root.generation() == 10 && segment == 1 {
            gens.insert(3);
        } else if root.generation() == 10 && segment == 2 {
            gens.insert(5);
        }
        gens.into_iter().for_each(visit);
        Ok(())
    })
    .unwrap();

    assert!(candidates.contains(&(1, (1, 3))));
    assert!(candidates.contains(&(1, (2, 5))));
}

#[test]
fn intermediate_root_without_tail_preserves_lower_segment_bound_for_following_chain() {
    let initial = root_with(2, Some((2, 1)), Some((1, 2)));
    let tail_cleared = root_with(3, None, Some((1, 2)));
    let collapsed = root_with(12, Some((5, 1)), Some((1, 5)));
    let roots = [&initial, &tail_cleared, &collapsed];

    let mut scanned = Vec::new();
    let candidates = collect_segment_candidates(&roots, |root, segment, visit| -> Result<_, ()> {
        scanned.push((root.generation(), segment));
        let mut gens = BTreeSet::new();
        if root.generation() == 12 && segment == 3 {
            gens.insert(7);
        } else if root.generation() == 12 && segment == 4 {
            gens.insert(2);
        }
        gens.into_iter().for_each(visit);
        Ok(())
    })
    .unwrap();

    assert!(candidates.contains(&(2, (3, 7))));
    assert!(candidates.contains(&(2, (4, 2))));
    assert!(
        !scanned.contains(&(12, 1)),
        "segments below prior tail bound need not be rescanned"
    );
}

#[test]
fn consecutive_same_segment_roots_do_not_scan_membership() {
    let first = root_with(2, Some((1, 1)), Some((1, 1)));
    let second = root_with(3, Some((1, 2)), Some((1, 1)));
    let roots = [&first, &second];

    let mut calls = 0_usize;
    let candidates = collect_segment_candidates(&roots, |_, _, _| -> Result<_, ()> {
        calls += 1;
        Ok(())
    })
    .unwrap();

    assert_eq!(calls, 0);
    assert_eq!(candidates, vec![(0, (1, 1)), (1, (1, 2))]);
}
