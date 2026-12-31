// The composed lifecycle of one WORTH home across `worth-store`,
// `worth-authz` and `worth-relational`: the close fence and its holder
// census, durable commits and memory-only gestures, fork protection, the
// ReBAC merge gate, S8-filtered live wakes, single-use step-up nonces,
// the tier-two memo, and crash + reopen through WAL replay.
//
// One home, three branch slots (main, one fork, one gesture over main),
// two rows (V, visible to the reader while granted; H, hidden from it),
// two principals (the owner, with every right; the reader, a live
// subscriber on main holding read and write on V only while granted), two
// concurrent sessions of the owner and two concurrent step-up callers
// presenting the same single-use proof.
//
// Assumptions & Code-Path Map
//
// System guarantee: `safety`, the conjunction of
//   closedHasNoHolder     a closed home has no admitted session, pinned
//                         view, subscription, in-flight claim or gesture;
//   noLateAdmission       once the home began closing, no session, holder or
//                         publication other than a drain is admitted;
//   noHiddenWake          a commit wakes a subscriber only when it changed a
//                         row that subscriber may observe (S8);
//   singleUseNonce        a step-up proof is spent, and its secret revealed,
//                         at most once, across concurrent callers and crashes;
//   noUnauthorizedLanding a merge lands on a shared or protected branch only
//                         with the actor's read and write rights on every
//                         touched row;
//   protectionHonored     a merge lands on a protected branch, or a fork of
//                         one, only with an approver, and neither is deleted,
//                         by a delete or by a close;
//   closedKeepsNoSpeculative
//                         a closed home holds no memory-only fork whose
//                         protection allows deleting it;
//   noRecoveredGesture    a restart never restores a process-local gesture,
//                         even if its branch reached durable storage;
//   answersFaithful       every answer, memoized or produced, equals a fresh
//                         evaluation for its audience, before and after memo
//                         eviction and crash.
// Checked by `quint run` (random simulation) and by Apalache up to the step
// bound stated in .github/workflows/v2-proofs.yml; Apalache is evidence only
// up to that bound.
//
// Assumptions:
//   A1 A holder is counted before the fence is checked, and the close takes
//      its census under the writer lock after raising the fence:
//      `Holder::admit` (crates/worth-relational/src/lifecycle/state.rs) and
//      `Home::close` (crates/worth-home/src/close.rs), reached from
//      `Home::begin` (crates/worth-home/src/session.rs). Mutant
//      `CloseFenceBypass` checks the fence first and counts after, so a close can
//      seal between the two.
//   A2 Every publication passes `Home::enter_writer`
//      (crates/worth-home/src/close.rs), which rechecks the fence its operation
//      declares (`HomeStageSpec` in
//      crates/worth-relational/src/lifecycle/home_table.rs). Every publishing
//      fence is refused once closing (here the normal fence) except
//      `Fence::Drain` (crates/worth-relational/src/lifecycle/stage.rs), refused
//      once sealed, which only effect reports and gesture cancellation declare:
//      `Home::report` (crates/worth-home/src/effects.rs) and
//      `Home::cancel_gesture` (crates/worth-home/src/git.rs). The close's own
//      discards pass as the close (A10). Mutant
//      `ClosingAdmitsPublications` refuses a normal publication only once
//      sealed, as a drain. Not modeled: an archived home refuses every
//      publication at the same door.
//   A3 A live change wakes a watch only when the audience may observe a
//      changed row across the two heads: `Home::notify_live` and
//      `Home::disclosed_change` (crates/worth-home/src/live/disclosures.rs) over
//      `Home::observes` (crates/worth-home/src/live/release.rs). Mutant
//      `HiddenCommitWakes` wakes on any change on the branch.
//   A4 A step-up spend writes the nonce row in the spending transaction and
//      the commit fence re-checks that read, so two commits racing on one
//      proof conflict: `Tx::spend_fresh_auth`
//      (crates/worth-relational/src/commit/fresh_auth.rs) and `ReadView::step_up`
//      (crates/worth-relational/src/view/fresh_auth.rs). Mutant `NonceDoubleSpend`
//      publishes the spend without the re-check.
//   A5 The spending commit is power-loss durable before it is shown: every
//      publication reserves its WAL positions unsynced (`Batch::flush`,
//      crates/worth-home/src/publish/cut/batch.rs, calling
//      `Store::assign_with_blobs`, crates/worth-store/src/store.rs), and
//      `needs_sync` (crates/worth-home/src/publish.rs) marks a commit that writes
//      home rows, as the spent-nonce row is, for `Store::make_durable`
//      (crates/worth-store/src/store.rs) before publication returns, whatever the
//      branch's durability. Mutant `SpendNotDurable` drops that home-rows clause,
//      so the spend stays in the WAL tail and a crash loses it.
//      Caller assumption, not enforced in worth-relational: the secret is
//      revealed (`ReadView::reveal_field`,
//      crates/worth-relational/src/view/reveal.rs) only after the spending commit
//      returned. `reveal_field` itself does not check the nonce; the caller
//      sequencing step-up, spend and reveal (the worth-query-host layer) owns that
//      order. The model reveals in the same step as the durable spend.
//   A6 A fork receives its source's protection in the fork's own delta:
//      `Home::fork` (crates/worth-home/src/noted.rs) with
//      `ForkProtection::Inherit` (crates/worth-home/src/noted.rs), through
//      `fork_plane` (crates/worth-relational/src/constraints/branch_plane.rs). A
//      protected
//      branch here carries the profile
//      `BranchProtection::require_distinct_approver` plus `forbid_delete`
//      (crates/worth-authz/src/governance/protection.rs), enforced by
//      `RebacMergeGate::approval` (crates/worth-authz/src/governance/merge.rs) and
//      `Home::delete_branch`. Mutant `ForkProtectionLags` forks unprotected
//      and copies the protection in a second publication, so the fork can be
//      deleted (or merged into unapproved) in between.
//   A7 The merge gate is skipped only for an open, private target:
//      `Home::admit_merge` (crates/worth-home/src/merge_gate.rs, deciding by
//      `MergeGovernance::of`) and `RebacMergeGate::admit`
//      (crates/worth-authz/src/governance/merge.rs: read on the source and write
//      at the target on every touched row). Production skips it there only for
//      a merge that names no actor; the model lets any merge into such a target
//      pass, which admits more behaviours, and
//      noUnauthorizedLanding claims nothing about that target. Mutant
//      `MergeGateSkipsUnprotected` skips it for any unprotected target,
//      shared or not.
//   A7b A protected target admits a merge only with an approver:
//      `RebacMergeGate::approval` (crates/worth-authz/src/governance/merge.rs),
//      reached from `RebacMergeGate::admit`. Mutant `MergeSkipsApproval` admits it
//      without one.
//   A8 A tier-two memo entry is keyed by the view's disclosure posture as
//      well as its inputs and footprint (`MemoDisclosure::key` in
//      crates/worth-query-host/src/memo/answers/disclosure.rs), and answers a later
//      commit only while what it read is unchanged
//      (crates/worth-query-host/src/memo/answers/dependencies.rs::compare).
//      Both are reached from `JobContext::ask`
//      (crates/worth-query-host/src/memo/answers/asking.rs). Mutant
//      `MemoIgnoresDisclosure` keys by inputs alone, so one audience is answered
//      from another's entry. A query here is one step, so the rechecks around a
//      posture that moves during one (`MemoDisclosure::current`,
//      crates/worth-query-host/src/memo/answers/disclosure.rs) are not modeled here: A4 of
//      proofs/lean/HostSoundness/CacheRefinement.lean states them.
//   A9 Environment: a crash may strike between any two steps. Reopen
//      (`Home::open_shared`, crates/worth-home/src/open.rs) replays the WAL
//      records on media and moves to a new incarnation, so the dead process's
//      sessions, views, subscriptions and in-flight claims are gone and the memo
//      is cold. The frame of a memory-only branch, unsynced in the
//      `UnflushedWalTail` (crates/worth-store/src/wal/tail.rs), reaches media only
//      when a later syncing frame flushes the tail in LSN order, so a sync here persists the whole
//      in-memory root. A checkpoint persists the same root. In
//      crates/worth-relational/src/commit/stage.rs, stage of the new incarnation
//      retires any gesture still present after replay, including its parent link
//      and grants. The model represents these by one live slot. Mutant
//      RestoresGestures skips retirement. Effect claims are kept out of the
//      replayed root: the census counts only claims of the current incarnation, so
//      a reopen zeroes them either way. Row values cycle modulo 3.
//   A10 A clean close discards every memory-only branch whose protection
//      does not forbid deleting it, once the census is empty and before it
//      seals and checkpoints, so the checkpoint keeps none of them; a
//      protected one is kept as a delete of it would be refused:
//      `Home::discard_speculative`
//      (crates/worth-home/src/close.rs), reading the branches from the writer's
//      root and the protection from the root each discard is decided on. The
//      discards and the seal are one step here: no holder is left to publish in
//      between, and production decides each discard under the home lane.
//      Mutant `CloseKeepsSpeculative` discards nothing, so a closed home
//      keeps a speculative fork; mutant `CloseDiscardsProtected` ignores
//      the protection, so a close deletes a protected fork.
//   Scope restrictions (model choices, not production facts): main is
//      `DurabilityPolicy::PowerLossDurable`; the fork is either. The fork's
//      own delta writes home rows (its grants and protection), so it syncs
//      either way, and a commit on a memory-only fork does not; a merge
//      into a memory-only fork is modeled syncing, as one into main is,
//      which only makes more of it durable. Main starts shared, as a
//      `Home::set_sharing` (crates/worth-home/src/git.rs) before the run would
//      leave it; the fork starts private. Grant and protection changes are
//      publications on main and sync.
//   Reachability (`run_quint.py witness`, unmutated `Production`):
//     witnessCloseRefusedThenClosed  a close refused with a holder live,
//                                    then closed after its release;
//     witnessGestureAdopted          two or more drags, then an adopt, with
//                                    the adopt the gesture's only sync;
//     witnessGestureCrashDropped     an unsynced drag lost by a crash;
//     witnessFlushedGestureDropped   a gesture on media retired at reopen;
//     witnessHiddenCommitQuiet       a live, already woken subscriber not
//                                    woken by a commit that changed only H;
//     witnessReplayRefusedAtFence    two callers decided on one proof, one
//                                    revealed, the other refused at the fence;
//     witnessMemoWipeKeepsAnswer     an answer served before, produced again
//                                    after the memo lost it, unchanged;
//     witnessGatedMergeLanded        the reader's merge onto shared main
//                                    admitted by the gate on its rights;
//     witnessApprovedProtectedMerge  an approved merge landed on a protected
//                                    branch;
//     witnessSpeculativeDiscarded    a close discarded a memory-only fork;
//     witnessProtectedSpeculativeKept a closed home kept a protected
//                                    memory-only fork.
//   Ghost state: `lateAdmission`, `closeRefused`, `closedAfterRefusal`,
//   `reveals`, `fenceRefusals`, `wakes`, `hiddenWakes`, `last`, `answer`,
//   `served`, `gesture`, `merged`, `discardedAtClose`, the landing and
//   deletion flags and
//   `lastOp` only record history for the invariants and witnesses; no guard
//   reads them.
//
// Modeled Rust paths:
//   crates/worth-relational/src/lifecycle/state.rs: Holder::admit, HolderCensus
//   crates/worth-relational/src/lifecycle/checks.rs: Fence::admits
//   crates/worth-home/src/close.rs: Home::hold, Home::enter_writer,
//     Home::census_of, Home::close, Home::discard_speculative
//   crates/worth-home/src/session.rs: Home::begin, Home::commit,
//     Home::commit_checked
//   crates/worth-home/src/lib.rs: Home::view
//   crates/worth-home/src/publish.rs: needs_sync
//   crates/worth-home/src/publish/cut/decide.rs: Home::publish
//   crates/worth-home/src/publish/cut/batch.rs: Batch::flush
//   crates/worth-home/src/noted.rs: Home::fork, Home::delete_branch
//   crates/worth-home/src/git.rs: Home::begin_gesture, Home::cancel_gesture
//   crates/worth-relational/src/constraints/branch_plane.rs: fork_plane
//   crates/worth-home/src/replay.rs: Home::adopt_gesture
//   crates/worth-home/src/merging.rs: Home::merge_branch
//   crates/worth-home/src/merge_gate.rs: MergeGovernance::of, Home::admit_merge
//   crates/worth-authz/src/governance/merge.rs: RebacMergeGate::admit,
//     RebacMergeGate::approval
//   crates/worth-home/src/live.rs: Home::subscribe, Home::notify_live
//   crates/worth-home/src/live/disclosures.rs: Home::disclosed_change
//   crates/worth-home/src/live/release.rs: Home::observes
//   crates/worth-relational/src/view/fresh_auth.rs: ReadView::step_up
//   crates/worth-relational/src/commit/fresh_auth.rs: Tx::spend_fresh_auth
//   crates/worth-query-host/src/memo/answers/asking.rs: JobContext::ask, encoded
//   crates/worth-query-runtime/src/memo/store.rs: MemoStore::acquire
//   crates/worth-query-runtime/src/memo/resident.rs: MemoStore::record
//   crates/worth-home/src/publish/driving.rs: reserve, Home::finish_send
//   crates/worth-home/src/effects.rs: Home::report
//   crates/worth-home/src/open.rs: Home::open_shared
//   crates/worth-relational/src/commit/stage.rs: stage, retire_branch
//   crates/worth-relational/src/commit/splice.rs: resplice
//   crates/worth-store/src/store.rs: Store::make_durable
//   crates/worth-store/src/store/admission.rs: Store::assign_with_blobs
//   crates/worth-store/src/wal/tail.rs: UnflushedWalTail (LSN-order flush)
//
// Unmodeled Rust paths (outside this model's boundary):
//   row-level three-way merge, merge bases, fast-forward and graph laws
//     beyond one fork pair (relational/SemanticGitVerify.qnt); undo, redo and
//     effect cancellation (relational/WorkspaceUndo.qnt);
//   `Home::cherry_pick`, `Home::revert_commit` and
//     `Home::reapply_undone_merge` (crates/worth-home/src/replay.rs). They are
//     gated differently from a merge, not ungated. Bound to a principal
//     (`ReplayAs`, crates/worth-home/src/replay.rs), `Home::replay`
//     (crates/worth-home/src/replay.rs) clears the actor's read of the source
//     branch before it looks the commit up, takes the commit from that branch's
//     history only, and refuses unless the actor may read every row the replay
//     carries out of the source (`read_source`,
//     crates/worth-home/src/source_read.rs); under group floors `read_protected`
//     (crates/worth-home/src/source_read.rs) asks the same on both sides of the
//     replayed change. Its writes are then admitted on
//     the target as the actor's own. Called with no principal it is trusted;
//   forks that do not inherit their source's protection
//     (`ForkProtection::Set`, `ForkProtection::HistoryLine` and
//     `ForkProtection::Environment`, crates/worth-home/src/noted.rs);
//   ReBAC closure maintenance and deny dominance (Rebac.qnt), grant expiry,
//     inheritance and the fork grant ceiling (`ForkGrantCeiling`);
//   blob staging leases (`Home::stage_blob`, counted like a session here in
//     spirit but not modeled), pinned-snapshot admission races (views are
//     admitted atomically; the count-then-check order is modeled on
//     sessions, which share `Holder::admit`), checkpoint failure inside
//     `close`, WAL torn frames and double crashes
//     (store/DoubleCrashRecovery.qnt), blob GC (store/BlobStagingGc.qnt);
//   the rest of the tier-two memo: shared flights
//     (crates/worth-query-runtime/src/memo/store.rs), outputs persisted across a
//     reopen (crates/worth-query-host/src/memo/answers/persisted.rs), and footprint
//     frontiers (crates/worth-relational/src/readings/branch.rs);
//   worth-signal obligations and debounce (AsyncAndTemporalLifecycle.qnt);
//   step-up freshness windows, intent binding and proof principal checks
//     (`AuthChallengePolicy::decide` in worth-authz): every proof here is
//     fresh, bound and the owner's; the reveal's ordering after the spend
//     (caller assumption, A5).
//
// Conformance: crates/worth-home/tests/suite/quint_traces.rs records
// the gesture slot, parent and fork through both flush paths. The remaining
// composed protocols (including reveal ordering) are outside this trace.
//
// ITF trace gesture_recovery.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces.rs::gesture_recovery_preserves_the_durable_heads_across_repeated_crashes
module WholeSystemLifecycle {
  const COUNT_BEFORE_FENCE: bool
  const WAKE_ONLY_DISCLOSED: bool
  const SPEND_FENCED: bool
  const SPEND_DURABLE: bool
  const FORK_ATOMIC: bool
  const GATE_SHARED_TARGETS: bool
  const MEMO_BOUND_TO_DISCLOSURE: bool
  const NORMAL_FENCE_CHECKS_CLOSING: bool
  const APPROVAL_REQUIRED: bool
  const CLOSE_DISCARDS_SPECULATIVE: bool
  const CLOSE_KEEPS_PROTECTED: bool
  const RETIRE_GESTURES: bool

