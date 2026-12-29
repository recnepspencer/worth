import SealedWalModel

/-
Why a `worth_store::DurablyCommitted` receipt survives every crash, and why
no `(recovery epoch, LSN)` stamp is ever issued for two records.

The model is the WAL as recovery sees it: the frames written so far, how
many of them a completed power-loss sync covers, and the recovery epoch the
manifest durably reserved. A crash keeps some prefix that is at least the
synced one (a power loss keeps exactly the synced frames; a process crash
may keep more, still unsynced). Recovery first makes the prefix it found
durable, then durably reserves the next epoch together with the recovery
cut, and only then truncates the torn tail and serves commits in the new
epoch. Every stamp handed out is recorded, durable or not, because a reader
may have observed it before the crash.

Conformance: `traceVector` is the exact output `worth_store::Store` produces
for `traceOps` (0: a `MemoryOnly` commit, 1: a `StrictFullSync` commit,
2: power loss and reopen). The worth-store suite
(`crates/worth-store/tests/suite/formal_vectors.rs`) replays the ops and compares,
and `trace_vector_conforms` proves this model produces the same numbers through
steps of the relation the theorems are about (`run_is_reachable`).
-/

/- Assumptions & Code-Path Map
System guarantee: every `DurablyCommitted` receipt survives every crash
(`receipts_survive_every_crash`), no stamp is issued twice
(`stamps_are_never_reissued`) and the recovery cut is durable
(`recovery_cut_is_durable`).

Assumptions:
  A1 A durable receipt follows a completed full sync: group commit's durable
     rounds (crates/worth-store/src/wal/group_commit.rs), the receipt type
     (crates/worth-store/src/durability.rs).
  A2 Recovery syncs the prefix, reserves the epoch and cut durably, then
     repairs the tail (crates/worth-store/src/recovery/mod.rs `reserve`,
     crates/worth-store/src/recovery/repair.rs `repair_tail`, or for a clean
     image crates/worth-store/src/manifest/reserve.rs `OpenManifest::reserve`
     on its first write). A clean image, synced in full, permits reads
     before this sequence (`deferRead`); reading alone cannot append or
     mint, and `Store::reserve_epoch` guards every append.
  A3 Environment: a crash keeps at least the synced prefix.
  Reachability: `trace_is_reachable` proves the conformance run is a run of
  the relation the theorems quantify over.

Modeled Rust paths: crates/worth-store/src/store.rs (Store::open),
  crates/worth-store/src/store/admission.rs (commit, commit_owned),
  crates/worth-store/src/wal/group_commit.rs,
  crates/worth-store/src/recovery/mod.rs, crates/worth-store/src/durability.rs.

Chunked records: a record past one WAL frame is written as a contiguous
  Begin, Cont*, End frame sequence under one stamp
  (crates/worth-store/src/wal/frame.rs `ChunkedRecord`,
  crates/worth-store/src/wal/group_commit.rs streaming round). Its stamp is
  issued at Begin; recovery serves the record only once End lands with
  every chunk received (crates/worth-store/src/wal/frame/decode.rs,
  crates/worth-store/src/kernel/chunk_reassembly.rs `chunk_step`), and a
  crash cuts an unfinished sequence whole (`chunked_atomic_recovery`).
  `chunkedTraceVector` is replayed by
  crates/worth-store/tests/suite/formal_vectors/chunked.rs.

Unmodeled Rust paths: torn frames and checksums
  (crates/worth-store/src/recovery/scan.rs, crates/worth-store/src/wal/frame.rs),
  segment rolls and checkpoints (Quint UnifiedCheckpoint.qnt), barrier and
  checkpoint-sync tiers, concurrency of group commit.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors.rs::commit_and_reopen_stamps_match_the_sealed_receipt_trace
  crates/worth-store/tests/suite/formal_vectors/chunked.rs::chunked_commits_and_cut_sequences_match_the_sealed_receipt_trace
  crates/worth-store/tests/suite/quint_traces/chunked.rs::chunked_wal_trace_matches_the_committed_model_trace
  crates/worth-store/tests/suite/formal_vectors/deferred.rs::a_deferred_writer_never_reissues_a_lost_stamp
-/

namespace SealedWalReceipt

/-! Executable traces of the store's public operations. -/

