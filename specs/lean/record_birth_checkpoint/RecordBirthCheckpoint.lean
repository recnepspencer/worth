/-
One checkpoint per run of row columns in a record birth.

Mirrors
  crates/worth-relational-storage/src/storage/substrate/node_memory.rs
                  `scoped` (deferred attempt, then one checkpoint)  -> `opened`, `attempts`
                  `shared`, `checkpointed` (one checkpoint, once)   -> `Group.cols` in `newG`
                  `reserve` (`reserve_retained_memory_in_stage`)    -> `Ev.node` in `run`
  crates/worth-relational-storage/src/storage/substrate/shared_column.rs
                  `push_using`, `push_value_in`, `push_in`          -> one column's `needs`
  crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_lifecycle/birth.rs
                  `append_reserved_slot_using`                      -> `birth`
  crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_directory.rs
                  `insert_for_request` (two `scoped` writes)        -> `slotLog`, `slotPhys` in `birth`

A funded birth is a sequence of admissions. `Ev.ctl` opens a
`node_memory::checkpointed` scope (`scoped` or `shared`), counted by
`node_memory::CHECKPOINTS`. `Ev.standaloneCtl` opens a standalone admission
checkpoint (`reserve_for_request` / `bulk_bootstrap`), which charges one
controller while open without using `node_memory::checkpointed`. `Ev.node r`
reserves `r` bytes inside the open checkpoint, and those bytes stay charged.
An admission is refused when the retained bytes, one open controller and the
request exceed the budget limit; that is the refusal `reserve_retained_memory`
makes, and `run` reports the retained bytes and the refused request.

Before the change, each row column was its own `scoped` write: a column
whose push needs nodes opened its own checkpoint (`oldG`). After it, each run
of consecutive row columns shares one checkpoint (`newG`). The two slot
directory writes (`own`), the standalone history admissions (`standalone`),
and the presence bits (`own`) keep their own admissions, so every admission
keeps its order and is made under exactly one open controller.
-/

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/node_memory.rs:44-131 sha256:5c3474ef2a3af8418cb03934efda49e41e1ce10d39d2e9bc05e13fd5bfa2a290
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:207-241 sha256:566c0afb4719e95781540a39040a5a19b9885b9c3c147c7683211199354b653c
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_lifecycle/birth.rs:20-87 sha256:849485b721d0770727d1dd0ba1d713c316a08c7761f3a7403aa385b79dc271ce
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/slot_directory.rs:122-141 sha256:9a890c327f1826ff242ceaa371580a2e1ad15372a8be7d3b665a905c0ccfa0e3

namespace RecordBirthCheckpoint

/-! ## Admissions -/

inductive Ev where
  /-- Open one `node_memory::checkpointed` scope; counted by `CHECKPOINTS`. -/
  | ctl
  /-- Open one standalone admission checkpoint (`reserve_for_request` / `bulk_bootstrap`);
  charges one controller while open, not counted by `node_memory::CHECKPOINTS`. -/
  | standaloneCtl
  /-- Reserve `r` node bytes inside the open checkpoint; they stay charged. -/
  | node (r : Nat)
  deriving DecidableEq, Repr

structure Budget where
  ctrl : Nat
  limit : Nat

/-- An admitted retained total, or a refusal with the retained bytes and the
refused request. -/
inductive Outcome where
  | ok (retained : Nat)
  | refused (retained request : Nat)
  deriving DecidableEq, Repr

/-- Admit `es` from `m` retained bytes. -/
def run (b : Budget) : Nat → List Ev → Outcome
  | m, [] => .ok m
  | m, .ctl :: es => if m + b.ctrl ≤ b.limit then run b m es else .refused m b.ctrl
  | m, .standaloneCtl :: es => if m + b.ctrl ≤ b.limit then run b m es else .refused m b.ctrl
  | m, .node r :: es => if m + b.ctrl + r ≤ b.limit then run b (m + r) es else .refused m r

def nodes : List Ev → List Nat
  | [] => []
  | .ctl :: es => nodes es
  | .standaloneCtl :: es => nodes es
  | .node r :: es => r :: nodes es

/-- Count `node_memory::checkpointed` scopes (`node_memory::CHECKPOINTS`). -/
def ctls : List Ev → Nat
  | [] => 0
  | .ctl :: es => ctls es + 1
  | .standaloneCtl :: es => ctls es
  | .node _ :: es => ctls es

