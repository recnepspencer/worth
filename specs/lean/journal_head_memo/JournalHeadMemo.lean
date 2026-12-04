-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/bundle/publish.rs:374-377 sha256:92aa4608f11d99cc181553db4e63ef5f438763bd7fcebda32043686ae1b0071d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/bundle/publish.rs:251-269 sha256:bb39ea0bf87df82d9b3b2db937513df727cea1a8f874fad244afe258c60d5120
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/head_memo.rs:27-88 sha256:4d52be856474ab3bb25342657d052f79645fdc32a37f1b83b156137a529691e0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/successor.rs:62-75 sha256:e5b9eca626a4abf4278d9ca131b0bf5fbd5fca0c9f01b073757ab84533221b32
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/frame.rs:106-133 sha256:9d2a0d2c917c2205ae1ae18c68dbcd95d197d44418d4508759ae6130497f8a98
/-
Remembered journal head headers in ordered-journal bundle planning.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/
    head_memo.rs                  `remember`, `take`, `remember_heads` -> `stepM` (`commit`, `plan`)
    publication/successor.rs      head header: remembered or read      -> `stepM` (`plan`)
    publication/bundle/publish.rs completed settlement remembers heads -> `commit`
    frame.rs                      `decoded_as` (the header as its record decodes it)

Storage. A persisted record identity names bytes once and forever: a store
step only adds a fresh identity (`persist`). `stored d store r` is the header
`read_header` decodes from record `r`.

The reference planner (`stepR`) reads the head record of every plan. The
memoized planner (`stepM`) remembers, per journal, the head a completed
bundle committed, keyed by its record identity, and uses it only when the
plan's selected head anchor names exactly that record; taking it removes it,
and reopen forgets everything.

  * `stepM_inv`: every remembered header is the one its record decodes to;
  * `run_equiv`: memoized and reference runs answer every plan with the same
    header, over any interleaving of persists, commits, plans and reopens;
  * `remembered_plan_reads_nothing`, `commit_then_plan_reads_nothing`: a plan
    on the head the last completed bundle committed performs 0 record reads;
  * `stale_anchor_reads_and_keeps`: a plan on any other head reads its record
    and leaves the memo unchanged;
  * `vectorTrace_reads`, `vectorTrace_out`: the decided trace the Rust court
    `head_memo_reproduces_the_lean_model_vectors` replays.

Rust realization of `commit`: `decoded_as` decodes the framed header's own
encoded bytes as record `r`. A record is `encode_header ‖ payload` and
`read_header` decodes only that header prefix, so this is `stored d store r`;
the court `a_bundle_framed_on_a_chained_bundle_head_keeps_every_jump_pointer`
checks it against media.
-/

namespace JournalHeadMemo

/-- Header decoded from record bytes as record `own`. -/
abbrev Decode := Nat → Nat → Option Nat

def upd {α : Type} (f : Nat → α) (k : Nat) (v : α) : Nat → α :=
  fun x => if x = k then v else f x

structure St where
  store : Nat → Option Nat
  memo : Nat → Option (Nat × Nat)
  out : List (Option Nat)
  reads : Nat

inductive Op where
  | persist (r b : Nat)
  | commit (j r : Nat)
  | plan (j r : Nat)
  | reopen

def stored (d : Decode) (store : Nat → Option Nat) (r : Nat) : Option Nat :=
  (store r).bind (fun b => d b r)

/-- A fresh identity becomes durable; an existing one never changes. -/
def persist (s : St) (r b : Nat) : St :=
  match s.store r with
  | none => { s with store := upd s.store r (some b) }
  | some _ => s

