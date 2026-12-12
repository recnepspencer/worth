# Group totals on a retained pin

The two models check complementary projections of a history.
`crates/worth-relational/tests/suite/quint_traces/groups.rs` records the
publication and pin observations against the production Rust implementation.
Each replay checks one finite history. It does not prove composition or
unbounded arithmetic.

```sh
python3 -B tools/proof_scope.py --check
python3 -B tools/proof_scope.py --paths proofs/quint/relational/GroupSum.qnt proofs/quint/relational/GroupPin.qnt
python3 -B proofs/quint/relational/check_models.py --groups-only --jobs 2
```

The normal relational runner includes these rows. Each clean module runs 5,000
simulations of 16 steps. Apalache checks safety, finds positive witnesses and
must produce a violation of `Safe` for each defect. Bounds are 10 for
`GroupPublication` (including crash) and 6 for `GroupReads` (including
both the undo/redo round trip and the older-edge deletion below).
Only common witnesses also require
random discovery. A longer simulation cannot extend a solver bound.

## Exact totals and disclosure in Lean

[GroupSum.lean](../../lean/relational/GroupSum.lean) proves
`GroupSum.group_range_eq_source` by induction over build, incremental feed,
root reuse and replay. Given complete settled changes, distinct member
identities and a representable tree length, the measured answer equals
the count and mathematical integer sum of matching live rows.
[GroupTree.lean](../../lean/relational/GroupTree.lean) proves inclusive
tuple coverage and checked addition for any permutation and page split.
The typed round trip checks the slot binding, length, count and signed
envelope. It assumes the store returns the addressed entries.

[GroupPin.lean](../../lean/relational/GroupPin.lean) uses the existing
`CommitExactness.summary_exact` theorem on a forward branch history.
`admitted_pin` derives the current edge needed for each selected child's
inherited rights. `deleted_edge_counterexample` gives the older-deletion
case below. The Quint checks exercise the surrounding branch and release
protocol.

The [Rust suite](../../../crates/worth-relational/tests/suite/formal_vectors/groups.rs)
reads [the proved lists](../../lean/relational/GroupVectors.lean) directly.
It compares signed results through the public home, including a sum of
2^63 before cancellation, checkpoint and WAL replay, and stale or hidden
pins after edge deletion or a scope move.

```sh
python3 -B tools/lean/run_lean.py build proofs/lean/relational --manifest proofs/lean/relational/theorems.json
python3 -B proofs/lean/relational/mutants.py
cargo nextest run -p worth-relational -E 'test(formal_vectors) | test(group_summary)'
```

## What the Quint checks mean

* **Publication.** One fixed class, members A and B and two pockets. Three
  cells in canonical key order represent the entire allowed map. B can
  contribute only in 7. The absent marker 999 lies outside this fixture's
  amounts. A disappearance and a zero therefore differ. The exact map check
  catches a skipped swap even if both counts and sums agree. A separate
  predicate fold on authored rows checks both range answers. The ghost
  history consumes source commands, independently of index maintenance.
  The normal command combines durability and publication. Splitting it into
  `wal` then `publish` exposes the intervening crash cut. Before WAL, crash
  loses the stage. After WAL, recovery owes the new image even without a
  reply. The authenticated tail denotes the net result of the entire suffix.
  Checkpoint replaces its prefix atomically. Reopen chooses the latest durable
  image, with no separately durable aggregate. A failed class check or abort
  clears the pending image and leaves the published one intact.
* **Reads.** Assume exact immutable snapshots as above. Here the observed
  predicate is pocket 7. Small integers identify concrete snapshot shapes,
  not global commit numbers. The pin remembers head origin and rewind basis.
  Selection includes one retained undo/redo pair, a second parent and a redo
  tip. Only head pinning establishes continuity. A history oracle invalidates
  it at ref replacements and compares A and B membership separately at the
  two endpoints, along with placement. An empty class can gain and lose A
  between reads. A sibling can have the same newest stamp and count with B
  instead of A. Reachability alone would disclose that sibling.
  The class can move to a scope still visible or outside a local grant.
  Denial and staleness must precede any measured probe. A release race
  discards even an error. A new `read` rechecks the original pin.
* **Environment.** One installed declaration and one owner incarnation with
  one via, one branch identity until removal, one authenticated reader,
  no floor rule or change of rule coverage. Branch authority loss is abstracted
  by loss of the fence. Grant changes include time-window expiry. Each
  successful movement is a complete snapshot. `merge` assumes the resolved
  pocket of the target and price of the sibling from the common (7,100)
  base. Conflict resolution, history graph construction and arbitrary
  schedules of multiple writers are outside this abstraction.

### Why the incoming range needs both fields

The range covers the owner's incoming class edges across **all** pockets.
Moving A from 7 to 8 preserves its edge and the pin still returns (1,100).
Replacing A with B keeps the count at one but advances the newest stamp.
`witnessReplacement` reaches the stale refusal and `CheckCountOnly` misses it.

For the other direction, `witnessOlderDeletion` takes six steps on one
visible branch. `birth` inserts A at stamp 1 and `addB` inserts B at stamp 2.
`pin` selects shape 11 with both in pocket 7, worth 100 and −60 respectively.
`deleteA` leaves B unchanged in shape 12. The range changes from (2,2) to
(1,2). Origin, rewind basis, placement and grant still pass. Both `read` and
the race-free `release` must give `stale` with zero placeholders and no probe.
`CheckNewestOnly` drops just the count comparison and would probe the old
(2,40) result. The oracle detects the missing A directly, without consulting
either stamp field.