  pure val MAIN = 0
  pure val FORK = 1
  pure val GESTURE = 2
  pure val CALLERS = Set(1, 2)
  // The owner: every right on every row of every branch.
  pure val OWNER = 1
  // The reader: read and write on V only while granted; withheld H.
  pure val READER = 2
  pure val AUDIENCES = Set(OWNER, READER)
  pure val VALUES = 3
  // A field the audience may not observe.
  pure val WITHHELD = -1

  // One branch reference: whether it exists, its durability, protection
  // (merges into it need an approver; it cannot be deleted), the protection
  // a lagging fork still owes (mutant only), sharing (merges into it are gated
  // even when open), the branch it is a gesture of (-1 for none), its two
  // rows, and the merge base of its rows against main.
  type Br = {
    live: bool, durable: bool, prot: bool, owesProt: bool, shared: bool, gestureOf: int,
    v: int, h: int, baseV: int, baseH: int,
  }
  // What WAL replay rebuilds: branches, the spent-nonce ledger, the grant.
  type Root = { br: int -> Br, spent: bool, readerSeesV: bool }
  type Answer = { aud: int, got: (int, int), want: (int, int), tag: str, hadPrior: bool, prior: (int, int) }
  type Publish = { branch: int, changedV: bool, changedH: bool, woke: bool }
  type Merged = { tgt: int, actor: int, approved: bool, prot: bool }
  type Gesture = { drags: int, syncsAtBegin: int, adoptDrags: int, adoptSyncs: int, droppedDrags: int, flushed: bool }

