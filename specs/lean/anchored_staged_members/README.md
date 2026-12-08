# Staged anchored members proofs

`AnchoredStagedMembers.lean` models the Store's staged anchored publication:
a value too large to hold in memory at once (a chunked checkpoint, for example)
is made durable in bounded batches through a Store-owned staging ledger
anchor, and the root step that publishes the value adopts the staged members
and empties the ledger together. That step is the single commit point.

The proof shows:

- **Single commit point.** No trace of `begin`, `stage`, `abort` or a crash,
  in any order, moves the target value (`trace_keeps_target`). `finalize`
  advances it by exactly one generation to exactly the published members and
  empties the ledger in the same step (`finalize_commits`).
- **Fail-closed refusal.** A session of another runtime incarnation is
  refused (`stage_refuses_foreign`, `finalize_refuses_foreign`), as is a
  session the ledger no longer names (`stage_refuses_superseded`), a
  publication for another anchor or generation (`finalize_refuses_mismatch`),
  a target that moved since `begin` (`finalize_refuses_stale`), another
  session's staged member or a handle the ledger does not list
  (`finalize_refuses_forged`), and any staged member in an ordinary
  publication (`ordinary_refuses_staged`).
- **Mixed resolution.** The checkpoint transport's plan of carried, staged
  and new members lists exactly the requested contents in order
  (`plan_lists_requested`) and, records being content-addressed, reads back
  exactly what a one-shot all-new publication would (`plan_reads_requested`).
  A key the previous value holds is carried even when staged
  (`resolve_carries_first`). Carried and staged members add nothing to the
  transport bill (`transport_bill_new_only`), which never exceeds the one-shot
  bill (`transport_bill_le_one_shot`).
- **Bounded memory.** With each chunk's reservation dropped once `stage`
  returns, the peak is one chunk whatever the chunk count
  (`dropping_peak_le`); holding every chunk peaks at their sum
  (`holding_peak_ge_sum`). The Rust court's sixteen 2 MiB chunks under a
  5 MiB ceiling are the instance `sixteen_chunks_under_ceiling`.
- **Bounded ledger writes.** Each ledger frame lists at most the previous
  frame and 256 new member locators (`append_table_bound`). The predecessor link
  preserves the earlier roster (`append_preserves_reach`) and projects the
  same staged chunks as the abstract publication (`stage_chain_projection`).
  Copying the prior roster exceeds the bound at the second full stage
  (`flat_append_exceeds_table_bound`). The Rust court measures the persisted
  frame length across appends. Finalize and cleanup walk the authenticated
  chain under one protected root.
- **WAL custody.** The stage receipt waits for a full WAL flush through the
  ledger advance. Recovery restores the newly linked batch before cleanup
  (`fully_synced_stage_recovers_batch`). A stage acknowledged with a weaker
  barrier can lose its batch (`weak_barrier_can_lose_a_stage`).
- **Reclamation exactness.** `abort`, and the reclaim on the next `begin`
  (also after a crash), release exactly the ledgered records and keep every
  live member's route (`abort_releases_exactly`, `begin_releases_exactly`,
  `crash_then_begin`). `finalize` releases every ledgered record it does not
  adopt and none the new value lists (`finalize_releases`). Reachability and
  anchor locality between ledger and target hold across every operation
  (`inv_stage`, `inv_begin`, `inv_abort`, `inv_finalize`, `inv_crash`).
  The chain's release roster includes the predecessor frames and excludes
  adopted chunks (`release_chain_roster`).

An interrupted stage can leave written members that its ledger step did not
select. The batch bound also bounds this unreferenced residue. Session tokens are SHA-256
of the session descriptor; the model compares descriptors, which collision
resistance makes equivalent.

## Mirrors

| Rust | Lean |
|---|---|
| `worth-store/.../anchored_records/staging/session.rs` `begin_staging`, `stage`, `abort` | `begin`, `stage`, `abort` |
| `staging/role.rs` `decide_adoption` | `admitsStaged` in `finalize` |
| `staging/ledger.rs` `session_descriptor`, `roster`, `add_frame`, `released_except` | `Session`, `LedgerChain`, `release_chain_roster` |
| `staging/reclamation.rs` `empty_ledger` | `begin`, `abort` release |
| `staging/finalize.rs` `adopting` | `finalize_refuses_mismatch` checks |
| `publication/operation/anchor_step.rs` `prepare` | `finalize`'s single state update |
| `anchored_records/member.rs` `kept` | `Member.record` |
| `worth-store-relational/.../section/checkpoint/members.rs` `plan`, `bill` | `resolve`, `transportBill` |

The Rust courts are in
`worth-store/src/physical_runtime/anchored_records/staging/tests/` and
`worth-store-relational/src/section/checkpoint/{staging,members}/tests/`.

Check with `python tools/lean/run_lean.py check specs/lean/anchored_staged_members/AnchoredStagedMembers.lean`.