## Assumptions and code paths

Paths below are relative to `crates/worth-relational/src` unless qualified.
The table maps each Quint witness and mutant to the corresponding Rust path.

| Production path | Positive witness suffixes | Rejected defects |
|---|---|---|
| `commit/seal.rs::seal`, `commit/stage.rs::stage_commit`, `commit/feed.rs::feed_indexes` must feed final rows and expose the root only with them. `home/merging.rs::three_way_on` supplies field winners. | Swap, Merge, Waiting, Abort, Rollback | EarlyRoot, WalLeaks, KeepsEqualPair, LeavesDeparture, KeepsPrice, UsesParent |
| `constraints/disclosure.rs::check_classes`, `check_entity`, `owner_of` check the via and placement. Include owner-field-only writes in the work set and compare the final reference with that via. | Field, Edge | TrustsField, TrustsEdge |
| `home/checkpoint.rs::open_manifest`, `home/open.rs::rebuild` must restore matching rows and index after a durable suffix. Assume authenticated storage, correct declaration admission and atomic checkpoint replacement. | Recovery, Wal, Rollback | DropsTail, TornRoot |
| Host `src/home/fenced.rs::Core::open_view`, `src/disclose/pinned.rs::Pinned::disclosed` and `refenced` must retain acquisition evidence. `commit/root.rs::branch_commit` establishes reachability only. `git/transition.rs::transition` and `commit/stage.rs::stage` advance rewind counters. | Second, Tip, ABA | RetroactivePin, AllowsABA |
| `view/group.rs::ReadView::group_total`, `view/mod.rs::ReadView::disclose_commit`, `rows/space.rs::RowSpace::range_stamp`, `commit/tx_scope.rs::Tx::move_scope` must jointly establish whole-class visibility before a selected-root probe. | Empty, Retained, Replacement, OlderDeletion, Scope, Hidden, MovedOut | CheckCountOnly, CheckNewestOnly, OldPlacement, ProbeHidden, SelectedOnly, LatestValue |
| Recheck ref and movement generation with `view/posture.rs::ReadView::posture` at release even on a cached pin. | Race, Revoked | MissesGeneration, MissesRevocation |

The Quint checks assume valid fixed scalar layouts and exact small integers. They
do not exercise declaration or page codecs, slot ordering, overflow, tree
shape, arbitrary signed bounds, placement fanout limits, incomplete media,
cache eviction, callback order, diagnostics, timing, effects or costs.
DeclarationBinding, Semantic Git, scope movement and workspace undo retain
their existing checks. Their coverage remains distinct from the two aggregate traces.

## Binding the Rust implementation

1. `crates/worth-relational/tests/suite/quint_traces/groups.rs` uses the
   suite's `itf` and `same_as_committed` helpers. Use real operations and independently
   read rows, both ranges, public denial outcomes, ref choices and recovered
   media. The first ITF state marks setup and the runner skips it. Each
   subsequent `op` is the actual input from the script. Only externally
   injected fault position may resolve a durability choice. Both trace
   modules guard replay with the same enabled commands as simulation and
   compare observations after replay, including the safety invariant.
2. For `GroupSumTrace.State`, report A's pocket (initially 7, retain the
   last pocket when absent), A and B amounts (999 for absent), both pairs
   and online status. Use the actual operation as outcome unless class
   admission refused it (`refused`). Down uses the initial empty placeholders.
   Unreleased phases represent no public change. Observe the old head via
   an independent reader where possible. A WAL cut that kills the process
   requires the recovery observation. Do not infer an exposed intermediate
   result from a pending write.
3. For `GroupPinTrace.State`, map actual chosen handles to the shape IDs in
   `GroupPin.qnt` (initially no pin, -1). Track branch availability and the
   reader's actual grant and scope restriction. `grant` and `restrict` toggle
   those inputs. Only release has a public outcome (`ok`, `missing` for
   NotFound or `stale` for SnapshotStale). `none` and `retry` denote no
   released result. Non-results use zero placeholders. Use real controlled
   interleavings for races. Keep internal probe absence as a separate
   media observation in disclosure tests. Never expose a new test door.
4. Both generated files under `proofs/quint/conformance/` belong to the
   relational entry in `tools/proof_scope.py` and to `TRACES` in this runner.
   Require byte equality, replay and negative controls changing an amount,
   rollback or grant. Use `WORTH_BLESS_TRACES=1` only to record intended Rust
   histories. Replay with

   ```sh
   python3 -B tools/quint/run_quint.py trace proofs/quint/relational/GroupSum.qnt proofs/quint/conformance/group_sum.itf.json --module GroupSumTrace
   python3 -B tools/quint/run_quint.py trace proofs/quint/relational/GroupPin.qnt proofs/quint/conformance/group_pin.itf.json --module GroupPinTrace
   ```

5. Extend `courts/dst-court/tests/suite/relational_home_dst` with mixed
   histories, public effects and fault cuts at admission, stage, home
   recheck, WAL and release. Fold signed authored values independently.
   Save each failing seed and minimized sequence. Run 64–256 seeds per
   slice and at least 10,000 at milestone close and nightly. Separate
   obligations include relevant inline Verus kernels, disclosure twins, fresh-process bank
   journey, locality and adversarial scaling courts. Phase 2 writer probes
   and phase 3 rule coverage require their own model extensions.