  type St = {
    phase: str,
    // Session: "idle", "counted" (counted, fence not yet checked),
    // "checked" (fence checked, not yet counted: the mutant's order),
    // "active".
    sessions: int -> str,
    // Step-up caller: "idle" or "decided" (a pinned view allowed the proof).
    views: int -> str,
    subscribed: bool,
    inFlight: int,
    mem: Root,
    disk: Root,
    memo: (int, int, int, int) -> (int, int),
    syncs: int,
    // Ghosts.
    lateAdmission: bool, closeRefused: bool, closedAfterRefusal: bool,
    reveals: int, fenceRefusals: int,
    wakes: int, hiddenWakes: int, last: Publish,
    unauthorizedLanding: bool, unapprovedLanding: bool, protectedDeleted: bool,
    discardedAtClose: bool,
    merged: Merged,
    answer: Answer, served: (int, int, int, int) -> (int, int),
    gesture: Gesture,
    lastOp: str,
  }

  pure val dead: Br = {
    live: false, durable: true, prot: false, owesProt: false, shared: false, gestureOf: -1,
    v: 0, h: 0, baseV: 0, baseH: 0,
  }
  pure val genesis: Root = {
    br: Map(MAIN -> { ...dead, live: true, shared: true }, FORK -> dead, GESTURE -> dead),
    spent: false,
    readerSeesV: true,
  }
  pure val noAnswer: Answer = { aud: 0, got: (0, 0), want: (0, 0), tag: "none", hadPrior: false, prior: (0, 0) }
  pure val noPublish: Publish = { branch: -1, changedV: false, changedH: false, woke: false }
  pure val noGesture: Gesture = { drags: 0, syncsAtBegin: 0, adoptDrags: 0, adoptSyncs: 0, droppedDrags: 0, flushed: false }