def mapNode : List Nat → List Ev
  | [] => []
  | r :: rs => .node r :: mapNode rs

def concat : List (List Nat) → List Nat
  | [] => []
  | n :: ns => n ++ concat ns

/-! ## Before and after -/

/-- A `node_memory::scoped` write that needs nodes opens one checkpoint for them. -/
def opened : List Nat → List Ev
  | [] => []
  | r :: rs => .ctl :: mapNode (r :: rs)

/-- Standalone admissions (`reserve_for_request`, `bulk_bootstrap::charge`): each
node opens its own standalone checkpoint without calling `node_memory::checkpointed`. -/
def standaloneEvs : List Nat → List Ev
  | [] => []
  | r :: rs => .standaloneCtl :: .node r :: standaloneEvs rs

/-- What a birth writes: a run of row columns, a `scoped` structure, or
standalone admissions. -/
inductive Group where
  | cols (needs : List (List Nat))
  | own (needs : List Nat)
  | standalone (needs : List Nat)

def oldCols : List (List Nat) → List Ev
  | [] => []
  | n :: ns => opened n ++ oldCols ns

def oldG : Group → List Ev
  | .cols ns => oldCols ns
  | .own n => opened n
  | .standalone n => standaloneEvs n

/-- `shared`: one checkpoint for the whole run, opened even if no column needs a node. -/
def newG : Group → List Ev
  | .cols ns => .ctl :: mapNode (concat ns)
  | .own n => opened n
  | .standalone n => standaloneEvs n

def trace (g : Group → List Ev) : List Group → List Ev
  | [] => []
  | x :: xs => g x ++ trace g xs

/-- `append_reserved_slot_using`: two slot-directory `scoped` writes
(`logical_by_physical`, `physical_by_logical`), four columns, standalone
history admissions, eight columns, presence bits. -/
def birth (slotLog : List Nat) (slotPhys : List Nat) (c1 : List (List Nat))
    (history : List Nat) (c2 : List (List Nat)) (bits : List Nat) : List Group :=
  [.own slotLog, .own slotPhys, .cols c1, .standalone history, .cols c2, .own bits]

/-! ## Structure lemmas -/

theorem nodes_append (a c : List Ev) : nodes (a ++ c) = nodes a ++ nodes c := by
  induction a with
  | nil => rfl
  | cons e es ih => cases e <;> simp [nodes, ih]

theorem ctls_append (a c : List Ev) : ctls (a ++ c) = ctls a + ctls c := by
  induction a with
  | nil => simp [ctls]
  | cons e es ih => cases e <;> simp [ctls, ih] <;> omega

theorem nodes_mapNode (rs : List Nat) : nodes (mapNode rs) = rs := by
  induction rs with
  | nil => rfl
  | cons r rs ih => simp [mapNode, nodes, ih]

theorem ctls_mapNode (rs : List Nat) : ctls (mapNode rs) = 0 := by
  induction rs with
  | nil => rfl
  | cons r rs ih => simp [mapNode, ctls, ih]

theorem mapNode_append (a c : List Nat) : mapNode (a ++ c) = mapNode a ++ mapNode c := by
  induction a with
  | nil => rfl
  | cons r rs ih => simp [mapNode, ih]

theorem nodes_opened (n : List Nat) : nodes (opened n) = n := by
  cases n with
  | nil => rfl
  | cons r rs => simp [opened, nodes, nodes_mapNode]

theorem nodes_standaloneEvs (n : List Nat) : nodes (standaloneEvs n) = n := by
  induction n with
  | nil => rfl
  | cons r rs ih => simp [standaloneEvs, nodes, ih]

theorem ctls_standaloneEvs (n : List Nat) : ctls (standaloneEvs n) = 0 := by
  induction n with
  | nil => rfl
  | cons r rs ih => simp [standaloneEvs, ctls, ih]

theorem nodes_oldCols (ns : List (List Nat)) : nodes (oldCols ns) = concat ns := by
  induction ns with
  | nil => rfl
  | cons n ns ih => simp [oldCols, concat, nodes_append, nodes_opened, ih]

/-- Both placements make the same node admissions, in the same order. -/
theorem nodes_same (gs : List Group) : nodes (trace oldG gs) = nodes (trace newG gs) := by
  induction gs with
  | nil => rfl
  | cons g gs ih =>
    cases g <;> simp [trace, oldG, newG, nodes_append, nodes_oldCols, nodes, nodes_mapNode, ih]

