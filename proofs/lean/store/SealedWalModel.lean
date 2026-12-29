/- Assumptions & Code-Path Map
The sealed-receipt WAL model: its states, the step relation, the invariant
every reachable state keeps, and the crash and chunked-record theorems.
SealedWalReceipt.lean states the assumptions (A1 to A3) and the full
code-path map and holds the conformance traces; SealedWalChunkedRecovery.lean
relates a crash inside a chunk sequence to the prefix before its Begin.

Code paths the step relation stands for: recovery repairs the tail
(crates/worth-store/src/recovery/mod.rs `reserve`), a chunked record's frames
(crates/worth-store/src/wal/frame.rs `ChunkedRecord`), and the reassembly that
admits an End only after every chunk (crates/worth-store/src/kernel/chunk_reassembly.rs
`chunk_step`). SealedWalReceipt.lean, which imports this file, states the
assumptions A1 to A3, the full map and the conformance vectors.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors.rs::commit_and_reopen_stamps_match_the_sealed_receipt_trace
  crates/worth-store/tests/suite/formal_vectors/chunked.rs::chunked_commits_and_cut_sequences_match_the_sealed_receipt_trace
-/

namespace SealedWalReceipt

structure Stamp where
  epoch : Nat
  lsn : Nat
  deriving DecidableEq, Repr

/-- A chunked record in flight: its stamp, how many of its `total` chunk
frames are written, and, once written whole, how many it received. -/
structure Chunks where
  stamp : Stamp
  received : Nat
  total : Nat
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
  /-- The chunked record whose Begin is written and whose End is not. -/
  pending : Option Chunks
  /-- Every record whose last frame was written: a single frame is one
  chunk of one. -/
  written : List Chunks

def initial : State := ⟨0, 0, .down, [], 0, [], [], none, []⟩

inductive Step : State → State → Prop where
  /-- A commit appends a frame stamped with the serving epoch and next LSN.
  A chunked record owns its round, so no frame lands inside one. -/
  | append {s : State} {e : Nat} (serving : s.phase = .serving e) (idle : s.pending = none) :
      Step s { s with log := s.log ++ [⟨e, s.log.length + 1⟩],
                      issued := s.issued ++ [⟨e, s.log.length + 1⟩],
                      written := s.written ++ [⟨⟨e, s.log.length + 1⟩, 1, 1⟩] }
  /-- A record past one frame writes its Begin chunk under the next stamp. -/
  | appendBegin {s : State} {e n : Nat} (serving : s.phase = .serving e)
      (idle : s.pending = none) (chunked : 2 ≤ n) :
      Step s { s with pending := some ⟨⟨e, s.log.length + 1⟩, 1, n⟩,
                      issued := s.issued ++ [⟨e, s.log.length + 1⟩] }
  /-- A middle chunk: never the last one. -/
  | appendCont {s : State} {p : Chunks} (flight : s.pending = some p)
      (more : p.received + 1 < p.total) :
      Step s { s with pending := some { p with received := p.received + 1 } }
  /-- The End chunk completes the record: only now is it a record. -/
  | appendEnd {s : State} {p : Chunks} (flight : s.pending = some p)
      (last : p.received + 1 = p.total) :
      Step s { s with log := s.log ++ [p.stamp], pending := none,
                      written := s.written ++ [{ p with received := p.received + 1 }] }
  /-- A full sync covers every frame written so far. -/
  | sync {s : State} {e : Nat} (serving : s.phase = .serving e) :
      Step s { s with synced := s.log.length }
  /-- A receipt is minted only for a frame a completed sync covers. -/
  | mint {s : State} {e i : Nat} (serving : s.phase = .serving e) (covered : i < s.synced)
      (present : i < s.log.length) :
      Step s { s with receipts := s.receipts ++ [s.log[i]] }
  /-- A crash keeps a prefix at least as long as the synced one. -/
  | crash {s : State} {k : Nat} (keeps : s.synced ≤ k) (within : k ≤ s.log.length) :
      Step s { s with phase := .down, log := s.log.take k, pending := none }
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