/-- Open (or reopen after a power loss): settle, reserve, serve. -/
def reopen (s : State) : State :=
  let lost := { s with phase := .down, log := s.log.take s.synced, pending := none }
  let settled := { lost with synced := lost.log.length }
  let reserved := { settled with manifest := settled.manifest + 1, cut := settled.log.length,
                                 phase := .reserved }
  { reserved with phase := .serving reserved.manifest }

def servingEpoch (s : State) : Nat :=
  match s.phase with
  | .serving e => e
  | _ => 0

def append (s : State) : State :=
  { s with log := s.log ++ [⟨servingEpoch s, s.log.length + 1⟩],
           issued := s.issued ++ [⟨servingEpoch s, s.log.length + 1⟩],
           written := s.written ++ [⟨⟨servingEpoch s, s.log.length + 1⟩, 1, 1⟩] }

def strict (s : State) : State :=
  let synced := { append s with synced := (append s).log.length }
  { synced with receipts := synced.receipts ++ [⟨servingEpoch s, s.log.length + 1⟩] }

/-- One op and what the store reports for it: a commit's `(epoch, lsn)`,
or a reopen's `(epoch, recovered records)`. -/
def exec (s : State) : Nat → State × List Nat
  | 0 => (append s, [servingEpoch s, s.log.length + 1])
  | 1 => (strict s, [servingEpoch s, s.log.length + 1])
  | _ => let t := reopen s; (t, [t.manifest, t.log.length])

def run (s : State) : List Nat → State × List Nat
  | [] => (s, [])
  | op :: ops =>
    let (t, out) := exec s op
    let (u, rest) := run t ops
    (u, out ++ rest)

theorem reopen_is_reachable {s : State} (reach : Reachable s) : Reachable (reopen s) := by
  have inv := reachable_inv reach
  have crashed := Reachable.step reach (Step.crash (k := s.synced) (by omega) inv.synced_le)
  have settled := Reachable.step crashed (Step.settle (by simp))
  have reserved := Reachable.step settled (Step.reserve (by simp) (by simp))
  exact Reachable.step reserved (Step.serve (by simp))

theorem exec_is_reachable {s : State} {e : Nat} (reach : Reachable s) (serving : s.phase = .serving e)
    (idle : s.pending = none) (op : Nat) :
    Reachable (exec s op).1 ∧ (∃ e', (exec s op).1.phase = .serving e') ∧
      (exec s op).1.pending = none := by
  have epoch : servingEpoch s = e := by simp [servingEpoch, serving]
  match op with
  | 0 =>
    refine ⟨?_, ⟨e, by simp [exec, append, serving]⟩, by simp [exec, append, idle]⟩
    have := Reachable.step reach (Step.append serving idle)
    simpa [exec, append, epoch] using this
  | 1 =>
    refine ⟨?_, ⟨e, by simp [exec, strict, append, serving]⟩, by simp [exec, strict, append, idle]⟩
    have appended := Reachable.step reach (Step.append serving idle)
    have synced := Reachable.step appended (Step.sync (e := e) (by simp [serving]))
    have minted := Reachable.step synced
      (Step.mint (e := e) (i := s.log.length) (by simp [serving]) (by simp) (by simp))
    simpa [exec, strict, append, epoch] using minted
  | _ + 2 => exact ⟨reopen_is_reachable reach, ⟨_, rfl⟩, rfl⟩

/-- Every state a trace of store operations reaches is a model state, so the
theorems above hold along every conformance trace. -/
theorem run_is_reachable {s : State} {e : Nat} (reach : Reachable s) (serving : s.phase = .serving e)
    (idle : s.pending = none) (ops : List Nat) : Reachable (run s ops).1 := by
  induction ops generalizing s e with
  | nil => exact reach
  | cons op ops ih =>
    obtain ⟨next, ⟨e', serving'⟩, idle'⟩ := exec_is_reachable reach serving idle op
    exact ih next serving' idle'

/-- The first open of an empty store. -/
def opened : State := reopen initial

theorem opened_is_reachable : Reachable opened := reopen_is_reachable Reachable.initial

def traceOps : List Nat := [1, 0, 0, 1, 0, 2, 0, 2, 1, 1, 0, 2, 2, 0, 1]

/-- Per op: a commit's `(epoch, lsn)`, a reopen's `(epoch, recovered)`. -/
def traceVector : Array Nat :=
  #[1, 1, 1, 2, 1, 3, 1, 4, 1, 5, 2, 4, 2, 5, 3, 4, 3, 5, 3, 6, 3, 7, 4, 6, 5, 6, 5, 7, 5, 8]