/-! ## Controllers that cannot refuse -/

/-- Drop every controller admitted after a node (`armed`), and normalize
pre-node standalone controllers to `.ctl` (same budget rule in `run`). -/
def strip : Bool → List Ev → List Ev
  | _, [] => []
  | a, .ctl :: es => if a then strip a es else .ctl :: strip a es
  | a, .standaloneCtl :: es => if a then strip a es else .ctl :: strip a es
  | _, .node r :: es => .node r :: strip true es

/-- After an admitted node, one controller still fits: dropping later
controllers changes no admission, refusal or retained total. -/
theorem run_strip (b : Budget) :
    ∀ (es : List Ev) (a : Bool) (m : Nat), (a = true → m + b.ctrl ≤ b.limit) →
      run b m es = run b m (strip a es) := by
  intro es
  induction es with
  | nil => intro a m _; rfl
  | cons e es ih =>
    intro a m h
    cases e with
    | ctl =>
      cases a with
      | true =>
        simp only [strip, ite_true]
        simp only [run, h rfl, ite_true]
        exact ih true m h
      | false =>
        show run b m (.ctl :: es) = run b m (.ctl :: strip false es)
        simp only [run]
        split
        · exact ih false m (fun h' => nomatch h')
        · rfl
    | standaloneCtl =>
      cases a with
      | true =>
        simp only [strip, ite_true]
        simp only [run, h rfl, ite_true]
        exact ih true m h
      | false =>
        show run b m (.standaloneCtl :: es) = run b m (.ctl :: strip false es)
        simp only [run]
        split
        · exact ih false m (fun h' => nomatch h')
        · rfl
    | node r =>
      simp only [strip, run]
      split
      · exact ih true (m + r) (fun _ => by omega)
      · rfl

theorem strip_mapNode_true (rs : List Nat) (rest : List Ev) :
    strip true (mapNode rs ++ rest) = mapNode rs ++ strip true rest := by
  induction rs with
  | nil => rfl
  | cons r rs ih => simp [mapNode, strip, ih]

theorem strip_standaloneEvs_true (rs : List Nat) (rest : List Ev) :
    strip true (standaloneEvs rs ++ rest) = mapNode rs ++ strip true rest := by
  induction rs with
  | nil => rfl
  | cons r rs ih => simp [standaloneEvs, mapNode, strip, ih]

theorem strip_standaloneEvs (a : Bool) (n : List Nat) (rest : List Ev) :
    strip a (standaloneEvs n ++ rest) =
      match n with
      | [] => strip a rest
      | r :: rs => (if a then [] else [Ev.ctl]) ++ mapNode (r :: rs) ++ strip true rest := by
  cases n with
  | nil => rfl
  | cons r rs =>
    cases a <;> simp [standaloneEvs, strip, mapNode, strip_standaloneEvs_true]

theorem strip_oldCols_true (ns : List (List Nat)) (rest : List Ev) :
    strip true (oldCols ns ++ rest) = mapNode (concat ns) ++ strip true rest := by
  induction ns with
  | nil => rfl
  | cons n ns ih =>
    cases n with
    | nil => simpa [oldCols, opened, concat] using ih
    | cons r rs =>
      simp only [oldCols, opened, concat, List.append_assoc, List.cons_append]
      show strip true (mapNode (r :: rs) ++ (oldCols ns ++ rest)) = _
      rw [strip_mapNode_true, ih,
        show mapNode (r :: (rs ++ concat ns)) = mapNode (r :: rs) ++ mapNode (concat ns) from
          mapNode_append (r :: rs) (concat ns), List.append_assoc]

/-- A run whose columns need some node. -/
def backed : List (List Nat) → Bool
  | [] => false
  | [] :: ns => backed ns
  | (_ :: _) :: _ => true