/-- Outside service nothing is in flight. While serving, an in-flight
record holds the next stamp, already issued. -/
def FreshEpochs (s : State) : Prop :=
  (∀ x ∈ s.issued, x.epoch ≤ s.manifest) ∧
    match s.phase with
    | .down | .reading => s.pending = none
    | .reserved => s.pending = none ∧ ∀ x ∈ s.issued, x.epoch < s.manifest
    | .serving e => e = s.manifest ∧
        match s.pending with
        | none => ∀ x ∈ s.issued, x.epoch = e → x.lsn ≤ s.log.length
        | some p => p.stamp = ⟨e, s.log.length + 1⟩ ∧
            ∀ x ∈ s.issued, x.epoch = e → x.lsn ≤ s.log.length + 1

/-- Every record recovery can serve had its last chunk written with every
chunk before it. -/
def WrittenWhole (s : State) : Prop :=
  (∀ w ∈ s.written, w.received = w.total) ∧ ∀ r ∈ s.log, ∃ w ∈ s.written, w.stamp = r

structure Inv (s : State) : Prop where
  synced_le : s.synced ≤ s.log.length
  cut_le : s.cut ≤ s.synced
  receipts : DurableReceipts s
  fresh : FreshEpochs s
  unique : s.issued.Nodup
  whole : WrittenWhole s

theorem inv_initial : Inv initial :=
  ⟨Nat.le_refl 0, Nat.le_refl 0, by simp [DurableReceipts, initial],
    by simp [FreshEpochs, initial], List.nodup_nil, by simp [WrittenWhole, initial]⟩

/-- A serving store has an in-flight record only in the serving phase; a
step from any other phase finds none. -/
theorem idle_unless_serving {s : State} {p : Chunks} (hph : FreshEpochs s)
    (flight : s.pending = some p) : ∃ e, s.phase = .serving e := by
  obtain ⟨_, hph⟩ := hph
  rcases hp : s.phase with _ | _ | _ | e
  · simp [hp, flight] at hph
  · simp [hp, flight] at hph
  · simp [hp, flight] at hph
  · exact ⟨e, rfl⟩