  pure def bump(x: int): int = (x + 1) % VALUES

  // ------------------------------------------------------------ disclosure

  pure def mayObserveV(r: Root, aud: int): bool = aud == OWNER or r.readerSeesV
  pure def mayObserveH(aud: int): bool = aud == OWNER

  /// The rows of main `aud` may observe (`Home::observes`).
  pure def project(r: Root, aud: int): (int, int) =
    val main = r.br.get(MAIN)
    (if (mayObserveV(r, aud)) main.v else WITHHELD, if (mayObserveH(aud)) main.h else WITHHELD)

  /// What decides what `aud` may see: `ReadView::posture`.
  pure def fingerprint(r: Root, aud: int): int =
    if (aud == OWNER) 2 else if (r.readerSeesV) 1 else 0

  // ------------------------------------------------------------ census

  pure def counted(st: str): bool = st == "counted" or st == "active"

  /// `Home::census_of`: every live holder by role.
  pure def census(s: St): int =
    CALLERS.filter(c => counted(s.sessions.get(c))).size()
      + CALLERS.filter(c => s.views.get(c) == "decided").size()
      + (if (s.subscribed) 1 else 0)
      + s.inFlight
      + (if (s.mem.br.get(GESTURE).live) 1 else 0)

  pure def open(s: St): bool = s.phase == "open"

  /// `Home::enter_writer` under a normal publication fence (A2): refused once
  /// closing (the mutant refuses only once sealed, as `Fence::Drain` does).
  pure def writable(s: St): bool = if (NORMAL_FENCE_CHECKS_CLOSING) open(s) else s.phase != "closed"

  /// Records a publication or holder admitted after the fence was raised.
  pure def late(before: St, after: St): St = { ...after, lateAdmission: after.lateAdmission or not(open(before)) }

  // ------------------------------------------------------------ publication

  /// A syncing publication of `r`: the WAL flushes in LSN order, so every
  /// memory-only frame before it reaches media too.
  pure def synced(s: St, r: Root, op: str): St = late(s, { ...s, mem: r, disk: r, syncs: s.syncs + 1, lastOp: op })

  /// `Home::notify_live` for a publication on main changing V and/or H.
  pure def notify(s: St, cv: bool, ch: bool): St =
    val visible = cv and mayObserveV(s.mem, READER)
    val woke = s.subscribed and (if (WAKE_ONLY_DISCLOSED) visible else (cv or ch))
    {
      ...s,
      wakes: s.wakes + (if (woke) 1 else 0),
      hiddenWakes: s.hiddenWakes + (if (woke and not(visible)) 1 else 0),
      last: { branch: MAIN, changedV: cv, changedH: ch, woke: woke },
    }

  pure def withBranch(r: Root, b: int, br: Br): Root = { ...r, br: r.br.set(b, br) }

  // ------------------------------------------------------------ state

  var s: St

