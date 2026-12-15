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

Modeled Rust paths: crates/worth-store/src/store.rs (Store::open, commit),
  crates/worth-store/src/wal/group_commit.rs,
  crates/worth-store/src/recovery/mod.rs, crates/worth-store/src/durability.rs.

Unmodeled Rust paths: torn frames and checksums
  (crates/worth-store/src/recovery/scan.rs, crates/worth-store/src/wal/frame.rs),
  segment rolls and checkpoints (Quint UnifiedCheckpoint.qnt), barrier and
  checkpoint-sync tiers, concurrency of group commit.
-/

namespace SealedWalReceipt

structure Stamp where
  epoch : Nat
  lsn : Nat
  deriving DecidableEq, Repr

inductive Phase where
  | down
  | reading
  | reserved
  | serving (epoch : Nat)
  deriving DecidableEq

structure State where
  /-- The epoch the manifest durably reserved. -/
  manifest : Nat
  /-- The recovery cut the manifest durably recorded. -/
  cut : Nat
  phase : Phase
  /-- Frames in the log, oldest first, by stamp. -/
  log : List Stamp
  /-- How many leading frames a completed power-loss sync covers. -/
  synced : Nat
  /-- Every stamp ever handed to a caller. -/
  issued : List Stamp
  /-- Every `DurablyCommitted` minted. -/
  receipts : List Stamp

def initial : State := ⟨0, 0, .down, [], 0, [], []⟩

inductive Step : State → State → Prop where
  /-- A commit appends a frame stamped with the serving epoch and next LSN. -/
  | append {s : State} {e : Nat} (serving : s.phase = .serving e) :
      Step s { s with log := s.log ++ [⟨e, s.log.length + 1⟩],
                      issued := s.issued ++ [⟨e, s.log.length + 1⟩] }
  /-- A full sync covers every frame written so far. -/
  | sync {s : State} {e : Nat} (serving : s.phase = .serving e) :
      Step s { s with synced := s.log.length }
  /-- A receipt is minted only for a frame a completed sync covers. -/
  | mint {s : State} {e i : Nat} (serving : s.phase = .serving e) (covered : i < s.synced)
      (present : i < s.log.length) :
      Step s { s with receipts := s.receipts ++ [s.log[i]] }
  /-- A crash keeps a prefix at least as long as the synced one. -/
  | crash {s : State} {k : Nat} (keeps : s.synced ≤ k) (within : k ≤ s.log.length) :
      Step s { s with phase := .down, log := s.log.take k }
  /-- Recovery syncs the prefix it found. -/
  | settle {s : State} (down : s.phase = .down) : Step s { s with synced := s.log.length }
  /-- A clean image serves reads without writing or issuing. The model
  abstracts away pages and repairs, keeping the stable-prefix condition. -/
  | deferRead {s : State} (down : s.phase = .down) (stable : s.synced = s.log.length) :
      Step s { s with phase := .reading }
  /-- Recovery reserves the next epoch and records the cut, durably, before
  it touches the tail. -/
  | reserve {s : State} (ready : s.phase = .down ∨ s.phase = .reading)
      (settled : s.synced = s.log.length) :
      Step s { s with manifest := s.manifest + 1, cut := s.log.length, phase := .reserved }
  /-- The torn tail is truncated and commits are served in the reserved epoch. -/
  | serve {s : State} (reserved : s.phase = .reserved) :
      Step s { s with phase := .serving s.manifest }

inductive Reachable : State → Prop where
  | initial : Reachable initial
  | step {s t : State} : Reachable s → Step s t → Reachable t

/-- The receipt the invariant keeps: a minted frame sits in the synced prefix. -/
def DurableReceipts (s : State) : Prop :=
  ∀ r ∈ s.receipts, ∃ i, ∃ h : i < s.log.length, i < s.synced ∧ s.log[i] = r

def FreshEpochs (s : State) : Prop :=
  (∀ x ∈ s.issued, x.epoch ≤ s.manifest) ∧
    match s.phase with
    | .down | .reading => True
    | .reserved => ∀ x ∈ s.issued, x.epoch < s.manifest
    | .serving e => e = s.manifest ∧ ∀ x ∈ s.issued, x.epoch = e → x.lsn ≤ s.log.length