theorem inv_step {s : State} {t : State} (inv : Inv s) (step : Step s t) : Inv t := by
  obtain ⟨hs, hc, hr, ⟨hle, hph⟩, hu, ⟨hw, hl⟩⟩ := inv
  cases step with
  | append serving idle =>
    rename_i e
    simp only [serving, idle] at hph
    obtain ⟨rfl, hlsn⟩ := hph
    refine ⟨by simp; omega, hc, ?_, ⟨?_, ?_⟩, ?_, ⟨?_, ?_⟩⟩
    · intro r mem
      obtain ⟨i, h, hi, eq⟩ := hr r mem
      exact ⟨i, by simp; omega, hi, by rw [List.getElem_append_left h]; exact eq⟩
    · intro x mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · exact hle x mem
      · exact Nat.le_refl _
    · simp only [serving, idle, true_and]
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
    · intro w mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · exact hw w mem
      · rfl
    · intro r mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · obtain ⟨w, wm, eq⟩ := hl r mem
        exact ⟨w, by simp [wm], eq⟩
      · exact ⟨_, List.mem_append_right _ (List.mem_singleton_self _), rfl⟩
  | appendBegin serving idle chunked =>
    rename_i e n
    simp only [serving, idle] at hph
    obtain ⟨rfl, hlsn⟩ := hph
    refine ⟨hs, hc, hr, ⟨?_, ?_⟩, ?_, ⟨hw, hl⟩⟩
    · intro x mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · exact hle x mem
      · exact Nat.le_refl _
    · simp only [serving, true_and]
      intro x mem same
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · have := hlsn x mem same; omega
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
  | appendCont flight more =>
    rename_i p
    obtain ⟨e, hp⟩ := idle_unless_serving ⟨hle, hph⟩ flight
    simp only [hp, flight] at hph
    obtain ⟨rfl, hstamp, hlsn⟩ := hph
    refine ⟨hs, hc, hr, ⟨hle, ?_⟩, hu, ⟨hw, hl⟩⟩
    simp only [hp, true_and]
    exact ⟨hstamp, hlsn⟩
  | appendEnd flight last =>
    rename_i p
    obtain ⟨e, hp⟩ := idle_unless_serving ⟨hle, hph⟩ flight
    simp only [hp, flight] at hph
    obtain ⟨rfl, hstamp, hlsn⟩ := hph
    refine ⟨by simp; omega, hc, ?_, ⟨hle, ?_⟩, hu, ⟨?_, ?_⟩⟩
    · intro r mem
      obtain ⟨i, h, hi, eq⟩ := hr r mem
      exact ⟨i, by simp; omega, hi, by rw [List.getElem_append_left h]; exact eq⟩
    · simp only [hp, true_and]
      intro x mem same
      have := hlsn x mem same
      simp; omega
    · intro w mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · exact hw w mem
      · exact last
    · intro r mem
      simp only [List.mem_append, List.mem_singleton] at mem
      rcases mem with mem | rfl
      · obtain ⟨w, wm, eq⟩ := hl r mem
        exact ⟨w, by simp [wm], eq⟩
      · exact ⟨_, List.mem_append_right _ (List.mem_singleton_self _), rfl⟩
  | sync serving =>
    refine ⟨Nat.le_refl _, by simp; omega, ?_, ⟨hle, hph⟩, hu, ⟨hw, hl⟩⟩
    intro r mem
    obtain ⟨i, h, _, eq⟩ := hr r mem
    exact ⟨i, h, h, eq⟩
  | mint serving covered present =>
    refine ⟨hs, hc, ?_, ⟨hle, hph⟩, hu, ⟨hw, hl⟩⟩
    intro r mem
    simp only [List.mem_append, List.mem_singleton] at mem
    rcases mem with mem | rfl
    · exact hr r mem
    · exact ⟨_, present, covered, rfl⟩
  | crash keeps within =>
    rename_i k
    refine ⟨by simp; omega, hc, ?_, ⟨hle, by simp⟩, hu,
      ⟨hw, fun r mem => hl r (List.mem_of_mem_take mem)⟩⟩
    intro r mem
    obtain ⟨i, h, hi, eq⟩ := hr r mem
    exact ⟨i, by simp; omega, hi, by rw [List.getElem_take]; exact eq⟩
  | settle down =>
    refine ⟨Nat.le_refl _, by simp; omega, ?_, ⟨hle, by simpa [down] using hph⟩, hu, ⟨hw, hl⟩⟩
    intro r mem
    obtain ⟨i, h, _, eq⟩ := hr r mem
    exact ⟨i, h, h, eq⟩
  | deferRead down _ =>
    exact ⟨hs, hc, hr, ⟨hle, by simpa [down] using hph⟩, hu, ⟨hw, hl⟩⟩
  | reserve ready settled =>
    have idle : s.pending = none := by
      rcases ready with h | h <;> simpa [h] using hph
    refine ⟨hs, by simp; omega, hr, ⟨fun x mem => Nat.le_succ_of_le (hle x mem), ?_⟩, hu,
      ⟨hw, hl⟩⟩
    simp only
    exact ⟨idle, fun x mem => Nat.lt_succ_of_le (hle x mem)⟩
  | serve reserved =>
    simp only [reserved] at hph
    obtain ⟨idle, hlt⟩ := hph
    refine ⟨hs, hc, hr, ⟨hle, ?_⟩, hu, ⟨hw, hl⟩⟩
    simp only [idle, true_and]
    exact fun x mem same => absurd (hlt x mem) (by omega)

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

/-- A record past one frame is all or nothing: every record recovery can
serve had its End written after every other chunk, and a crash leaves no
record in flight, so an unfinished chunk sequence is never served. -/
theorem chunked_atomic_recovery {s : State} (reach : Reachable s) :
    (∀ r ∈ s.log, ∃ w ∈ s.written, w.stamp = r ∧ w.received = w.total) ∧
      (s.phase = .down → s.pending = none) := by
  have inv := reachable_inv reach
  refine ⟨fun r mem => ?_, fun down => ?_⟩
  · obtain ⟨w, wm, eq⟩ := inv.whole.2 r mem
    exact ⟨w, wm, eq, inv.whole.1 w wm⟩
  · have := inv.fresh.2
    simp only [down] at this
    exact this

end SealedWalReceipt
