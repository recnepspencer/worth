/-
The buffer pool's candidate replacement window, maintained by the eviction
order instead of recounted from the frame table.

Mirrors (worth-store-buffer-pool `physical_residency/pool/`)
  eviction/order.rs        `EvictionOrder`, `append_evictable`,
                           `detach_evictable_slot`            -> `Order`, `append`, `detach`
  eviction/order.rs        `evictable_by_scan`                -> `scan`
  candidate_admission.rs   `validate_candidate_replacement_window`
                                                              -> `fixedBytes`, `windowM`

Every WAL-first commit admits two candidate publications (its data frames and
its root's manifests). Admission charges the frames it cannot evict:
`fixed = resident - evictable`. On master (`217dfeb0cd`) `evictable` was
recounted by walking every frame-table slot and testing its eligibility, so
each commit paid for every resident frame: clean frames of superseded roots
accumulate until the pool's frame cap (4,096 by default), and the walk grew
from 8 to 27 µs per commit in a 1,200-commit run.

The eviction order is the selector's list of exactly the eligible frames (the
selector already panics on an ineligible head; `evictable_by_scan` is the
debug-build cross-check run at every candidate admission). Linking a frame
adds its bytes and one frame to the order's totals; unlinking a linked frame
removes them; unlinking a frame that is not linked returns early and changes
nothing. Admission reads the totals.