structure Inv (s : State) : Prop where
  synced_le : s.synced ≤ s.log.length
  cut_le : s.cut ≤ s.synced
  receipts : DurableReceipts s
  fresh : FreshEpochs s
  unique : s.issued.Nodup

theorem inv_initial : Inv initial :=
  ⟨Nat.le_refl 0, Nat.le_refl 0, by simp [DurableReceipts, initial],
    by simp [FreshEpochs, initial], List.nodup_nil⟩

theorem inv_step {s t : State} (inv : Inv s) (step : Step s t) : Inv t := by
  obtain ⟨hs, hc, hr, ⟨hle, hph⟩, hu⟩ := inv
  cases step with
  | append serving =>
    rename_i e
    simp only [serving] at hph
    obtain ⟨rfl, hlsn⟩ := hph
    refine ⟨by simp; omega, hc, ?_, ⟨?_, ?_⟩, ?_⟩
    · intro r mem
      obtain ⟨i, h, hi, eq⟩ := hr r mem
      exact ⟨i, by simp; omega, hi, by rw [List.getElem_append_left h]; exact eq⟩
    · intro x mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · exact hle x mem
      · exact Nat.le_refl _
    · simp only [serving, true_and]
      intro x mem same
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · have := hlsn x mem same; simp; omega
      · simp
    · rw [List.nodup_append]
      refine ⟨hu, List.nodup_cons.mpr ⟨List.not_mem_nil, List.nodup_nil⟩, ?_⟩
      intro x mem y ymem same
      simp only [List.mem_singleton] at ymem
      subst ymem
      have := hlsn x mem (by rw [same])
      rw [same] at this
      simp at this
      omega
  | sync serving =>
    refine ⟨Nat.le_refl _, by simp; omega, ?_, ⟨hle, hph⟩, hu⟩
    intro r mem
    obtain ⟨i, h, _, eq⟩ := hr r mem
    exact ⟨i, h, h, eq⟩
  | mint serving covered present =>
    refine ⟨hs, hc, ?_, ⟨hle, hph⟩, hu⟩
    intro r mem
    simp only [List.mem_append, List.mem_singleton] at mem
    rcases mem with mem | rfl
    · exact hr r mem
    · exact ⟨_, present, covered, rfl⟩
  | crash keeps within =>
    rename_i k
    refine ⟨by simp; omega, hc, ?_, ⟨hle, by simp⟩, hu⟩
    intro r mem
    obtain ⟨i, h, hi, eq⟩ := hr r mem
    exact ⟨i, by simp; omega, hi, by rw [List.getElem_take]; exact eq⟩
  | settle down =>
    refine ⟨Nat.le_refl _, by simp; omega, ?_, ⟨hle, by simp [down]⟩, hu⟩
    intro r mem
    obtain ⟨i, h, _, eq⟩ := hr r mem
    exact ⟨i, h, h, eq⟩
  | deferRead _ _ => exact ⟨hs, hc, hr, ⟨hle, trivial⟩, hu⟩
  | reserve ready settled =>
    refine ⟨hs, by simp; omega, hr, ⟨fun x mem => Nat.le_succ_of_le (hle x mem), ?_⟩, hu⟩
    simp only
    exact fun x mem => Nat.lt_succ_of_le (hle x mem)
  | serve reserved =>
    simp only [reserved] at hph
    refine ⟨hs, hc, hr, ⟨hle, ?_⟩, hu⟩
    simp only [true_and]
    exact fun x mem same => absurd (hph x mem) (by omega)

theorem reachable_inv {s : State} (reach : Reachable s) : Inv s := by
  induction reach with
  | initial => exact inv_initial
  | step _ step ih => exact inv_step ih step

/-- Every minted `DurablyCommitted` names a frame inside the synced prefix,
so no crash, however many and wherever they fall, can lose it. -/
theorem receipts_survive_every_crash {s : State} (reach : Reachable s) :
    ∀ r ∈ s.receipts, r ∈ s.log.take s.synced := by
  intro r mem
  have inv := reachable_inv reach
  obtain ⟨i, h, hi, eq⟩ := inv.receipts r mem
  rw [List.mem_iff_getElem]
  exact ⟨i, by simp only [List.length_take]; omega, by rw [List.getElem_take]; exact eq⟩