  action init = s' = {
    phase: "open",
    sessions: CALLERS.mapBy(_ => "idle"),
    views: CALLERS.mapBy(_ => "idle"),
    subscribed: false,
    inFlight: 0,
    mem: genesis,
    disk: genesis,
    memo: Map(),
    syncs: 0,
    lateAdmission: false, closeRefused: false, closedAfterRefusal: false,
    reveals: 0, fenceRefusals: 0,
    wakes: 0, hiddenWakes: 0, last: noPublish,
    unauthorizedLanding: false, unapprovedLanding: false, protectedDeleted: false,
    discardedAtClose: false,
    merged: { tgt: -1, actor: 0, approved: false, prot: false },
    answer: noAnswer, served: Map(),
    gesture: noGesture,
    lastOp: "open",
  }

  // ------------------------------------------------------------ sessions (A1)

  pure def admitted(s: St, c: int): St = late(s, { ...s, sessions: s.sessions.set(c, "active") })

  /// `Holder::admit`, first half: the count, in any phase.
  action sessionCount(c: int): bool = all {
    COUNT_BEFORE_FENCE,
    s.sessions.get(c) == "idle",
    s' = { ...s, sessions: s.sessions.set(c, "counted"), lastOp: "sessionCount" },
  }

  /// `Holder::admit`, second half: the fence; refused once closing.
  action sessionFence(c: int): bool = all {
    COUNT_BEFORE_FENCE,
    s.sessions.get(c) == "counted",
    s' = if (open(s)) { ...admitted(s, c), lastOp: "sessionFence" }
         else { ...s, sessions: s.sessions.set(c, "idle"), lastOp: "sessionRefused" },
  }

  /// The mutant's first half: the fence before any count.
  action sessionCheck(c: int): bool = all {
    not(COUNT_BEFORE_FENCE),
    s.sessions.get(c) == "idle",
    open(s),
    s' = { ...s, sessions: s.sessions.set(c, "checked"), lastOp: "sessionCheck" },
  }

  /// The mutant's second half: the count, whatever the close did meanwhile.
  action sessionCountLate(c: int): bool = all {
    not(COUNT_BEFORE_FENCE),
    s.sessions.get(c) == "checked",
    s' = { ...admitted(s, c), lastOp: "sessionCountLate" },
  }

  /// Dropping an uncommitted transaction returns its count.
  action sessionDrop(c: int): bool = all {
    s.sessions.get(c) == "active",
    s' = { ...s, sessions: s.sessions.set(c, "idle"), lastOp: "sessionDrop" },
  }

  /// `Home::commit` of a session's writes on main or the fork through
  /// the normal fence: a syncing publication, save on a memory-only fork,
  /// whose frame stays in the WAL tail; the session ends.
  action sessionCommit(c: int, b: int, wv: bool, wh: bool): bool = {
    val br = s.mem.br.get(b)
    val after = { ...br, v: if (wv) bump(br.v) else br.v, h: if (wh) bump(br.h) else br.h }
    val done = { ...s, sessions: s.sessions.set(c, "idle") }
    val committed = withBranch(s.mem, b, after)
    val published = if (br.durable) synced(done, committed, "commit")
                    else late(s, { ...done, mem: committed, lastOp: "commit" })
    all {
      s.sessions.get(c) == "active",
      writable(s),
      b == MAIN or b == FORK,
      br.live,
      wv or wh,
      s' = if (b == MAIN) notify(published, wv, wh) else published,
    }
  }

  // ------------------------------------------------------------ close (A1, A2)

  /// `Home::close`, first half: raise the fence.
  action closeRaise: bool = all {
    open(s),
    s' = { ...s, phase: "closing", lastOp: "closeRaise" },
  }

  /// `Home::close`, second half, under the writer lock: refuse with the
  /// census while any holder is live, else discard the memory-only fork
  /// unless its protection forbids deleting it (A10), then seal,
  /// checkpoint and close.
  action closeDecide: bool = {
    val f = s.mem.br.get(FORK)
    val kept = CLOSE_KEEPS_PROTECTED and f.prot
    val discards = CLOSE_DISCARDS_SPECULATIVE and f.live and not(f.durable) and not(kept)
    val closed = if (discards) withBranch(s.mem, FORK, dead) else s.mem
    all {
      s.phase == "closing",
      s' = if (census(s) > 0) { ...s, closeRefused: true, lastOp: "closeRefused" }
           else {
             ...s, phase: "closed", mem: closed, disk: closed,
             closedAfterRefusal: s.closeRefused, discardedAtClose: discards,
             protectedDeleted: s.protectedDeleted or (discards and (f.prot or f.owesProt)),
             lastOp: "closed",
           },
    }
  }

  /// Store checkpoint publication makes the current root recoverable.
  action checkpoint: bool = all { open(s), s' = synced(s, s.mem, "checkpoint") }

  pure def recovered(r: Root): Root = if (RETIRE_GESTURES) withBranch(r, GESTURE, dead) else r

  pure def restart(s: St, op: str): St = {
    ...s,
    phase: "open",
    sessions: CALLERS.mapBy(_ => "idle"),
    views: CALLERS.mapBy(_ => "idle"),
    subscribed: false,
    inFlight: 0,
    mem: recovered(s.disk),
    disk: recovered(s.disk),
    memo: Map(),
    closeRefused: false,
    closedAfterRefusal: false,
    gesture: {
      ...noGesture,
      flushed: s.disk.br.get(GESTURE).live,
      droppedDrags: if (s.mem.br.get(GESTURE).live and not(s.disk.br.get(GESTURE).live)) s.gesture.drags else 0,
    },
    lastOp: op,
  }

  /// `Home::open_shared` after a clean close.
  action reopen: bool = all { s.phase == "closed", s' = restart(s, "reopen") }

  /// A crash anywhere, then `Home::open_shared` replaying what reached media.
  action crash: bool = s' = restart(s, "crash")

  // ------------------------------------------------------------ other holders

  action subscribe: bool = all {
    open(s), not(s.subscribed),
    s' = { ...s, subscribed: true, lastOp: "subscribe" },
  }

  action unsubscribe: bool = all {
    s.subscribed,
    s' = { ...s, subscribed: false, lastOp: "unsubscribe" },
  }

  action claimEffect: bool = all {
    writable(s), s.inFlight == 0,
    s' = late(s, { ...s, inFlight: 1, lastOp: "claimEffect" }),
  }

  /// `Home::report` or `Home::finish_send`, through `Fence::Drain`.
  action settleEffect: bool = all {
    s.inFlight == 1, s.phase != "closed",
    s' = { ...s, inFlight: 0, lastOp: "settleEffect" },
  }

  /// A grant change for the reader on V (revocation or re-grant).
  action setReaderGrant(sees: bool): bool = all {
    writable(s), s.mem.readerSeesV != sees,
    s' = synced(s, { ...s.mem, readerSeesV: sees }, "grant"),
  }

  // ------------------------------------------------------------ gestures (A9)

  /// `Home::begin_gesture`: a memory-only fork of main; no sync.
  action beginGesture: bool = {
    val main = s.mem.br.get(MAIN)
    all {
      open(s), not(s.mem.br.get(GESTURE).live),
      s' = {
        ...s,
        mem: withBranch(s.mem, GESTURE, {
          ...main, durable: false, owesProt: false, gestureOf: MAIN, baseV: main.v, baseH: main.h,
        }),
        gesture: { ...noGesture, syncsAtBegin: s.syncs },
        lastOp: "beginGesture",
      },
    }
  }

  /// A commit on the gesture branch: memory-only, zero syncs.
  action drag(wv: bool): bool = {
    val g = s.mem.br.get(GESTURE)
    all {
      writable(s), g.live,
      s' = late(s, {
        ...s,
        mem: withBranch(s.mem, GESTURE, if (wv) { ...g, v: bump(g.v) } else { ...g, h: bump(g.h) }),
        gesture: { ...s.gesture, drags: s.gesture.drags + 1 },
        lastOp: "drag",
      }),
    }
  }

  /// `Home::adopt_gesture`: the gesture's net change becomes one syncing
  /// commit on main and the gesture closes in the same delta.
  action adoptGesture: bool = {
    val g = s.mem.br.get(GESTURE)
    val main = s.mem.br.get(MAIN)
    val gv = g.v != g.baseV
    val gh = g.h != g.baseH
    val conflict = (gv and main.v != g.baseV and main.v != g.v) or (gh and main.h != g.baseH and main.h != g.h)
    val after = { ...main, v: if (gv) g.v else main.v, h: if (gh) g.h else main.h }
    val r = withBranch(withBranch(s.mem, MAIN, after), GESTURE, dead)
    val published = synced(s, r, "adopt")
    all {
      writable(s), g.live, not(conflict),
      s' = {
        ...notify(published, after.v != main.v, after.h != main.h),
        gesture: { ...s.gesture, adoptDrags: s.gesture.drags, adoptSyncs: s.syncs + 1 - s.gesture.syncsAtBegin },
      },
    }
  }

  /// `Home::cancel_gesture` through `Fence::Drain`: memory-only.
  action cancelGesture: bool = all {
    s.mem.br.get(GESTURE).live, s.phase != "closed",
    s' = { ...s, mem: withBranch(s.mem, GESTURE, dead), lastOp: "cancelGesture" },
  }

  // ------------------------------------------------------------ fork, protection, merge (A6, A7)

  /// `Home::fork` from main, inheriting its protection, power-loss durable or memory-only:
  /// grants and protection in the fork's own delta, which syncs as it
  /// writes home rows (the mutant leaves the protection owed to a second
  /// publication).
  action fork(durable: bool): bool = {
    val main = s.mem.br.get(MAIN)
    val forked = {
      ...main, durable: durable, shared: false, gestureOf: -1, baseV: main.v, baseH: main.h,
      prot: FORK_ATOMIC and main.prot, owesProt: not(FORK_ATOMIC) and main.prot,
    }
    all {
      writable(s), not(s.mem.br.get(FORK).live),
      s' = synced(s, withBranch(s.mem, FORK, forked), "fork"),
    }
  }

  /// The mutant's second publication of the fork's protection.
  action inheritProtection: bool = {
    val f = s.mem.br.get(FORK)
    all {
      writable(s), f.live, f.owesProt,
      s' = synced(s, withBranch(s.mem, FORK, { ...f, prot: true, owesProt: false }), "inheritProtection"),
    }
  }

  /// `Home::delete_branch` of the fork: refused while it is protected.
  action deleteFork: bool = {
    val f = s.mem.br.get(FORK)
    all {
      writable(s), f.live, not(f.prot),
      s' = { ...synced(s, withBranch(s.mem, FORK, dead), "deleteFork"), protectedDeleted: s.protectedDeleted or f.owesProt },
    }
  }

  action protect(b: int): bool = {
    val br = s.mem.br.get(b)
    all {
      writable(s), b == MAIN or b == FORK, br.live, not(br.prot),
      s' = synced(s, withBranch(s.mem, b, { ...br, prot: true }), "protect"),
    }
  }

  /// `Home::merge_branch` of `src` into `tgt` (main and the fork, either
  /// way) by `actor`, approved or not: refused on a row both sides changed
  /// since the base, a no-op when the source changed nothing, and admitted
  /// through `admit_merge` / `RebacMergeGate::admit` otherwise.
  action merge(src: int, tgt: int, actor: int, approved: bool): bool = {
    val f = s.mem.br.get(FORK)
    val from = s.mem.br.get(src)
    val into = s.mem.br.get(tgt)
    val sv = from.v != f.baseV
    val sh = from.h != f.baseH
    val tv = sv and from.v != into.v
    val th = sh and from.h != into.h
    val conflict = (tv and into.v != f.baseV) or (th and into.h != f.baseH)
    val rights = actor == OWNER or (not(th) and (not(tv) or s.mem.readerSeesV))
    val gated = into.prot or (GATE_SHARED_TARGETS and into.shared)
    val admitted = (not(into.prot) or approved or not(APPROVAL_REQUIRED)) and (not(gated) or rights)
    val landed = { ...into, v: if (tv) from.v else into.v, h: if (th) from.h else into.h }
    val newBase = { ...f, baseV: if (tv) from.v else f.baseV, baseH: if (th) from.h else f.baseH }
    val forkAfter = if (tgt == FORK) { ...landed, baseV: newBase.baseV, baseH: newBase.baseH } else newBase
    val r0 = withBranch(s.mem, tgt, landed)
    val r = withBranch(r0, FORK, if (tgt == FORK) forkAfter else { ...r0.br.get(FORK), baseV: newBase.baseV, baseH: newBase.baseH })
    val published = {
      ...synced(s, r, "merge"),
      unauthorizedLanding: s.unauthorizedLanding or ((into.shared or into.prot or into.owesProt) and not(rights)),
      unapprovedLanding: s.unapprovedLanding or ((into.prot or into.owesProt) and not(approved)),
      merged: { tgt: tgt, actor: actor, approved: approved, prot: into.prot },
    }
    all {
      writable(s), f.live,
      (src == FORK and tgt == MAIN) or (src == MAIN and tgt == FORK),
      tv or th, not(conflict), admitted,
      s' = if (tgt == MAIN) notify(published, tv, th) else published,
    }
  }

  // ------------------------------------------------------------ step-up (A4, A5)

  /// `ReadView::step_up` on a pinned view: allowed only while the proof's
  /// nonce is unspent at the view's root.
  action stepUpDecide(c: int): bool = all {
    open(s), s.views.get(c) == "idle", not(s.mem.spent),
    s' = { ...s, views: s.views.set(c, "decided"), lastOp: "stepUpDecide" },
  }

  /// `Tx::spend_fresh_auth` and its commit, then the reveal: a commit whose
  /// re-checked nonce read changed conflicts at the fence.
  action stepUpSpend(c: int): bool = {
    val done = { ...s, views: s.views.set(c, "idle") }
    val spent = { ...s.mem, spent: true }
    all {
      writable(s), s.views.get(c) == "decided",
      s' = if (SPEND_FENCED and s.mem.spent)
             { ...done, fenceRefusals: s.fenceRefusals + 1, lastOp: "spendRefused" }
           else if (SPEND_DURABLE) { ...synced(done, spent, "spend"), reveals: s.reveals + 1 }
           else late(s, { ...done, mem: spent, reveals: s.reveals + 1, lastOp: "spend" }),
    }
  }

  action stepUpRelease(c: int): bool = all {
    s.views.get(c) == "decided",
    s' = { ...s, views: s.views.set(c, "idle"), lastOp: "stepUpRelease" },
  }

  // ------------------------------------------------------------ tier-two memo (A8)

  /// `JobContext::ask` over a view of main for `aud`. The key holds the
  /// values the producer read where production holds their footprint versions,
  /// which move whenever a disclosed value does.
  action query(aud: int): bool = {
    val main = s.mem.br.get(MAIN)
    val want = project(s.mem, aud)
    val fp = fingerprint(s.mem, aud)
    val key = if (MEMO_BOUND_TO_DISCLOSURE) (aud, fp, main.v, main.h) else (0, 0, main.v, main.h)
    val truth = (aud, fp, main.v, main.h)
    val hit = s.memo.keys().contains(key)
    val got = if (hit) s.memo.get(key) else want
    val hadPrior = s.served.keys().contains(truth)
    all {
      open(s),
      s' = {
        ...s,
        memo: if (hit) s.memo else s.memo.put(key, want),
        served: s.served.put(truth, want),
        answer: {
          aud: aud, got: got, want: want, tag: if (hit) "Reused" else "Produced",
          hadPrior: hadPrior, prior: if (hadPrior) s.served.get(truth) else (0, 0),
        },
        lastOp: "query",
      },
    }
  }

  /// Eviction of every tier-two entry.
  action evictMemo: bool = all {
    s.memo.keys().size() > 0,
    s' = { ...s, memo: Map(), lastOp: "evictMemo" },
  }

  // ------------------------------------------------------------ system

  action step = {
    nondet c = CALLERS.oneOf()
    nondet b = Set(MAIN, FORK).oneOf()
    nondet wv = Set(true, false).oneOf()
    nondet wh = Set(true, false).oneOf()
    nondet aud = AUDIENCES.oneOf()
    nondet approved = Set(true, false).oneOf()
    nondet durable = Set(true, false).oneOf()
    any {
      sessionCount(c), sessionFence(c), sessionCheck(c), sessionCountLate(c), sessionDrop(c),
      sessionCommit(c, b, wv, wh),
      closeRaise, closeDecide, reopen, crash, checkpoint,
      subscribe, unsubscribe, claimEffect, settleEffect, setReaderGrant(wv),
      beginGesture, drag(wv), adoptGesture, cancelGesture,
      fork(durable), inheritProtection, deleteFork, protect(b),
      merge(b, 1 - b, aud, approved),
      stepUpDecide(c), stepUpSpend(c), stepUpRelease(c),
      query(aud), evictMemo,
    }
  }

  // ------------------------------------------------------------ properties

  val closedHasNoHolder = s.phase == "closed" implies and {
    CALLERS.forall(c => s.sessions.get(c) != "active" and s.sessions.get(c) != "checked"),
    CALLERS.forall(c => s.views.get(c) == "idle"),
    not(s.subscribed),
    s.inFlight == 0,
    not(s.mem.br.get(GESTURE).live),
  }
  val noRecoveredGesture = (s.lastOp == "crash" or s.lastOp == "reopen") implies not(s.mem.br.get(GESTURE).live)
  val noLateAdmission = not(s.lateAdmission)
  val noHiddenWake = s.hiddenWakes == 0
  val singleUseNonce = s.reveals <= 1
  val noUnauthorizedLanding = not(s.unauthorizedLanding)
  val protectionHonored = not(s.unapprovedLanding) and not(s.protectedDeleted)
  val answersFaithful = s.answer.got == s.answer.want
  val closedKeepsNoSpeculative = s.phase == "closed" implies {
    val f = s.mem.br.get(FORK)
    not(f.live and not(f.durable) and not(f.prot))
  }
  val safety = and {
    closedHasNoHolder, noRecoveredGesture, noLateAdmission, noHiddenWake, singleUseNonce,
    noUnauthorizedLanding, protectionHonored, answersFaithful, closedKeepsNoSpeculative,
  }

  /// A close was refused while a holder was live, and the home then closed
  /// once that holder left.
  val witnessCloseRefusedThenClosed = s.phase == "closed" and s.closedAfterRefusal
  /// A gesture dragged at least twice, then adopted, the adopt being the
  /// only sync since the gesture began.
  val witnessGestureAdopted = s.lastOp == "adopt" and s.gesture.adoptDrags >= 2 and s.gesture.adoptSyncs == 1
  /// A dragged gesture that no sync carried to media, lost by a crash.
  val witnessGestureCrashDropped = s.lastOp == "crash" and s.gesture.droppedDrags >= 1
  val witnessFlushedGestureDropped = s.lastOp == "crash" and s.gesture.flushed and not(s.mem.br.get(GESTURE).live)
  /// A subscriber already woken by a visible change is not woken by a
  /// commit on main that changed only the hidden row.
  val witnessHiddenCommitQuiet = and {
    s.lastOp == "commit", s.subscribed, s.wakes >= 1,
    s.last.branch == MAIN, s.last.changedH, not(s.last.changedV), not(s.last.woke),
  }
  /// Two callers decided on the same proof; one revealed, the other was
  /// refused at the commit fence.
  val witnessReplayRefusedAtFence = s.reveals == 1 and s.fenceRefusals >= 1
  /// An answer served before was produced again after the memo lost its
  /// entry, and it is unchanged.
  /// The reader's merge landed on shared main: the gate ran and admitted it
  /// on the reader's own rights.
  val witnessGatedMergeLanded = s.lastOp == "merge" and s.merged.tgt == MAIN and s.merged.actor == READER
  /// An approved merge landed on a protected branch.
  val witnessApprovedProtectedMerge = s.lastOp == "merge" and s.merged.prot and s.merged.approved
  /// A clean close discarded a memory-only fork.
  val witnessSpeculativeDiscarded = s.lastOp == "closed" and s.discardedAtClose
  /// A closed home kept a memory-only fork its protection forbids deleting.
  val witnessProtectedSpeculativeKept = s.phase == "closed" and {
    val f = s.mem.br.get(FORK)
    f.live and not(f.durable) and f.prot
  }
  val witnessMemoWipeKeepsAnswer = and {
    s.lastOp == "query", s.answer.tag == "Produced", s.answer.hadPrior, s.answer.prior == s.answer.got,
  }
}