theorem trace_vector_conforms : (run opened traceOps).2 = traceVector.toList := by decide

theorem trace_is_reachable : Reachable (run opened traceOps).1 :=
  run_is_reachable opened_is_reachable rfl rfl traceOps

/-! Records past one frame: a strict chunked commit, and one cut by a crash
after its first chunks, as
crates/worth-store/tests/suite/formal_vectors/chunked.rs replays them. -/

/-- The record the Rust trace commits: 17 MiB, five chunk frames. -/
def chunkCount : Nat := 5

/-- A strict commit of a record written as `n` chunk frames. -/
def chunkedStrict (s : State) (n : Nat) : State :=
  { s with log := s.log ++ [⟨servingEpoch s, s.log.length + 1⟩],
           synced := s.log.length + 1,
           issued := s.issued ++ [⟨servingEpoch s, s.log.length + 1⟩],
           receipts := s.receipts ++ [⟨servingEpoch s, s.log.length + 1⟩],
           written := s.written ++ [⟨⟨servingEpoch s, s.log.length + 1⟩, n, n⟩] }

/-- Reopen, write the Begin and `k - 1` middle chunks of an `n`-chunk
record, lose the process, and reopen. -/
def torn (s : State) (k n : Nat) : State :=
  let t := reopen s
  reopen { t with pending := some ⟨⟨servingEpoch t, t.log.length + 1⟩, k, n⟩,
                  issued := t.issued ++ [⟨servingEpoch t, t.log.length + 1⟩] }

/-- Ops 0 to 2 as `exec`; 3: a strict chunked commit, reporting its
`(epoch, lsn)`; 4: a torn chunked commit, reporting the reopen's
`(epoch, recovered)`. -/
def execChunked (s : State) : Nat → State × List Nat
  | 3 => (chunkedStrict s chunkCount, [servingEpoch s, s.log.length + 1])
  | 4 => let t := torn s 2 chunkCount; (t, [t.manifest, t.log.length])
  | op => exec s op

def runChunked (s : State) : List Nat → State × List Nat
  | [] => (s, [])
  | op :: ops =>
    let (t, out) := execChunked s op
    let (u, rest) := runChunked t ops
    (u, out ++ rest)

theorem chunkedStrict_is_reachable {s : State} {e : Nat} (reach : Reachable s)
    (serving : s.phase = .serving e) (idle : s.pending = none) :
    Reachable (chunkedStrict s chunkCount) := by
  have epoch : servingEpoch s = e := by simp [servingEpoch, serving]
  have begun := Reachable.step reach (Step.appendBegin (n := chunkCount) serving idle (by decide))
  have c1 := Reachable.step begun (Step.appendCont rfl (by simp [chunkCount]))
  have c2 := Reachable.step c1 (Step.appendCont rfl (by simp [chunkCount]))
  have c3 := Reachable.step c2 (Step.appendCont rfl (by simp [chunkCount]))
  have ended := Reachable.step c3 (Step.appendEnd rfl (by simp [chunkCount]))
  have synced := Reachable.step ended (Step.sync (e := e) (by simp [serving]))
  have minted := Reachable.step synced
    (Step.mint (e := e) (i := s.log.length) (by simp [serving]) (by simp) (by simp))
  simpa [chunkedStrict, chunkCount, epoch, idle] using minted

theorem torn_is_reachable {s : State} (reach : Reachable s) :
    Reachable (torn s 2 chunkCount) := by
  have opened := reopen_is_reachable reach
  have begun := Reachable.step opened
    (Step.appendBegin (e := (reopen s).manifest) (n := chunkCount) rfl rfl (by decide))
  have cut := Reachable.step begun (Step.appendCont rfl (by simp [chunkCount]))
  simpa [torn, servingEpoch, reopen, chunkCount] using reopen_is_reachable cut

