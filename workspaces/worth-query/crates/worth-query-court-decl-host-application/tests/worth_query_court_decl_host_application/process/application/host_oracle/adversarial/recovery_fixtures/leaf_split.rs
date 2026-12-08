use super::*;

/// Prepare an unclean `committed` fixture whose post-physical-recovery root has
/// `record_count == node_capacity` (one 100%-full leaf), so `DescriptorIncarnation`
/// deterministically splits the leaf on EVERY reopen regardless of random epoch UUID.
pub(in super::super) fn prepare_guaranteed_split_committed(
    ordinals: MutateSeamOrdinals,
    execution: &ExecutionRequest<'_, '_>,
) -> (RestorableHome, ReferenceSnapshots) {
    let mut probe_pre_kill_rc = 0u64;
    let probe = RestorableHome::prepare(|loc| {
        prepare_prefix_unclosed(loc, execution);
        let (h0, _) = open_dir(loc, None, Arc::new(AtomicUsize::new(0)), execution);
        drop(h0);
        probe_pre_kill_rc = latest_root_counts(loc).0;
        kill_at_seam(
            loc,
            &format!("mutate:{}:after_wal", ordinals.committed_after_wal),
        );
    });
    let (before_rc, cap) = latest_root_counts(probe.location());
    let cap_u64 = u64::from(cap);
    let kill_delta = before_rc - probe_pre_kill_rc;
    // Count how many records a single reopen+drop (DescriptorIncarnation) adds.
    let (home_p, _) = open_dir(
        probe.location(),
        None,
        Arc::new(AtomicUsize::new(0)),
        execution,
    );
    drop(home_p);
    let (after_one_open, _) = latest_root_counts(probe.location());
    assert!(
        after_one_open > before_rc,
        "reopen must add at least 1 record"
    );
    let (home_p2, _) = open_dir(
        probe.location(),
        None,
        Arc::new(AtomicUsize::new(0)),
        execution,
    );
    drop(home_p2);
    let (after_two_opens, _) = latest_root_counts(probe.location());
    let per_open = after_two_opens - after_one_open;
    let phys_delta = after_one_open - before_rc - per_open;
    assert_eq!(
        per_open, 1,
        "DescriptorIncarnation must add exactly 1 record per reopen"
    );

    let target_before_kill = cap_u64 - phys_delta - kill_delta;
    let mut prefix = vec![(PREFIX_KEY, PREFIX_VAL)];
    let home = RestorableHome::prepare(|loc| {
        prepare_prefix_unclosed(loc, execution);
        let mut idx = 1u64;
        while latest_root_counts(loc).0 + 8 <= target_before_kill {
            let (h, _) = open_dir(loc, None, Arc::new(AtomicUsize::new(0)), execution);
            let k = PREFIX_KEY + 0x200 + idx;
            let v = PREFIX_VAL + idx;
            assert!(requests::set(h.runtime(), k, v).receipt().is_some());
            prefix.push((k, v));
            drop(h);
            idx += 1;
        }
        while latest_root_counts(loc).0 < target_before_kill {
            let (h, _) = open_dir(loc, None, Arc::new(AtomicUsize::new(0)), execution);
            drop(h);
        }
        assert_eq!(latest_root_counts(loc).0, target_before_kill);
        kill_at_seam(
            loc,
            &format!("mutate:{}:after_wal", ordinals.committed_after_wal),
        );
    });
    // Verify post-physical-recovery record_count is EXACTLY `cap` (every leaf 100% full).
    let (pre_open_rc, _) = latest_root_counts(home.location());
    assert_eq!(
        pre_open_rc + phys_delta,
        cap_u64,
        "split fixture must fill leaf to exact capacity {cap_u64}"
    );
    let reference = build_reference_with_prefix(&prefix, execution);
    (home, reference)
}