theorem strip_oldCols_false (ns : List (List Nat)) (rest : List Ev) (h : backed ns = true) :
    strip false (oldCols ns ++ rest) = .ctl :: mapNode (concat ns) ++ strip true rest := by
  induction ns with
  | nil => simp [backed] at h
  | cons n ns ih =>
    cases n with
    | nil => simpa [oldCols, opened, concat, backed] using ih h
    | cons r rs =>
      simp only [oldCols, opened, concat, List.append_assoc, List.cons_append]
      show Ev.ctl :: strip false (mapNode (r :: rs) ++ (oldCols ns ++ rest)) = _
      have hs : strip false (mapNode (r :: rs) ++ (oldCols ns ++ rest)) =
          mapNode (r :: rs) ++ strip true (oldCols ns ++ rest) := by
        show Ev.node r :: strip true (mapNode rs ++ (oldCols ns ++ rest)) = _
        rw [strip_mapNode_true]; rfl
      rw [hs, strip_oldCols_true,
        show mapNode (r :: (rs ++ concat ns)) = mapNode (r :: rs) ++ mapNode (concat ns) from
          mapNode_append (r :: rs) (concat ns), List.append_assoc]

theorem backed_concat (ns : List (List Nat)) (h : backed ns = true) :
    ∃ r rs, concat ns = r :: rs := by
  induction ns with
  | nil => simp [backed] at h
  | cons n ns ih =>
    cases n with
    | nil => simpa [concat] using ih (by simpa [backed] using h)
    | cons r rs => exact ⟨r, rs ++ concat ns, by simp [concat]⟩

def allBacked : List Group → Bool
  | [] => true
  | .cols ns :: gs => backed ns && allBacked gs
  | .own _ :: gs => allBacked gs
  | .standalone _ :: gs => allBacked gs

theorem strip_opened (a : Bool) (n : List Nat) (rest : List Ev) :
    strip a (opened n ++ rest) =
      match n with
      | [] => strip a rest
      | r :: rs => (if a then [] else [Ev.ctl]) ++ mapNode (r :: rs) ++ strip true rest := by
  cases n with
  | nil => rfl
  | cons r rs =>
    cases a <;> simp [opened, strip, mapNode, strip_mapNode_true]