/-- Frames journal `j`'s successor on head record `r`: the remembered header
is taken only when it names exactly `r`; otherwise the record is read. -/
def planM (d : Decode) (s : St) (j r : Nat) : St :=
  match s.memo j with
  | some (r', h) =>
    if r' = r then { s with memo := upd s.memo j none, out := s.out ++ [some h] }
    else { s with out := s.out ++ [stored d s.store r], reads := s.reads + 1 }
  | none => { s with out := s.out ++ [stored d s.store r], reads := s.reads + 1 }

def stepM (d : Decode) (s : St) : Op → St
  | .persist r b => persist s r b
  | .commit j r => { s with memo := upd s.memo j ((stored d s.store r).map (fun h => (r, h))) }
  | .plan j r => planM d s j r
  | .reopen => { s with memo := fun _ => none }

def stepR (d : Decode) (s : St) : Op → St
  | .persist r b => persist s r b
  | .commit _ _ => s
  | .plan _ r => { s with out := s.out ++ [stored d s.store r], reads := s.reads + 1 }
  | .reopen => s

def runM (d : Decode) (s : St) : List Op → St
  | [] => s
  | op :: ops => runM d (stepM d s op) ops

def runR (d : Decode) (s : St) : List Op → St
  | [] => s
  | op :: ops => runR d (stepR d s op) ops

/-- Every remembered header is the header its record decodes to. -/
def Inv (d : Decode) (s : St) : Prop :=
  ∀ j r h, s.memo j = some (r, h) → stored d s.store r = some h

theorem stored_some_store {d : Decode} {store : Nat → Option Nat} {r h : Nat}
    (hs : stored d store r = some h) : store r ≠ none := by
  intro hn
  simp [stored, hn] at hs

theorem persist_keeps_stored (d : Decode) (s : St) (r b r0 h : Nat)
    (hs : stored d s.store r0 = some h) : stored d (persist s r b).store r0 = some h := by
  unfold persist
  split
  · rename_i hn
    have hne : r0 ≠ r := by
      intro he
      subst he
      exact stored_some_store hs hn
    simp only [stored, upd, if_neg hne]
    exact hs
  · exact hs

theorem plan_store (d : Decode) (s : St) (j r : Nat) : (planM d s j r).store = s.store := by
  unfold planM
  split
  · split <;> rfl
  · rfl

theorem plan_memo_sub (d : Decode) (s : St) (j r j0 : Nat) (x : Nat × Nat)
    (hm : (planM d s j r).memo j0 = some x) : s.memo j0 = some x := by
  unfold planM at hm
  split at hm
  · split at hm
    · simp only [upd] at hm
      split at hm
      · cases hm
      · exact hm
    · exact hm
  · exact hm

theorem plan_out (d : Decode) (s : St) (j r : Nat) (hi : Inv d s) :
    (planM d s j r).out = s.out ++ [stored d s.store r] := by
  unfold planM
  split
  · next r' h hmj =>
    split
    · next he =>
      subst he
      rw [hi j r' h hmj]
    · rfl
  · rfl

theorem persist_memo (s : St) (r b : Nat) : (persist s r b).memo = s.memo := by
  unfold persist
  split <;> rfl

theorem persist_out (s : St) (r b : Nat) : (persist s r b).out = s.out := by
  unfold persist
  split <;> rfl

theorem persist_store_congr (m n : St) (r b : Nat) (hs : m.store = n.store) :
    (persist m r b).store = (persist n r b).store := by
  unfold persist
  rw [hs]
  split <;> simp [hs]

theorem stepM_inv (d : Decode) (s : St) (op : Op) (h : Inv d s) : Inv d (stepM d s op) := by
  cases op with
  | persist r b =>
    intro j r0 h0 hm
    have hm' : s.memo j = some (r0, h0) := by
      rw [← persist_memo s r b]
      exact hm
    exact persist_keeps_stored d s r b r0 h0 (h j r0 h0 hm')
  | commit j r =>
    intro j0 r0 h0 hm
    show stored d s.store r0 = some h0
    have hm' : upd s.memo j ((stored d s.store r).map (fun h => (r, h))) j0 = some (r0, h0) := hm
    simp only [upd] at hm'
    split at hm'
    · cases hst : stored d s.store r with
      | none => rw [hst] at hm'; cases hm'
      | some v =>
        rw [hst] at hm'
        cases hm'
        exact hst
    · exact h j0 r0 h0 hm'
  | plan j r =>
    intro j0 r0 h0 hm
    have hm' := plan_memo_sub d s j r j0 (r0, h0) hm
    show stored d (planM d s j r).store r0 = some h0
    rw [plan_store]
    exact h j0 r0 h0 hm'
  | reopen =>
    intro j0 r0 h0 hm
    cases hm

/-- Same storage and same answers, with the memoized side remembering truly. -/
def Rel (d : Decode) (m r : St) : Prop := m.store = r.store ∧ m.out = r.out ∧ Inv d m

theorem step_rel (d : Decode) (m r : St) (op : Op) (h : Rel d m r) :
    Rel d (stepM d m op) (stepR d r op) := by
  obtain ⟨hs, ho, hi⟩ := h
  refine ⟨?_, ?_, stepM_inv d m op hi⟩
  · cases op with
    | persist r0 b => exact persist_store_congr m r r0 b hs
    | commit j r0 => exact hs
    | plan j r0 =>
      show (planM d m j r0).store = r.store
      rw [plan_store]
      exact hs
    | reopen => exact hs
  · cases op with
    | persist r0 b =>
      show (persist m r0 b).out = (persist r r0 b).out
      rw [persist_out, persist_out]
      exact ho
    | commit j r0 => exact ho
    | plan j r0 =>
      show (planM d m j r0).out = r.out ++ [stored d r.store r0]
      rw [plan_out d m j r0 hi, ho, hs]
    | reopen => exact ho

theorem run_rel (d : Decode) (ops : List Op) (m r : St) (h : Rel d m r) :
    Rel d (runM d m ops) (runR d r ops) := by
  induction ops generalizing m r with
  | nil => exact h
  | cons op ops ih => exact ih _ _ (step_rel d m r op h)

theorem run_equiv (d : Decode) (ops : List Op) (s : St) (h : Inv d s) :
    (runM d s ops).out = (runR d s ops).out :=
  (run_rel d ops s s ⟨rfl, rfl, h⟩).2.1

theorem cold_run_equiv (d : Decode) (ops : List Op) (store : Nat → Option Nat)
    (out : List (Option Nat)) (n : Nat) :
    (runM d ⟨store, fun _ => none, out, n⟩ ops).out = (runR d ⟨store, fun _ => none, out, n⟩ ops).out :=
  run_equiv d ops _ (by intro j r h hm; simp at hm)

theorem remembered_plan_reads_nothing (d : Decode) (s : St) (j r h : Nat)
    (hm : s.memo j = some (r, h)) : (stepM d s (.plan j r)).reads = s.reads := by
  show (planM d s j r).reads = s.reads
  unfold planM
  rw [hm]
  simp

theorem commit_then_plan_reads_nothing (d : Decode) (s : St) (j r h : Nat)
    (hs : stored d s.store r = some h) :
    (stepM d (stepM d s (.commit j r)) (.plan j r)).reads = s.reads := by
  apply remembered_plan_reads_nothing d _ j r h
  show upd s.memo j ((stored d s.store r).map (fun h => (r, h))) j = some (r, h)
  simp [upd, hs]

theorem stale_anchor_reads_and_keeps (d : Decode) (s : St) (j r r' h : Nat)
    (hm : s.memo j = some (r', h)) (hne : r' ≠ r) :
    (stepM d s (.plan j r)).reads = s.reads + 1 ∧ (stepM d s (.plan j r)).memo = s.memo := by
  show (planM d s j r).reads = s.reads + 1 ∧ (planM d s j r).memo = s.memo
  unfold planM
  rw [hm]
  simp [hne]

/-! ## Decided vector trace -/

def vectorDecode : Decode := fun b own => some (b + own)

def vectorTrace : List Op :=
  [.persist 1 10, .commit 0 1, .plan 0 1, .plan 0 1,
   .persist 2 20, .commit 0 2, .plan 0 1, .plan 0 2,
   .reopen, .plan 0 2]

def vectorEnd : St := runM vectorDecode ⟨fun _ => none, fun _ => none, [], 0⟩ vectorTrace

theorem vectorTrace_reads : vectorEnd.reads = 3 := by decide

theorem vectorTrace_out :
    vectorEnd.out = [some 11, some 11, some 11, some 22, some 22] := by decide

end JournalHeadMemo