theorem execChunked_is_reachable {s : State} {e : Nat} (reach : Reachable s)
    (serving : s.phase = .serving e) (idle : s.pending = none) (op : Nat) :
    Reachable (execChunked s op).1 ∧ (∃ e', (execChunked s op).1.phase = .serving e') ∧
      (execChunked s op).1.pending = none := by
  match op with
  | 3 =>
    exact ⟨chunkedStrict_is_reachable reach serving idle, ⟨e, by simp [execChunked,
      chunkedStrict, serving]⟩, by simp [execChunked, chunkedStrict, idle]⟩
  | 4 => exact ⟨torn_is_reachable reach, ⟨_, rfl⟩, rfl⟩
  | 0 => exact exec_is_reachable reach serving idle 0
  | 1 => exact exec_is_reachable reach serving idle 1
  | 2 => exact exec_is_reachable reach serving idle 2
  | n + 5 => exact exec_is_reachable reach serving idle (n + 5)

theorem runChunked_is_reachable {s : State} {e : Nat} (reach : Reachable s)
    (serving : s.phase = .serving e) (idle : s.pending = none) (ops : List Nat) :
    Reachable (runChunked s ops).1 := by
  induction ops generalizing s e with
  | nil => exact reach
  | cons op ops ih =>
    obtain ⟨next, ⟨e', serving'⟩, idle'⟩ := execChunked_is_reachable reach serving idle op
    exact ih next serving' idle'

def chunkedTraceOps : List Nat := [1, 3, 0, 3, 2, 4, 1, 3, 4, 2, 3]

/-- Per op: a commit's `(epoch, lsn)`, a reopen's `(epoch, recovered)`. -/
def chunkedTraceVector : Array Nat :=
  #[1, 1, 1, 2, 1, 3, 1, 4, 2, 4, 4, 4, 4, 5, 4, 6, 6, 6, 7, 6, 7, 7]

theorem chunked_trace_vector_conforms :
    (runChunked opened chunkedTraceOps).2 = chunkedTraceVector.toList := by decide

theorem chunked_trace_is_reachable : Reachable (runChunked opened chunkedTraceOps).1 :=
  runChunked_is_reachable opened_is_reachable rfl rfl chunkedTraceOps

/-! A deferred reader: two clean readers, a lost first memory append, then
a strict write at the same LSN in a fresh epoch. -/

/-- Power loss, then a clean open that only reads. -/
def readAgain (s : State) : State :=
  { s with phase := .reading, log := s.log.take s.synced, pending := none }

/-- A reader's first write: reserve the next epoch with the cut, then serve. -/
def activate (s : State) : State :=
  { s with phase := .serving (s.manifest + 1), manifest := s.manifest + 1, cut := s.log.length }

/-- The epoch the store reports: a reader's is the one its first write
reserves, which the manifest does not yet hold. -/
def reported (s : State) : Nat :=
  match s.phase with
  | .reading => s.manifest + 1
  | _ => s.manifest

theorem activation_runs_the_reported_epoch {s : State} (reading : s.phase = .reading) :
    (activate s).phase = .serving (reported s) := by
  simp [activate, reported, reading]

theorem readAgain_reachable {s : State} (reach : Reachable s) : Reachable (readAgain s) := by
  have le := (reachable_inv reach).synced_le
  have lost := Reachable.step reach (Step.crash (k := s.synced) (by omega) le)
  exact Reachable.step lost (Step.deferRead rfl (by simp [Nat.min_eq_left le]))

theorem activate_reachable {s : State} (reach : Reachable s) :
    Reachable (activate (readAgain s)) := by
  have le := (reachable_inv reach).synced_le
  have reserved := Reachable.step (readAgain_reachable reach)
    (Step.reserve (Or.inr rfl) (by simp [readAgain, Nat.min_eq_left le]))
  exact Reachable.step reserved (Step.serve rfl)

def checkpoint := strict opened
def reader := readAgain checkpoint
def lostAppend := append (activate (readAgain reader))
def rewritten := strict (activate (readAgain lostAppend))

theorem deferred_reachable : Reachable rewritten := by
  have base : Reachable checkpoint := (exec_is_reachable opened_is_reachable rfl rfl 1).1
  have first := activate_reachable (readAgain_reachable base)
  have lost : Reachable lostAppend := Reachable.step first (Step.append rfl rfl)
  exact (exec_is_reachable (activate_reachable lost) rfl rfl 1).1

/-- Per state: the reported epoch and the last LSN. -/
def deferredVector : Array Nat := #[1, 1, 2, 1, 2, 1, 2, 2, 3, 1, 3, 2]

theorem deferred_conforms :
    [checkpoint, reader, readAgain reader, lostAppend, readAgain lostAppend, rewritten].flatMap
      (fun s => [reported s, s.log.length]) = deferredVector.toList := by decide

end SealedWalReceipt
