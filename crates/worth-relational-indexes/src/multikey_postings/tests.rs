//! Unit tests for multi-key posting lists, probes, quantized BM25 top-k, and
//! persisted sealed index pages (`Issue #610`).
use super::*;
use std::collections::BTreeMap;
use std::ops::Bound;

fn make_row_map(rows: &[(u64, u64, Vec<(u32, u64)>)]) -> BTreeMap<u64, (u64, Vec<(u32, u64)>)> {
    rows.iter()
        .map(|(r, dl, ps)| (*r, (*dl, ps.clone())))
        .collect()
}

#[test]
fn canonicalize_emit_sorts_dedups_sums_and_drops_zero_tf() {
    let raw = [
        (30u32, 2u64),
        (10, 0),
        (20, 4),
        (10, 3),
        (20, 1),
        (5, 0),
        (30, 5),
    ];
    let canon = canonicalize_emit(raw);
    assert_eq!(canon, vec![(10, 3), (20, 5), (30, 7)]);
    assert!(canonicalize_emit([(1u32, 0), (2, 0)]).is_empty());
}

#[test]
fn apply_row_delta_matches_rebuild_across_insert_update_retract_delete() {
    let mut index: MultikeyPostingIndex<u32, u64> = MultikeyPostingIndex::new();
    let mut table: BTreeMap<u64, (u64, Vec<(u32, u64)>)> = BTreeMap::new();

    let steps: Vec<(u64, Option<(u64, Vec<(u32, u64)>)>)> = vec![
        (1, Some((20, vec![(2, 1), (1, 2), (2, 3), (9, 0)]))),
        (2, Some((10, vec![(1, 1), (3, 4)]))),
        (3, Some((50, vec![(2, 2), (3, 1)]))),
        // Update row 1: drop key 2 completely, add key 3 (must leave no ghost posting for key 2).
        (1, Some((15, vec![(1, 5), (3, 2)]))),
        // Update row 2 to empty postings.
        (2, Some((10, vec![]))),
        // Delete row 3.
        (3, None),
        // Re-insert row 3 with key 1.
        (3, Some((25, vec![(1, 2), (4, 1)]))),
    ];

    for (row_id, next) in steps {
        let before = table.get(&row_id).cloned();
        let before_ref = before.as_ref().map(|(_, ps)| ps.as_slice());
        let after_ref = next.as_ref().map(|(dl, ps)| (ps.as_slice(), *dl));
        index.apply_row_delta(row_id, before_ref, after_ref);
        match next {
            Some(v) => {
                table.insert(row_id, v);
            }
            None => {
                table.remove(&row_id);
            }
        }
        let rebuilt = MultikeyPostingIndex::rebuild(
            table.iter().map(|(r, (dl, ps))| (*r, ps.as_slice(), *dl)),
        );
        assert_eq!(index, rebuilt, "delta diverged from rebuild after row {row_id}");
    }
    assert!(!probe_exact(&index, &2).contains(&1));
}

#[test]
fn probes_exact_and_or_range_match_reference() {
    let index = MultikeyPostingIndex::rebuild([
        (1u64, [(10u32, 2u64), (20, 1)].as_slice(), 10u64),
        (2, [(20, 3), (30, 1)].as_slice(), 12),
        (3, [(10, 1), (30, 2), (40, 1)].as_slice(), 8),
        (4, [(10, 1), (20, 1), (30, 1)].as_slice(), 15),
    ]);

    assert_eq!(probe_exact(&index, &10), vec![1, 3, 4]);
    assert_eq!(probe_exact(&index, &99), Vec::<u64>::new());
    assert_eq!(probe_and(&index, &[10, 20]), vec![1, 4]);
    assert_eq!(probe_and(&index, &[10, 20, 30]), vec![4]);
    assert_eq!(probe_and(&index, &[10, 99]), Vec::<u64>::new());
    assert_eq!(probe_and(&index, &[]), Vec::<u64>::new());
    assert_eq!(probe_or(&index, &[20, 40]), vec![1, 2, 3, 4]);
    assert_eq!(probe_or(&index, &[40, 99]), vec![3]);
    assert_eq!(probe_range(&index, Bound::Included(&20), Bound::Included(&30)), vec![1, 2, 3, 4]);
    assert_eq!(probe_range(&index, Bound::Included(&35), Bound::Included(&45)), vec![3]);
    assert_eq!(probe_range(&index, Bound::Included(&30), Bound::Included(&10)), Vec::<u64>::new());
}