/-- No stamp is handed out twice, even for a record lost in a crash. -/
theorem stamps_are_never_reissued {s : State} (reach : Reachable s) : s.issued.Nodup :=
  (reachable_inv reach).unique

/-- The recovery cut recorded with a reserved epoch is durable: a later
recovery never finds fewer frames than an earlier one reported. -/
theorem recovery_cut_is_durable {s : State} (reach : Reachable s) : s.cut ≤ s.synced :=
  (reachable_inv reach).cut_le

/-! Executable traces of the store's public operations. -/

/-- Open (or reopen after a power loss): settle, reserve, serve. -/
def reopen (s : State) : State :=
  let lost := { s with phase := .down, log := s.log.take s.synced }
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
           issued := s.issued ++ [⟨servingEpoch s, s.log.length + 1⟩] }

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
    (op : Nat) : Reachable (exec s op).1 ∧ ∃ e', (exec s op).1.phase = .serving e' := by
  have epoch : servingEpoch s = e := by simp [servingEpoch, serving]
  match op with
  | 0 =>
    refine ⟨?_, e, by simp [exec, append, serving]⟩
    have := Reachable.step reach (Step.append serving)
    simpa [exec, append, epoch] using this
  | 1 =>
    refine ⟨?_, e, by simp [exec, strict, append, serving]⟩
    have appended := Reachable.step reach (Step.append serving)
    have synced := Reachable.step appended (Step.sync (e := e) (by simp [serving]))
    have inv := reachable_inv appended
    have minted := Reachable.step synced
      (Step.mint (e := e) (i := s.log.length) (by simp [serving]) (by simp) (by simp))
    simpa [exec, strict, append, epoch] using minted
  | _ + 2 => exact ⟨reopen_is_reachable reach, _, rfl⟩

/-- Every state a trace of store operations reaches is a model state, so the
theorems above hold along every conformance trace. -/
theorem run_is_reachable {s : State} {e : Nat} (reach : Reachable s) (serving : s.phase = .serving e)
    (ops : List Nat) : Reachable (run s ops).1 := by
  induction ops generalizing s e with
  | nil => exact reach
  | cons op ops ih =>
    obtain ⟨next, e', serving'⟩ := exec_is_reachable reach serving op
    exact ih next serving'

/-- The first open of an empty store. -/
def opened : State := reopen initial

theorem opened_is_reachable : Reachable opened := reopen_is_reachable Reachable.initial

def traceOps : List Nat := [1, 0, 0, 1, 0, 2, 0, 2, 1, 1, 0, 2, 2, 0, 1]

/-- Per op: a commit's `(epoch, lsn)`, a reopen's `(epoch, recovered)`. -/
def traceVector : Array Nat :=
  #[1, 1, 1, 2, 1, 3, 1, 4, 1, 5, 2, 4, 2, 5, 3, 4, 3, 5, 3, 6, 3, 7, 4, 6, 5, 6, 5, 7, 5, 8]

theorem trace_vector_conforms : (run opened traceOps).2 = traceVector.toList := by decide

theorem trace_is_reachable : Reachable (run opened traceOps).1 :=
  run_is_reachable opened_is_reachable rfl traceOps

/-! A deferred reader: two clean readers, a lost first memory append, then
a strict write at the same LSN in a fresh epoch. -/

/-- Power loss, then a clean open that only reads. -/
def readAgain (s : State) : State :=
  { s with phase := .reading, log := s.log.take s.synced }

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
  have base : Reachable checkpoint := (exec_is_reachable opened_is_reachable rfl 1).1
  have first := activate_reachable (readAgain_reachable base)
  have lost : Reachable lostAppend := Reachable.step first (Step.append rfl)
  exact (exec_is_reachable (activate_reachable lost) rfl 1).1

/-- Per state: the reported epoch and the last LSN. -/
def deferredVector : Array Nat := #[1, 1, 2, 1, 2, 1, 2, 2, 3, 1, 3, 2]

theorem deferred_conforms :
    [checkpoint, reader, readAgain reader, lostAppend, readAgain lostAppend, rewritten].flatMap
      (fun s => [reported s, s.log.length]) = deferredVector.toList := by decide

end SealedWalReceipt