A frame is a slot and its resident bytes. The order is modelled as a list,
oldest first; the Rust order is a doubly linked list threaded through the
frame table, so linking and unlinking are constant-time pointer updates (the
model's list search is specification, not cost: costs are `TimeM` ticks).

  * `run_totals_eq_scan`: from an empty order, every sequence of links and
    unlinks keeps the totals equal to a recount of the order's members;
  * `fixed_bytes_eq_scan`, `admission_eq_scan`: candidate admission decides
    exactly as with the recount, for every resident total and frame size;
  * `relink_refused`, `detach_unlinked_keeps`: linking a linked frame fails
    closed (no order); unlinking an unlinked frame changes nothing;
  * `detach_never_underflows`: a linked frame's bytes never exceed the totals;
  * `window_steps_constant`, `scan_steps_grow`: admission reads the window in
    one step whatever the table size; the recount takes one step per slot;
  * `vector_*`: decided totals replayed on a real pool by
    `replacement_window_reproduces_the_lean_model_vectors`;
  * `mutant_unchecked_detach_is_caught`: subtracting before the linkage
    check (unlinking an unlinked frame) drifts from the recount;
    `mutant_append_without_bytes_is_caught`: counting the frame but not its
    bytes drifts too.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-buffer-pool/src/physical_residency/pool/eviction/order.rs:3-21 sha256:1446e923f7013e56f4c8991b38ab184d916c47ef46c3a0cbc08a9f012c0a648b
-- proof-mirror: workspaces/worth-store/crates/worth-store-buffer-pool/src/physical_residency/pool/eviction/order.rs:32-120 sha256:1bf9316d6ffb742b74149cb1930d1bc4b1aa65a56a852590c95b846c4e6b179d
-- proof-mirror: workspaces/worth-store/crates/worth-store-buffer-pool/src/physical_residency/pool/candidate_admission.rs:115-161 sha256:f6e035fbd0fa4f590f9f26ddf409f257ee5d78a0f749b097416554178472654d

namespace EvictionReplacementWindow

structure Frame where
  slot : Nat
  bytes : Nat
deriving DecidableEq, Repr

structure Order where
  members : List Frame
  bytes : Nat
  frames : Nat
deriving DecidableEq, Repr

def empty : Order := ⟨[], 0, 0⟩

def sumBytes : List Frame → Nat
  | [] => 0
  | f :: rest => f.bytes + sumBytes rest

/-- `evictable_by_scan`: bytes and frames recounted from the members. -/
def scan (members : List Frame) : Nat × Nat := (sumBytes members, members.length)

/-- The linked frame for `slot` and the order without it (the doubly linked
list's unlink of one slot). -/
def unlink (slot : Nat) : List Frame → Option (Frame × List Frame)
  | [] => none
  | f :: rest =>
    if f.slot = slot then some (f, rest)
    else (unlink slot rest).map fun (g, r) => (g, f :: r)

def linked (o : Order) (slot : Nat) : Bool := (unlink slot o.members).isSome

/-- `append_evictable`: link at the tail, adding its bytes and one frame. -/
def append (o : Order) (f : Frame) : Order :=
  ⟨o.members ++ [f], o.bytes + f.bytes, o.frames + 1⟩

/-- `detach_evictable_slot`: an unlinked slot returns early; a linked one
leaves the order with its bytes and one frame. -/
def detach (o : Order) (slot : Nat) : Order :=
  match unlink slot o.members with
  | none => o
  | some (f, rest) => ⟨rest, o.bytes - f.bytes, o.frames - 1⟩

inductive Op
  | link (f : Frame)
  | unlinkSlot (slot : Nat)
deriving DecidableEq, Repr

/-- One order transition. Callers link only an unlinked frame (one that was
just detached by a pin, or that just became resident); a relink would
corrupt the Rust list, so the model refuses it. -/
def step (o : Order) : Op → Option Order
  | .link f => if linked o f.slot then none else some (append o f)
  | .unlinkSlot slot => some (detach o slot)

def run (o : Order) : List Op → Option Order
  | [] => some o
  | op :: ops => (step o op).bind fun next => run next ops

/-! ## Totals equal the recount -/

def Inv (o : Order) : Prop := (o.bytes, o.frames) = scan o.members

theorem sumBytes_append (l : List Frame) (f : Frame) :
    sumBytes (l ++ [f]) = sumBytes l + f.bytes := by
  induction l with
  | nil => simp [sumBytes]
  | cons g rest ih => simp [sumBytes, ih]; omega

theorem unlink_parts (slot : Nat) :
    ∀ (l : List Frame) (f : Frame) (r : List Frame), unlink slot l = some (f, r) →
      sumBytes l = f.bytes + sumBytes r ∧ l.length = r.length + 1
  | [], f, r, h => by simp [unlink] at h
  | g :: rest, f, r, h => by
    unfold unlink at h
    by_cases hs : g.slot = slot
    · simp [hs] at h
      obtain ⟨rfl, rfl⟩ := h
      simp [sumBytes]
    · simp [hs] at h
      obtain ⟨g', r', hu, rfl, rfl⟩ := h
      have ih := unlink_parts slot rest g' r' hu
      simp [sumBytes, ih.1, ih.2]
      omega

theorem append_inv (o : Order) (f : Frame) (h : Inv o) : Inv (append o f) := by
  unfold Inv scan at *
  simp only [Prod.mk.injEq] at h
  simp [append, sumBytes_append, h.1, h.2]

theorem detach_inv (o : Order) (slot : Nat) (h : Inv o) : Inv (detach o slot) := by
  unfold detach
  split
  · exact h
  · rename_i f rest hu
    have hp := unlink_parts slot o.members f rest hu
    unfold Inv scan at *
    simp only [Prod.mk.injEq] at h ⊢
    constructor <;> omega

theorem step_inv (o o' : Order) (op : Op) (h : Inv o) (hs : step o op = some o') :
    Inv o' := by
  cases op with
  | link f =>
    simp only [step] at hs
    split at hs
    · cases hs
    · cases hs; exact append_inv o f h
  | unlinkSlot slot =>
    simp only [step, Option.some.injEq] at hs
    subst hs; exact detach_inv o slot h

theorem run_inv : ∀ (ops : List Op) (o o' : Order), Inv o → run o ops = some o' → Inv o'
  | [], o, o', h, hr => by simp [run] at hr; subst hr; exact h
  | op :: ops, o, o', h, hr => by
    simp only [run] at hr
    cases hs : step o op with
    | none => simp [hs] at hr
    | some next =>
      simp [hs] at hr
      exact run_inv ops next o' (step_inv o next op h hs) hr

theorem run_totals_eq_scan (ops : List Op) (o : Order) (hr : run empty ops = some o) :
    (o.bytes, o.frames) = scan o.members :=
  run_inv ops empty o (by simp [Inv, empty, scan, sumBytes]) hr

/-! ## Admission decides as with the recount -/

/-- `fixed_bytes`: resident bytes the selector cannot evict. -/
def fixedBytes (resident evictable : Nat) : Nat := resident - evictable

/-- The replacement-window admission: fixed bytes plus the largest frame
fit the resident ceiling, and fixed frames plus one fit the frame cap. -/
def admits (resident entries maxFrame residentLimit frameLimit : Nat)
    (window : Nat × Nat) : Bool :=
  decide (fixedBytes resident window.1 + maxFrame ≤ residentLimit) &&
    decide (entries - window.2 + 1 ≤ frameLimit)

theorem fixed_bytes_eq_scan (ops : List Op) (o : Order) (resident : Nat)
    (hr : run empty ops = some o) :
    fixedBytes resident o.bytes = fixedBytes resident (scan o.members).1 := by
  rw [← run_totals_eq_scan ops o hr]

theorem admission_eq_scan (ops : List Op) (o : Order)
    (resident entries maxFrame residentLimit frameLimit : Nat)
    (hr : run empty ops = some o) :
    admits resident entries maxFrame residentLimit frameLimit (o.bytes, o.frames) =
      admits resident entries maxFrame residentLimit frameLimit (scan o.members) := by
  rw [← run_totals_eq_scan ops o hr]

/-! ## Fail-closed transitions -/

theorem relink_refused (o : Order) (f : Frame) (h : linked o f.slot = true) :
    step o (.link f) = none := by
  simp [step, h]

theorem detach_unlinked_keeps (o : Order) (slot : Nat) (h : linked o slot = false) :
    detach o slot = o := by
  unfold linked at h
  unfold detach
  cases hu : unlink slot o.members with
  | none => rfl
  | some p => simp [hu] at h

theorem detach_never_underflows (ops : List Op) (o : Order) (slot : Nat) (f : Frame)
    (rest : List Frame) (hr : run empty ops = some o)
    (hu : unlink slot o.members = some (f, rest)) :
    f.bytes ≤ o.bytes ∧ 1 ≤ o.frames := by
  have h := run_totals_eq_scan ops o hr
  have hp := unlink_parts slot o.members f rest hu
  simp only [scan, Prod.mk.injEq] at h
  omega

/-! ## Step bounds (`TimeM`) -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- A frame-table slot: its frame and whether the selector may evict it. -/
structure Slot where
  frame : Frame
  eligible : Bool

/-- Admission reads the maintained totals: one step. -/
def windowM (o : Order) : TimeM (Nat × Nat) := ⟨(o.bytes, o.frames), 1⟩

/-- The superseded admission: visit every table slot, eligible or not. -/
def scanTableM : List Slot → TimeM (Nat × Nat)
  | [] => ⟨(0, 0), 0⟩
  | s :: rest =>
    let r := scanTableM rest
    if s.eligible then ⟨(s.frame.bytes + r.val.1, r.val.2 + 1), r.steps + 1⟩
    else ⟨r.val, r.steps + 1⟩

/-- Linking and unlinking are constant pointer updates in the Rust list. -/
def appendM (o : Order) (f : Frame) : TimeM Order := ⟨append o f, 4⟩
def detachM (o : Order) (slot : Nat) : TimeM Order := ⟨detach o slot, 6⟩

theorem window_steps_constant (o : Order) (table : List Slot) :
    (windowM o).steps = 1 ∧ (windowM o).steps ≤ (scanTableM table).steps + 1 := by
  refine ⟨rfl, ?_⟩
  simp [windowM]

theorem scan_steps_grow (table : List Slot) : (scanTableM table).steps = table.length := by
  induction table with
  | nil => rfl
  | cons s rest ih =>
    simp only [scanTableM]
    split <;> simp [ih]

theorem link_unlink_steps_constant (o : Order) (f : Frame) (slot : Nat) :
    (appendM o f).steps + (detachM o slot).steps = 10 := rfl

/-- The recount over a table whose eligible slots are exactly the order's
members (the debug cross-check's premise) is the order's recount. -/
def eligibleFrames : List Slot → List Frame
  | [] => []
  | s :: rest => if s.eligible then s.frame :: eligibleFrames rest else eligibleFrames rest

theorem scan_table_val (table : List Slot) :
    (scanTableM table).val = scan (eligibleFrames table) := by
  induction table with
  | nil => rfl
  | cons s rest ih =>
    simp only [scanTableM, eligibleFrames]
    split
    · simp [ih, scan, sumBytes]
    · exact ih

/-! ## Conformance vectors

Slots 1..4 hold frames of 32, 16, 24 and 32 bytes. The Rust replay drives a
real pool: load 1 and 2 (released, so linked), pin 1, load 3, release 1, pin
2 twice, release 2 twice, then load 4 into a full pool, which evicts the
oldest linked frame (3) before 4 links. -/

def a : Frame := ⟨1, 32⟩
def b : Frame := ⟨2, 16⟩
def c : Frame := ⟨3, 24⟩
def d : Frame := ⟨4, 32⟩

def replayOps : List Op :=
  [.link a, .link b, .unlinkSlot 1, .link c, .link a, .unlinkSlot 2,
    .unlinkSlot 2, .link b, .unlinkSlot 3, .link d]

def totalsTrace : Order → List Op → List (Nat × Nat)
  | _, [] => []
  | o, op :: ops =>
    match step o op with
    | none => []
    | some next => (next.bytes, next.frames) :: totalsTrace next ops

theorem vector_replay_totals :
    totalsTrace empty replayOps =
      [(32, 1), (48, 2), (16, 1), (40, 2), (72, 3), (56, 2), (56, 2), (72, 3),
        (48, 2), (80, 3)] := by decide

theorem vector_replay_order :
    (run empty replayOps).map (·.members) = some [a, b, d] := by decide

theorem vector_replay_matches_scan :
    (run empty replayOps).map (fun o => ((o.bytes, o.frames), scan o.members)) =
      some ((80, 3), (80, 3)) := by decide

/-! ## Mutants -/

/-- Subtracts the frame's bytes before checking that it is linked. -/
def detachUnchecked (o : Order) (f : Frame) : Order :=
  match unlink f.slot o.members with
  | none => ⟨o.members, o.bytes - f.bytes, o.frames - 1⟩
  | some (g, rest) => ⟨rest, o.bytes - g.bytes, o.frames - 1⟩

theorem mutant_unchecked_detach_is_caught :
    let o := detachUnchecked (detachUnchecked (append (append empty a) b) a) a
    (o.bytes, o.frames) ≠ scan o.members := by decide

/-- Counts the frame but not its bytes. -/
def appendWithoutBytes (o : Order) (f : Frame) : Order :=
  ⟨o.members ++ [f], o.bytes, o.frames + 1⟩

theorem mutant_append_without_bytes_is_caught :
    let o := appendWithoutBytes empty a
    (o.bytes, o.frames) ≠ scan o.members := by decide

end EvictionReplacementWindow