module Production {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*

  // The Rust trace starts with an authored zero on main. The fork's
  // transaction counts and passes the session fence inside one Home::act.
  type State = { op: str, parent: int, other: int, preview: int, holders: int }
  action start = init
  action replay(o: State): bool =
    if (o.op == "fork") fork(true)
    else if (o.op == "beginGesture") beginGesture
    else if (o.op == "drag") drag(true)
    else if (o.op == "commit") sessionCount(1).then(sessionFence(1)).then(sessionCommit(1, FORK, true, false))
    else if (o.op == "checkpoint") checkpoint
    else all { o.op == "crash", crash }
  def matches(o: State): bool = {
    val g = s.mem.br.get(GESTURE)
    and {
      safety, s.lastOp == o.op,
      s.mem.br.get(MAIN).v == o.parent,
      s.mem.br.get(FORK).live, s.mem.br.get(FORK).v == o.other,
      (if (g.live) g.v else -1) == o.preview,
      census(s) == o.holders,
    }
  }
}

/// A1 negated: the fence is checked before the holder is counted.
module CloseFenceBypass {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = false, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A3 negated: any change on the branch wakes every watch on it.
module HiddenCommitWakes {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = false, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A4 negated: the spend publishes without re-checking the nonce read.
module NonceDoubleSpend {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = false, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A5 negated: `needs_sync` ignores home-row writes, so the spend is not synced.
module SpendNotDurable {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = false,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A6 negated: the fork's protection is copied in a later publication.
module ForkProtectionLags {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = false, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A7 negated: the merge gate is skipped for every unprotected target.
module MergeGateSkipsUnprotected {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = false, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A8 negated: memo entries are keyed by inputs alone, without the posture.
module MemoIgnoresDisclosure {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = false,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A2 negated: the normal fence refuses only once sealed, like a drain.
module ClosingAdmitsPublications {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = false, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A7b negated: a protected target admits a merge without an approver.
module MergeSkipsApproval {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = false,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A10 negated: a clean close discards no memory-only fork.
module CloseKeepsSpeculative {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = false, CLOSE_KEEPS_PROTECTED = true,
  ).*
}

/// A10 negated: a clean close discards a memory-only fork whatever its
/// protection.
module CloseDiscardsProtected {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = true, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = false,
  ).*
}

/// A9 negated: a synced gesture returns with the recovered root.
module RestoresGestures {
  import WholeSystemLifecycle(
    COUNT_BEFORE_FENCE = true, WAKE_ONLY_DISCLOSED = true, SPEND_FENCED = true, SPEND_DURABLE = true,
    FORK_ATOMIC = true, GATE_SHARED_TARGETS = true, MEMO_BOUND_TO_DISCLOSURE = true,
    NORMAL_FENCE_CHECKS_CLOSING = true, APPROVAL_REQUIRED = true,
    RETIRE_GESTURES = false, CLOSE_DISCARDS_SPECULATIVE = true, CLOSE_KEEPS_PROTECTED = true,
  ).*
}