theorem strip_traces (gs : List Group) (h : allBacked gs = true) :
    ∀ a, strip a (trace oldG gs) = strip a (trace newG gs) := by
  induction gs with
  | nil => intro a; rfl
  | cons g gs ih =>
    intro a
    cases g with
    | own n =>
      have ih' := ih (by simpa [allBacked] using h)
      simp only [trace, oldG, newG]
      cases n with
      | nil => simpa [opened] using ih' a
      | cons r rs =>
        rw [strip_opened, strip_opened]
        simp [ih' true]
    | standalone n =>
      have ih' := ih (by simpa [allBacked] using h)
      simp only [trace, oldG, newG]
      cases n with
      | nil => simpa [standaloneEvs] using ih' a
      | cons r rs =>
        rw [strip_standaloneEvs, strip_standaloneEvs]
        simp [ih' true]
    | cols ns =>
      have hb : backed ns = true := by simp [allBacked] at h; exact h.1
      have ih' := ih (by simp [allBacked] at h; exact h.2)
      obtain ⟨r, rs, hc⟩ := backed_concat ns hb
      simp only [trace, oldG, newG]
      cases a with
      | true =>
        rw [strip_oldCols_true]
        simp only [List.cons_append, strip, ite_true]
        rw [hc]
        simp only [mapNode, List.cons_append, strip]
        rw [strip_mapNode_true, ih' true]
      | false =>
        rw [strip_oldCols_false _ _ hb]
        simp only [List.cons_append, strip, Bool.false_eq_true, ite_false]
        rw [hc]
        simp only [mapNode, List.cons_append, strip]
        rw [strip_mapNode_true, ih' true]

/-! ## Theorem A: identical admissions when every run needs a node -/

/-- Every admission, the first refusal with its exact request, and the
retained total are unchanged. -/
theorem same_admissions (b : Budget) (m : Nat) (gs : List Group) (h : allBacked gs = true) :
    run b m (trace oldG gs) = run b m (trace newG gs) := by
  rw [run_strip b _ false m (fun h' => nomatch h'),
    run_strip b (trace newG gs) false m (fun h' => nomatch h'), strip_traces gs h]

/-! ## Theorem B: a birth succeeds exactly when it did, with the same total -/

/-- Whether a run of `es` succeeds, from `m` retained bytes. -/
def ok (b : Budget) (m : Nat) (es : List Ev) : Bool :=
  match run b m es with
  | .ok _ => true
  | .refused _ _ => false

/-- The value of a successful run. -/
def total (b : Budget) (m : Nat) (es : List Ev) : Option Nat :=
  match run b m es with
  | .ok v => some v
  | .refused _ _ => none

theorem run_ctl_of_fits (b : Budget) (m : Nat) (es : List Ev) (h : m + b.ctrl ≤ b.limit) :
    run b m (.ctl :: es) = run b m es := by simp [run, h]

theorem total_congr_prefix (b : Budget) (x y : List Ev)
    (H : ∀ m, total b m x = total b m y) :
    ∀ (p : List Ev) (m : Nat), total b m (p ++ x) = total b m (p ++ y) := by
  intro p
  induction p with
  | nil => intro m; simpa using H m
  | cons e p ih =>
    intro m
    cases e with
    | ctl =>
      by_cases hc : m + b.ctrl ≤ b.limit
      · have := ih m
        simp only [total, List.cons_append, run, hc, ite_true] at this ⊢
        exact this
      · simp [total, run, hc]
    | standaloneCtl =>
      by_cases hc : m + b.ctrl ≤ b.limit
      · have := ih m
        simp only [total, List.cons_append, run, hc, ite_true] at this ⊢
        exact this
      · simp [total, run, hc]
    | node r =>
      by_cases hc : m + b.ctrl + r ≤ b.limit
      · have := ih (m + r)
        simp only [total, List.cons_append, run, hc, ite_true] at this ⊢
        exact this
      · simp [total, run, hc]

/-- An empty run before the history column: its controller is implied by
the history column's first standalone controller, which comes next. -/
theorem total_lone_ctl_before_standalone (b : Budget) (h : Nat) (hs : List Nat) (t : List Ev)
    (m : Nat) :
    total b m (.ctl :: (standaloneEvs (h :: hs) ++ t)) =
      total b m (standaloneEvs (h :: hs) ++ t) := by
  by_cases hc : m + b.ctrl ≤ b.limit
  · simp only [total, run, hc, ite_true]
  · simp [total, run, standaloneEvs, hc]

theorem strip_true_ctl (q t : List Ev) : strip true (q ++ .ctl :: t) = strip true (q ++ t) := by
  induction q with
  | nil => simp [strip]
  | cons e q ih => cases e <;> simp [strip, ih]

theorem strip_after_node (t : List Ev) :
    ∀ (p : List Ev) (a : Bool), nodes p ≠ [] → strip a (p ++ .ctl :: t) = strip a (p ++ t) := by
  intro p
  induction p with
  | nil => intro a hp; simp [nodes] at hp
  | cons e p ih =>
    intro a hp
    cases e with
    | ctl =>
      have hp' : nodes p ≠ [] := by simpa [nodes] using hp
      cases a <;> simp [strip, ih _ hp']
    | standaloneCtl =>
      have hp' : nodes p ≠ [] := by simpa [nodes] using hp
      cases a <;> simp [strip, ih _ hp']
    | node r => simp [strip, strip_true_ctl]

/-- An empty run after the history column: the history node left room for
its controller, so it changes nothing at all. -/
theorem run_lone_ctl_after_node (b : Budget) (m : Nat) (p t : List Ev) (hp : nodes p ≠ []) :
    run b m (p ++ .ctl :: t) = run b m (p ++ t) := by
  rw [run_strip b _ false m (fun h' => nomatch h'), run_strip b (p ++ t) false m (fun h' => nomatch h'),
    strip_after_node t p false hp]

theorem concat_unbacked (ns : List (List Nat)) (h : backed ns = false) : concat ns = [] := by
  induction ns with
  | nil => rfl
  | cons n ns ih =>
    cases n with
    | nil => simpa [concat] using ih (by simpa [backed] using h)
    | cons r rs => simp [backed] at h

theorem oldCols_unbacked (ns : List (List Nat)) (h : backed ns = false) : oldCols ns = [] := by
  induction ns with
  | nil => rfl
  | cons n ns ih =>
    cases n with
    | nil => simpa [oldCols, opened] using ih (by simpa [backed] using h)
    | cons r rs => simp [backed] at h

theorem total_of_run {b : Budget} {m : Nat} {x y : List Ev} (h : run b m x = run b m y) :
    total b m x = total b m y := by simp [total, h]

/-- A funded birth succeeds exactly when it did, with the same retained
total; its history column always funds a node (`from_dense_values_for_request`). -/
theorem same_outcome (b : Budget) (m : Nat) (slotLog : List Nat) (slotPhys : List Nat)
    (c1 : List (List Nat)) (h : Nat) (hs : List Nat) (c2 : List (List Nat)) (bits : List Nat) :
    total b m (trace oldG (birth slotLog slotPhys c1 (h :: hs) c2 bits)) =
      total b m (trace newG (birth slotLog slotPhys c1 (h :: hs) c2 bits)) := by
  cases hb1 : backed c1 <;> cases hb2 : backed c2
  · -- both runs empty
    simp only [birth, trace, oldG, newG, oldCols_unbacked c1 hb1, oldCols_unbacked c2 hb2,
      concat_unbacked c1 hb1, concat_unbacked c2 hb2, mapNode, List.append_nil,
      List.nil_append, List.cons_append]
    rw [← List.append_assoc (opened slotLog) (opened slotPhys),
      ← List.append_assoc (opened slotLog) (opened slotPhys)]
    rw [total_congr_prefix b _ _
      (fun m => total_lone_ctl_before_standalone b h hs (.ctl :: opened bits) m)
      (opened slotLog ++ opened slotPhys) m]
    have := run_lone_ctl_after_node b m
      ((opened slotLog ++ opened slotPhys) ++ standaloneEvs (h :: hs)) (opened bits)
      (by simp [nodes_append, nodes_standaloneEvs])
    simp only [List.append_assoc] at this ⊢
    exact (total_of_run this).symm
  · -- first run empty, second backed
    simp only [birth, trace, oldG, newG, oldCols_unbacked c1 hb1, concat_unbacked c1 hb1,
      mapNode, List.append_nil, List.nil_append, List.cons_append]
    rw [← List.append_assoc (opened slotLog) (opened slotPhys),
      ← List.append_assoc (opened slotLog) (opened slotPhys)]
    rw [total_congr_prefix b _ _
      (fun m => total_lone_ctl_before_standalone b h hs _ m)
      (opened slotLog ++ opened slotPhys) m]
    have hA := same_admissions b m [.own slotLog, .own slotPhys, .standalone (h :: hs), .cols c2, .own bits]
      (by simp [allBacked, hb2])
    simp only [trace, oldG, newG, List.append_nil, List.cons_append, List.append_assoc] at hA ⊢
    exact total_of_run hA
  · -- first run backed, second empty
    simp only [birth, trace, oldG, newG, oldCols_unbacked c2 hb2, concat_unbacked c2 hb2,
      mapNode, List.append_nil, List.nil_append, List.cons_append]
    have hA := same_admissions b m [.own slotLog, .own slotPhys, .cols c1, .standalone (h :: hs), .own bits]
      (by simp [allBacked, hb1])
    simp only [trace, oldG, newG, List.append_nil, List.cons_append] at hA
    rw [total_of_run hA]
    have := run_lone_ctl_after_node b m
      (opened slotLog ++ opened slotPhys ++ Ev.ctl :: (mapNode (concat c1) ++ standaloneEvs (h :: hs)))
      (opened bits)
      (by simp [nodes_append, nodes, nodes_mapNode, nodes_standaloneEvs])
    simp only [List.append_assoc, List.cons_append] at this
    exact (total_of_run this).symm
  · -- both runs backed
    exact total_of_run (same_admissions b m _ (by simp [allBacked, birth, hb1, hb2]))

/-! ## Checkpoints and write attempts -/

/-- A run of row columns opens one `node_memory::checkpointed` scope, whatever
its column count. Standalone history admissions contribute 0 to `ctls`. -/
theorem ctls_new_birth (slotLog slotPhys c1 hist c2 bits) :
    ctls (trace newG (birth slotLog slotPhys c1 hist c2 bits)) =
      ctls (opened slotLog) + ctls (opened slotPhys) + ctls (opened bits) + 2 := by
  simp [birth, trace, newG, ctls_append, ctls, ctls_mapNode, ctls_standaloneEvs]
  omega

def backedCount : List (List Nat) → Nat
  | [] => 0
  | [] :: ns => backedCount ns
  | (_ :: _) :: ns => backedCount ns + 1

theorem ctls_opened_cons (r : Nat) (rs : List Nat) : ctls (opened (r :: rs)) = 1 := by
  simp [opened, ctls, ctls_mapNode]

theorem ctls_oldCols (ns : List (List Nat)) : ctls (oldCols ns) = backedCount ns := by
  induction ns with
  | nil => rfl
  | cons n ns ih =>
    cases n with
    | nil => simpa [oldCols, opened, backedCount] using ih
    | cons r rs => simp [oldCols, ctls_append, ctls_opened_cons, backedCount, ih]; omega

/-- Before: one `node_memory::checkpointed` scope per row column that needs a node. -/
theorem ctls_old_birth (slotLog slotPhys c1 hist c2 bits) :
    ctls (trace oldG (birth slotLog slotPhys c1 hist c2 bits)) =
      ctls (opened slotLog) + ctls (opened slotPhys) + ctls (opened bits) +
        backedCount c1 + backedCount c2 := by
  simp [birth, trace, oldG, ctls_append, ctls_oldCols, ctls_standaloneEvs]
  omega

/-- `scoped` first runs a write without a checkpoint; a write that needs a
node stops and runs again inside one. `shared` runs each write once. -/
def attempts : List (List Nat) → Nat
  | [] => 0
  | [] :: ns => attempts ns + 1
  | (_ :: _) :: ns => attempts ns + 2

theorem attempts_eq (ns : List (List Nat)) : attempts ns = ns.length + backedCount ns := by
  induction ns with
  | nil => rfl
  | cons n ns ih => cases n <;> simp [attempts, backedCount, ih] <;> omega

/-! ## Concrete vectors -/

/-- A fresh partition or cloned shared overlay: both slot-directory writes,
all twelve row columns, and the presence bitset allocate/detach nodes
(`2 + 2 + 1 = 5` `node_memory::checkpointed` scopes vs `2 + 12 + 1 = 15` before). -/
def freshBirth : List Group :=
  birth [64] [48] [[64], [64], [64], [64]] [96, 40]
    [[64], [64], [64], [64], [64], [64], [64], [64]] [48]

example : ctls (trace oldG freshBirth) = 15 := by decide
example : ctls (trace newG freshBirth) = 5 := by decide
example : attempts [[64], [64], [64], [64], [64], [64], [64], [64], [64], [64], [64], [64]] = 24 := by decide

/-- A unique-owner birth into a populated non-full page (`populated(33)`):
only `physical_by_logical` needs a `scoped` node (`1`), plus the two `shared`
runs (`1 + 2 = 3`), matching `UNIQUE_POPULATED_BIRTH_CHECKPOINTS`. -/
def uniquePopulatedBirth : List Group :=
  birth [] [48] [[], [], [], []] [96, 40] [[], [], [], [], [], [], [], []] []

example : ctls (trace oldG uniquePopulatedBirth) = 1 := by decide
example : ctls (trace newG uniquePopulatedBirth) = 3 := by decide

/-- One byte short of the presence bits: both placements refuse them, with the same request. -/
example : run ⟨100, 1163⟩ 0 (trace oldG freshBirth) = .refused 1016 48 := by decide
example : run ⟨100, 1163⟩ 0 (trace newG freshBirth) = .refused 1016 48 := by decide
example : run ⟨100, 1164⟩ 0 (trace oldG freshBirth) = .ok 1064 := by decide
example : run ⟨100, 1164⟩ 0 (trace newG freshBirth) = .ok 1064 := by decide

/-! ## Mutants -/

/-- Mutant: nest the history column inside the run's checkpoint, as a single
`shared` scope over the whole birth would; its nodes see two controllers. -/
def nestedRun (b : Budget) (m : Nat) (es : List Ev) : Outcome :=
  run ⟨b.ctrl * 2, b.limit⟩ m es

/-- Killed: a budget the birth fits refuses the nested history column. -/
example : run ⟨100, 1300⟩ 1000 (standaloneEvs [96, 40]) = .ok 1136 := by decide
example : nestedRun ⟨100, 1300⟩ 1000 (standaloneEvs [96, 40]) = .refused 1096 40 := by decide

/-- Mutant: move the history column ahead of the first run. -/
def hoisted (slotLog : List Nat) (slotPhys : List Nat) (c1 : List (List Nat))
    (history : List Nat) (c2 : List (List Nat)) (bits : List Nat) : List Group :=
  [.own slotLog, .own slotPhys, .standalone history, .cols c1, .cols c2, .own bits]

/-- Killed: it refuses a different request than the unchanged order. -/
example : run ⟨100, 304⟩ 0 (trace oldG freshBirth) = .refused 176 64 := by decide
example : run ⟨100, 304⟩ 0 (trace newG (hoisted [64] [48] [[64], [64], [64], [64]] [96, 40]
      [[64], [64], [64], [64], [64], [64], [64], [64]] [48])) = .refused 112 96 := by decide

end RecordBirthCheckpoint