#[test]
fn bm25_top_k_prunes_blocks_matches_brute_force_and_isolates_unauthorized_rows() {
    // 160 rows across 5 posting blocks (32 rows/block).
    let mut rows = Vec::new();
    for r in 1u64..=160 {
        let (dl, ps) = if r <= 5 {
            (4, vec![(1u32, 10u64), (2, 4)])
        } else if r == 10 || r == 20 {
            // Unauthorized trap rows with huge tf and tiny doc_len inside block 0.
            (1, vec![(1, 500), (2, 500)])
        } else {
            (80 + r, vec![(1, 1), (3, 2)])
        };
        rows.push((r, dl, ps));
    }
    let table = make_row_map(&rows);
    let index = MultikeyPostingIndex::rebuild(
        table.iter().map(|(r, (dl, ps))| (*r, ps.as_slice(), *dl)),
    );
    let authorized = |r: u64| r != 10 && r != 20;

    let res = top_k_bm25(&index, &[1, 2, 1], 3, authorized);
    assert_eq!(res.hits.len(), 3);
    assert!(
        res.blocks_pruned > 0,
        "expected branch-and-bound pruning on 5-block corpus, got visited={} pruned={}",
        res.blocks_visited,
        res.blocks_pruned
    );
    for hit in &res.hits {
        assert!(authorized(hit.row_id), "unauthorized row leaked into top-k");
    }

    let auth_rows: Vec<_> = rows.iter().filter(|(r, _, _)| authorized(*r)).collect();
    let total_docs = auth_rows.len() as u64;
    let avg_doc_len = (auth_rows.iter().map(|(_, dl, _)| *dl).sum::<u64>() / total_docs).max(1);
    let expected_stats = Bm25CorpusStats {
        total_docs,
        avg_doc_len,
    };
    assert_eq!(res.stats, expected_stats);

    let mut df_map = BTreeMap::new();
    for qk in [1u32, 2] {
        let df = auth_rows
            .iter()
            .filter(|(_, _, ps)| ps.iter().any(|(k, tf)| *k == qk && *tf > 0))
            .count() as u64;
        df_map.insert(qk, df);
    }
    let mut brute: Vec<ScoredRow<u64>> = auth_rows
        .iter()
        .filter_map(|(r, dl, ps)| {
            let score = bm25_row_score(*dl, ps, &[1, 2], expected_stats, &df_map);
            (score > 0).then_some(ScoredRow { row_id: *r, score })
        })
        .collect();
    brute.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.row_id.cmp(&b.row_id)));
    brute.truncate(3);
    assert_eq!(res.hits, brute);

    // Mutating unauthorized rows must not alter corpus stats or top-k rankings.
    let mut modified_rows = rows;
    for (r, dl, ps) in &mut modified_rows {
        if !authorized(*r) {
            *dl = 9999;
            ps.clear();
        }
    }
    let modified_index = MultikeyPostingIndex::rebuild(
        modified_rows.iter().map(|(r, dl, ps)| (*r, ps.as_slice(), *dl)),
    );
    let res2 = top_k_bm25(&modified_index, &[1, 2], 3, authorized);
    assert_eq!(res.stats, res2.stats);
    assert_eq!(res.hits, res2.hits);
}

#[test]
fn persisted_pages_clean_reopen_wal_catchup_and_fail_closed_rebuilding() {
    let base_rows = vec![
        (1u64, 10u64, vec![(1u32, 2u64), (2, 1)]),
        (2, 20, vec![(2, 3)]),
    ];
    let index_v5 = MultikeyPostingIndex::rebuild(
        base_rows.iter().map(|(r, dl, ps)| (*r, ps.as_slice(), *dl)),
    );
    let stamp = PersistedMultikeyIndexStamp {
        basis_version: 5,
        branch_incarnation: 1,
        domain_identity: "domain.610".to_owned(),
        domain_version: 1,
    };
    let sealed = seal_persisted_pages(&index_v5, stamp).expect("seal succeeds");

    // 1. Clean reopen at matching basis (0 WAL deltas).
    let ctx_v5 = AuthorityReopenContext {
        authoritative_data_basis: 5,
        expected_incarnation: 1,
        expected_domain_identity: "domain.610".to_owned(),
        expected_domain_version: 1,
    };
    assert_eq!(
        reopen_persisted_pages(&ctx_v5, Some(&sealed), &[]),
        PersistedIndexReopenOutcome::Ready(index_v5.clone())
    );

    // 2. Lagging index root (basis 5 < data basis 7) with untruncated WAL prefix (basis 5)
    //    plus new deltas at basis 6 and 7 -> idempotent catch-up matches rebuild.
    let wal = vec![
        WalRowDelta {
            basis_version: 5,
            row_id: 2,
            before_postings: None,
            after_postings: Some((vec![(2, 3)], 20)),
        },
        WalRowDelta {
            basis_version: 6,
            row_id: 1,
            before_postings: Some(vec![(1, 2), (2, 1)]),
            after_postings: Some((vec![(1, 4), (3, 2)], 12)),
        },
        WalRowDelta {
            basis_version: 7,
            row_id: 3,
            before_postings: None,
            after_postings: Some((vec![(3, 5)], 8)),
        },
    ];
    let ctx_v7 = AuthorityReopenContext {
        authoritative_data_basis: 7,
        ..ctx_v5.clone()
    };
    let expected_v7 = MultikeyPostingIndex::rebuild([
        (1u64, [(1u32, 4u64), (3, 2)].as_slice(), 12u64),
        (2, [(2, 3)].as_slice(), 20),
        (3, [(3, 5)].as_slice(), 8),
    ]);
    assert_eq!(
        reopen_persisted_pages(&ctx_v7, Some(&sealed), &wal),
        PersistedIndexReopenOutcome::Ready(expected_v7)
    );

    // 3. Domain version bump -> fail closed to Rebuilding (Arch Law 18).
    let ctx_upgraded = AuthorityReopenContext {
        expected_domain_version: 2,
        ..ctx_v5.clone()
    };
    assert_eq!(
        reopen_persisted_pages(&ctx_upgraded, Some(&sealed), &[]),
        PersistedIndexReopenOutcome::Rebuilding
    );

    // 4. Ahead-of-authority (index basis 5 > data basis 4) -> Rebuilding.
    let ctx_behind = AuthorityReopenContext {
        authoritative_data_basis: 4,
        ..ctx_v5.clone()
    };
    assert_eq!(
        reopen_persisted_pages(&ctx_behind, Some(&sealed), &[]),
        PersistedIndexReopenOutcome::Rebuilding
    );

    // 5. Corrupted page payload -> Rebuilding (digest mismatch).
    let mut corrupt_page = sealed.clone();
    corrupt_page.pages[0].payload[0] ^= 0xFF;
    assert_eq!(
        reopen_persisted_pages(&ctx_v5, Some(&corrupt_page), &[]),
        PersistedIndexReopenOutcome::Rebuilding
    );

    // 6. Corrupted root digest -> Rebuilding.
    let mut corrupt_root = sealed;
    corrupt_root.root_digest[0] ^= 0x01;
    assert_eq!(
        reopen_persisted_pages(&ctx_v5, Some(&corrupt_root), &[]),
        PersistedIndexReopenOutcome::Rebuilding
    );
}
