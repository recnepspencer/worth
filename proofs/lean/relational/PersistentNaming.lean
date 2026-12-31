/-
Why a naming batch's persistent names never depend on the order its
operations run in.

A `worth_relational::NamingBatch` holds operations whose inputs may be names
other operations of the same batch mint (`NameInput::Minted`). The batch runs
in an order the verified kernel accepts (`kahn`, then `check_order`): each
operation exactly once, every minted input's source before its consumer.
Many orders qualify. `order_independent` proves they all mint the same names:
a name is a function of the operation and the names it consumes, and those
are fixed before the operation runs and never rewritten after.

The model keeps names symbolic — the free term of their derivation, which
the production 256-bit digest of `Grammar::mint` stands for — so the theorem holds
for the derivation structure, not for a hash.

Conformance: `lineageVector` is, for the batch `sample` in its written
order, every minted name as `[first output equal to it, parent count,
parents as output indices]` (outputs numbered op by op; merge parents in
ascending order). The worth-relational suite
(`crates/worth-home/tests/suite/formal_vectors.rs`) runs the same batch through
`Tx::name`, written forwards and permuted, reads each name's `Lineage`, and
requires the same numbers.
-/

/- Assumptions & Code-Path Map
System guarantee: every order the kernel accepts for a naming batch mints the
same persistent names (`order_independent`).

Assumptions:
  A1 The batch runs each operation once, every minted input's source before
     its consumer: the verified kernel `kahn` and `check_order`
     (crates/worth-relational/src/kernel/mint_order.rs).
  A2 A name is a function of its operation and the names it consumes, never
     rewritten later: `NamingBatch`
     (crates/worth-relational/src/naming/batch.rs) and name derivation
     (crates/worth-relational/src/naming/name.rs,
     crates/worth-relational/src/naming/lineage.rs).
  A3 Environment: the production 256-bit digest is collision-free for
     distinct derivations; the model keeps names symbolic.
  Reachability: `lineageVector` is a concrete batch run forwards and
  permuted by crates/worth-home/tests/suite/formal_vectors.rs.

Modeled Rust paths:
  crates/worth-relational/src/naming/batch.rs,
  crates/worth-relational/src/naming/name.rs,
  crates/worth-relational/src/naming/lineage.rs,
  crates/worth-relational/src/naming/ops.rs,
  crates/worth-relational/src/kernel/mint_order.rs, `Tx::name`.

Standing guarantees: standing_matches_resolution, standing_after_merge_equals_cold,
  hidden_piece_standing_is_uniform and whole_table. The candidate fold
  models exact resolution after the walk deduplicates successor names in
  crates/worth-relational/src/naming/resolve.rs (`descendants`).
  A4 The tracked gate and lineage reads in
  crates/worth-relational/src/derived/naming.rs (`Complete`, `DerivedReads::resolve_complete`)
  determine the frontier. A missing root gate or scheme mismatch gives
  none. Missing successor gates cut off private subtrees, even retired ones.
  A5 Each accepted overlay reports all changed authored picks and affected
  frontiers through the dependencies recorded by
  crates/worth-query-settle/src/schema/naming.rs (`lower_standings`).
  The proof quantifies over arbitrary resulting target sets and orders,
  not conflict resolution itself. Stops and faults precede publication.
  A6 The release gate selects every use, in id order, as in the release
  witness below. The standing mutants drop target wakes, ignore unchanged
  rows, erase a withheld piece, or publish retirement on failure.
  Reachability: standing_reachable and standingVector exercise a split,
  unrelated commit, reunion, retirement and old gate failure. The
  standingHistoryVector replays both merge directions. Undo and redo
  select a previously settled head. Revert applies the inverse change.
  Recovery reads the selected head's stored output. These selection and
  persistence properties are assumptions exercised by the history witness.

Unmodeled Rust paths: graph traversal order, gate placement, scheduling,
  storage and the source of failures, non-exact selection and precedence
  (crates/worth-relational/src/naming/resolve.rs,
  crates/worth-relational/src/naming/precedence.rs), naming groups and posture
  (crates/worth-relational/src/naming/groups.rs,
  crates/worth-relational/src/naming/posture.rs), persistence of naming records
  (crates/worth-relational/src/naming/record.rs), the digest function itself.

Rust witnesses:
  crates/worth-query-open/tests/suite/graph_and_names.rs::target_changes_refresh_an_unchanged_datum
  crates/worth-query-open/tests/suite/graph_and_names/resolution_failures.rs
    (`cancellation_and_exhaustion_inside_resolution_abort_the_preview`,
     `a_cold_gate_read_fault_aborts_the_commit_without_a_standing`)
  crates/worth-query-open/tests/suite/keyed_outputs/cross_subject_names/stored.rs::graph_and_names_follow_a_stored_birth_through_split_reunion_and_retirement
  crates/worth-query-open/tests/suite/typed_splits/parent_identity.rs::stored_standing_matches_cold_resolution_across_history_and_both_merge_directions
  crates/worth-query-open/tests/suite/disclosure_twins.rs::a_withheld_piece_has_uniform_standing_and_gate_answer
  crates/worth-query-open/tests/suite/publication_gates.rs::release_checks_every_datum_even_after_an_unrelated_commit
  crates/worth-home/tests/suite/formal_vectors.rs::naming_lineage_matches_the_lean_persistent_naming_vector
-/

namespace PersistentNaming

inductive Name where
  | create (holder discriminator : Nat)
  | split (parent : Name) (part : Nat)
  | merge (parents : List Name) (holder : Nat)
  deriving Repr

mutual
/-- Structural equality of derivations (the model of digest equality). -/
def Name.beq : Name → Name → Bool
  | .create h d, .create h' d' => h == h' && d == d'
  | .split p k, .split p' k' => Name.beq p p' && k == k'
  | .merge ps h, .merge ps' h' => Name.beqList ps ps' && h == h'
  | _, _ => false

def Name.beqList : List Name → List Name → Bool
  | [], [] => true
  | a :: as, b :: bs => Name.beq a b && Name.beqList as bs
  | _, _ => false
end

instance : BEq Name := ⟨Name.beq⟩

inductive Input where
  | existing (name : Name)
  | minted (op part : Nat)

inductive Step where
  | create (holder discriminator : Nat)
  | preserve (input : Input) (holder : Nat)
  | split (input : Input) (parts : Nat)
  | merge (inputs : List Input) (holder : Nat)

/-- What each operation has minted so far. -/
abbrev Outputs := Nat → Option (List Name)

def resolve (out : Outputs) : Input → Option Name
  | .existing name => some name
  | .minted op part => (out op).bind fun names => names[part]?

def Input.source : Input → Option Nat
  | .existing _ => none
  | .minted op _ => some op

/-- The operations whose outputs a step consumes. -/
def Step.sources : Step → List Nat
  | .create .. => []
  | .preserve input _ => input.source.toList
  | .split input _ => input.source.toList
  | .merge inputs _ => inputs.filterMap Input.source

def mint (out : Outputs) : Step → Option (List Name)
  | .create holder discriminator => some [.create holder discriminator]
  | .preserve input _ => (resolve out input).map fun name => [name]
  | .split input parts => (resolve out input).map fun parent => (List.range parts).map (.split parent)
  | .merge inputs holder => (inputs.mapM (resolve out)).map fun parents => [.merge parents holder]

/-- Runs operation `op`; an operation outside the batch mints nothing. -/
def runOp (batch : List Step) (out : Outputs) (op : Nat) : Outputs :=
  fun j => if j = op then batch[op]?.bind (mint out) else out j

def eval (batch : List Step) : List Nat → Outputs → Outputs
  | [], out => out
  | op :: rest, out => eval batch rest (runOp batch out op)

def none' : Outputs := fun _ => none

/-- An order the kernel accepts: each operation once, sources first. -/
structure Valid (batch : List Step) (order : List Nat) : Prop where
  once : order.Nodup
  sourced : ∀ pre op post, order = pre ++ op :: post → ∀ step ∈ batch[op]?, ∀ j ∈ step.sources, j ∈ pre

theorem resolve_congr {out out' : Outputs} (input : Input)
    (agree : ∀ j ∈ input.source.toList, out j = out' j) : resolve out input = resolve out' input := by
  cases input with
  | existing _ => rfl
  | minted op part => simp [resolve, agree op (by simp [Input.source])]

theorem mapM_congr {out out' : Outputs} : ∀ (inputs : List Input),
    (∀ i ∈ inputs, resolve out i = resolve out' i) → inputs.mapM (resolve out) = inputs.mapM (resolve out')
  | [], _ => rfl
  | i :: is, agree => by
    simp only [List.mapM_cons, agree i (by simp), mapM_congr is (fun x hx => agree x (by simp [hx]))]

/-- A step's output depends only on what its sources minted. -/
theorem mint_congr {out out' : Outputs} (step : Step) (agree : ∀ j ∈ step.sources, out j = out' j) :
    mint out step = mint out' step := by
  cases step with
  | create => rfl
  | preserve input _ => simp [mint, resolve_congr input agree]
  | split input _ => simp [mint, resolve_congr input agree]
  | merge inputs _ =>
    simp only [mint]
    rw [mapM_congr inputs fun i hi => resolve_congr i fun j hj => agree j
      (List.mem_filterMap.mpr ⟨i, hi, by simpa using hj⟩)]

/-- What an order's outputs satisfy: every operation it ran holds what its
step mints from the final outputs; nothing else holds anything. -/
def Solves (batch : List Step) (ops : List Nat) (out : Outputs) : Prop :=
  (∀ op ∈ ops, out op = batch[op]?.bind (mint out)) ∧ ∀ op, op ∉ ops → out op = none

theorem sourced_pre {batch : List Step} {order pre : List Nat} {q : Nat}
    (valid : Valid batch order) (prefix_ : ∃ rest, order = pre ++ rest) (mem : q ∈ pre) :
    ∀ step ∈ batch[q]?, ∀ j ∈ step.sources, j ∈ pre := by
  obtain ⟨rest, eq⟩ := prefix_
  obtain ⟨a, b, rfl⟩ := List.append_of_mem mem
  intro step hs j hj
  have := valid.sourced a q (b ++ rest) (by simp [eq]) step hs j hj
  simp [this]

theorem eval_solves {batch : List Step} {order : List Nat} (valid : Valid batch order) :
    ∀ rest pre (out : Outputs), order = pre ++ rest → Solves batch pre out →
      Solves batch order (eval batch rest out)
  | [], pre, out, eq, solved => by simpa [eval, eq] using solved
  | op :: rest, pre, out, eq, ⟨done, untouched⟩ => by
    have fresh : op ∉ pre := by
      have := valid.once
      rw [eq, List.nodup_append] at this
      exact fun mem => this.2.2 op mem op (by simp) rfl
    have sources_done : ∀ step ∈ batch[op]?, ∀ j ∈ step.sources, j ∈ pre :=
      valid.sourced pre op rest eq
    refine eval_solves valid rest (pre ++ [op]) _ (by simp [eq]) ⟨?_, ?_⟩
    · intro q mem
      have agree : ∀ step ∈ batch[q]?, ∀ j ∈ step.sources, out j = runOp batch out op j := by
        intro step hs j hj
        have inpre : j ∈ pre := by
          rcases List.mem_append.mp mem with qpre | qop
          · exact sourced_pre valid ⟨op :: rest, eq⟩ qpre step hs j hj
          · simp at qop; subst qop; exact sources_done step hs j hj
        have : j ≠ op := fun same => fresh (same ▸ inpre)
        simp [runOp, this]
      have bind_eq : batch[q]?.bind (mint out) = batch[q]?.bind (mint (runOp batch out op)) := by
        cases hq : batch[q]? with
        | none => rfl
        | some step => simpa using mint_congr step (agree step (by simp [hq]))
      rcases List.mem_append.mp mem with qpre | qop
      · have : q ≠ op := fun same => fresh (same ▸ qpre)
        simp only [runOp, this, ite_false]
        rw [done q qpre, bind_eq]
      · simp at qop; subst qop
        simp only [runOp, ite_true]
        exact bind_eq
    · intro q notin
      have : q ≠ op := fun same => notin (by simp [same])
      simp only [runOp, this, ite_false]
      exact untouched q (fun mem => notin (by simp [mem]))

theorem solves_unique {batch : List Step} {order order' : List Nat} {out out' : Outputs}
    (valid : Valid batch order) (same : ∀ x, x ∈ order ↔ x ∈ order')
    (solved : Solves batch order out) (solved' : Solves batch order' out') :
    ∀ rest pre, order = pre ++ rest → (∀ q ∈ pre, out q = out' q) → ∀ q ∈ order, out q = out' q
  | [], pre, eq, agree => by simpa [eq] using agree
  | op :: rest, pre, eq, agree => by
    refine solves_unique valid same solved solved' rest (pre ++ [op]) (by simp [eq]) ?_
    intro q mem
    rcases List.mem_append.mp mem with qpre | qop
    · exact agree q qpre
    · simp at qop; subst qop
      have inorder : q ∈ order := by simp [eq]
      rw [solved.1 q inorder, solved'.1 q ((same q).mp inorder)]
      cases hq : batch[q]? with
      | none => rfl
      | some step =>
        simpa using mint_congr step fun j hj =>
          agree j (valid.sourced pre q rest eq step (by simp [hq]) j hj)

/-- **Order independence.** Any two orders the kernel accepts mint exactly
the same names for every operation. -/
theorem order_independent {batch : List Step} {order order' : List Nat}
    (valid : Valid batch order) (valid' : Valid batch order') (perm : order.Perm order') :
    eval batch order none' = eval batch order' none' := by
  have same : ∀ x, x ∈ order ↔ x ∈ order' := fun _ => perm.mem_iff
  have empty : Solves batch [] none' := ⟨by simp, fun _ _ => rfl⟩
  have solved := eval_solves valid order [] none' rfl empty
  have solved' := eval_solves valid' order' [] none' rfl empty
  funext q
  by_cases mem : q ∈ order
  · exact solves_unique valid same solved solved' order [] rfl (by simp) q mem
  · rw [solved.2 q mem, solved'.2 q (fun m => mem ((same q).mpr m))]

/-! The conformance vector. -/

/-- Holders are entity slots; a create's discriminator separates siblings. -/
def sample : List Step :=
  [ .create 1 1,
    .split (.minted 0 0) 3,
    .merge [.minted 1 2, .minted 1 0] 2,
    .preserve (.minted 1 1) 3,
    .create 1 2,
    .merge [.minted 4 0, .minted 2 0] 4 ]

def written : List Nat := [0, 1, 2, 3, 4, 5]

/-- Another accepted order: the second create first, the preserve last. -/
def shuffled : List Nat := [4, 0, 1, 2, 5, 3]

def parentsOf : Name → List Name
  | .create .. => []
  | .split parent _ => [parent]
  | .merge parents _ => parents

def flat (out : Outputs) (ops : Nat) : List Name :=
  (List.range ops).flatMap fun op => (out op).getD []

def insertSorted (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if x ≤ y then x :: y :: ys else y :: insertSorted x ys

def sorted : List Nat → List Nat
  | [] => []
  | x :: xs => insertSorted x (sorted xs)

/-- Per minted name: the first output equal to it, then its parents as
output indices (999 for a name from outside the batch), ascending. -/
def describe (names : List Name) (name : Name) : List Nat :=
  let index := fun n => if names.contains n then names.idxOf n else 999
  let parents := sorted ((parentsOf name).map index)
  [index name, parents.length] ++ parents

def lineage (order : List Nat) : List Nat :=
  let names := flat (eval sample order none') sample.length
  names.flatMap (describe names)

def lineageVector : Array Nat :=
  #[0, 0,
    1, 1, 0,
    2, 1, 0,
    3, 1, 0,
    4, 2, 1, 3,
    2, 1, 0,
    6, 0,
    7, 2, 4, 6]

theorem lineage_vector_conforms : lineage written = lineageVector.toList := by decide

/-- The kernel's acceptance check, as an executable test of `Valid`. -/
def sourcedFrom (batch : List Step) : List Nat → List Nat → Bool
  | _, [] => true
  | pre, op :: rest =>
    (batch[op]?.all fun step => step.sources.all (pre.contains ·)) && sourcedFrom batch (pre ++ [op]) rest

theorem sourcedFrom_sound {batch : List Step} : ∀ (order pre : List Nat), sourcedFrom batch pre order = true →
    ∀ a op post, order = a ++ op :: post → ∀ step ∈ batch[op]?, ∀ j ∈ step.sources, j ∈ pre ++ a
  | [], _, _, a, _, _, eq => by simp at eq
  | x :: rest, pre, ok, a, op, post, eq => by
    simp only [sourcedFrom, Bool.and_eq_true] at ok
    cases a with
    | nil =>
      simp only [List.nil_append, List.cons.injEq] at eq
      obtain ⟨rfl, rfl⟩ := eq
      intro step hs j hj
      have := ok.1
      rw [hs] at this
      simp only [Option.all_some, List.all_eq_true, List.contains_iff_mem] at this
      simpa using this j hj
    | cons y a =>
      simp only [List.cons_append, List.cons.injEq] at eq
      obtain ⟨rfl, eq⟩ := eq
      intro step hs j hj
      simpa using sourcedFrom_sound rest (pre ++ [x]) ok.2 a op post eq step hs j hj

theorem valid_of_check {batch : List Step} {order : List Nat} (once : order.Nodup)
    (ok : sourcedFrom batch [] order = true) : Valid batch order :=
  ⟨once, fun a op post eq step hs j hj => by simpa using sourcedFrom_sound order [] ok a op post eq step hs j hj⟩

theorem shuffled_order_mints_the_same_names :
    eval sample shuffled none' = eval sample written none' :=
  order_independent (valid_of_check (by decide) (by decide)) (valid_of_check (by decide) (by decide))
    (List.isPerm_iff.mp (by decide))

/- The exact resolver visits each successor at most once. Its frontier
   here is the list of distinct observations after that walk. A missing
   gate cuts off a whole subtree. The hidden bit is ghost state only. -/
inductive Piece where
  | live | retired | hidden (privateLive : Bool)
  deriving DecidableEq

inductive Standing where
  | unresolved | live | choose | retired
  deriving DecidableEq

inductive Failure where
  | cancelled | budget | store
  deriving DecidableEq

abbrev Frontier := Option (List Piece)

def disclosed : Piece → Bool
  | .hidden _ => false
  | .live | .retired => true

def classify : Nat → Standing
  | 0 => .retired
  | 1 => .live
  | _ + 2 => .choose

-- Specification based on the whole candidate set, independent of the fold.
def cold : Frontier → Standing
  | none => .unresolved
  | some xs => if xs.all disclosed then classify ((xs.filter (· == .live)).length) else .unresolved

def scan : List Piece → Option Nat
  | [] => some 0
  | .live :: xs => (scan xs).map Nat.succ
  | .retired :: xs => scan xs
  | .hidden _ :: _ => none

def compute (f : Frontier) : Standing :=
  ((f.bind scan).map classify).getD .unresolved

theorem scan_counts (xs : List Piece) :
    scan xs = if xs.all disclosed then some ((xs.filter (· == .live)).length) else none := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    cases x with
    | hidden _ => rfl
    | retired => exact ih
    | live =>
      change (scan xs).map Nat.succ =
        if xs.all disclosed then some ((xs.filter (· == .live)).length + 1) else none
      rw [ih]
      cases h : xs.all disclosed <;> rfl

inductive Attempt where
  | done (frontier : Frontier)
  | failed (cause : Failure)
  deriving DecidableEq

inductive Answer where
  | stored (s : Standing)
  | stopped (cause : Failure)
  deriving DecidableEq

def settle : Attempt → Answer
  | .done f => .stored (compute f)
  | .failed e => .stopped e

theorem standing_matches_resolution (f : Frontier) (e : Failure) :
    settle (.done f) = .stored (cold f) ∧ settle (.failed e) = .stopped e := by
  constructor
  · cases f with
    | none => rfl
    | some xs =>
      change Answer.stored (((scan xs).map classify).getD .unresolved) =
        Answer.stored (if xs.all disclosed then classify (xs.filter (· == .live)).length else .unresolved)
      rw [scan_counts]
      cases h : xs.all disclosed <;> rfl
  · rfl

-- Each accepted merge supplies a partial overlay of authored choices
-- and changed target facts. Unmentioned keys retain the target head's value.
structure World where
  pick : Nat → Nat
  facts : Nat → Frontier

structure Merge where
  choices : Nat → Option Nat
  targets : Nat → Option Frontier

def overlay (w : World) (m : Merge) : World :=
  ⟨fun i => (m.choices i).getD (w.pick i), fun n => (m.targets n).getD (w.facts n)⟩

abbrev Cache := Nat → Standing

def fresh (w : World) : Cache := fun i => cold (w.facts (w.pick i))

def advance (state : World × Cache) (m : Merge) : World × Cache :=
  let w := state.1
  let next := overlay w m
  (next, fun i =>
    if (m.choices i).isSome || (m.targets (w.pick i)).isSome then
      compute (next.facts (next.pick i))
    else state.2 i)

theorem advance_correct (w : World) (cache : Cache) (m : Merge) (i : Nat)
    (prior : cache i = fresh w i) :
    (advance (w, cache) m).2 i = fresh (overlay w m) i := by
  have correct (f : Frontier) : compute f = cold f :=
    Answer.stored.inj (standing_matches_resolution f .store).1
  change (if (m.choices i).isSome ||
    (m.targets (w.pick i)).isSome then
    compute ((overlay w m).facts ((overlay w m).pick i)) else cache i) = _
  cases hc : m.choices i with
  | some n => exact correct _
  | none =>
    cases ht : m.targets (w.pick i) with
    | some f => exact correct _
    | none =>
      unfold fresh overlay
      dsimp only
      rw [hc]
      change cache i = cold ((m.targets (w.pick i)).getD (w.facts (w.pick i)))
      rw [ht]
      exact prior

theorem standing_after_merge_equals_cold (w : World) (order : List Merge) (i : Nat)
    (cache : Cache) (prior : cache i = fresh w i) :
    (order.foldl advance (w, cache)).2 i = fresh (order.foldl overlay w) i := by
  induction order generalizing w cache with
  | nil => exact prior
  | cons m rest ih => exact ih (overlay w m) (advance (w, cache) m).2 (advance_correct w cache m i prior)

-- Rows in id order, paired with whether they changed in the landing.
abbrev Use := Nat × Bool × Standing

def gate (rows : List Use) : Option (Nat × Standing) :=
  (rows.find? (fun r => r.2.2 != .live)).map fun r => (r.1, r.2.2)

theorem whole_table (rows : List Use) :
    gate rows = none ↔ ∀ r ∈ rows, r.2.2 = .live := by
  induction rows with
  | nil => exact ⟨fun _ r mem => (by cases mem), fun _ => rfl⟩
  | cons row rows ih =>
    obtain ⟨id, changed, standing⟩ := row
    constructor
    · intro ok r mem
      cases standing with
      | live =>
        cases mem with
        | head => rfl
        | tail _ rest => exact ih.mp ok r rest
      | unresolved | choose | retired => contradiction
    · intro allLive
      have live : standing = .live := allLive _ (.head _)
      subst standing
      exact ih.mpr (fun r mem => allLive r (.tail _ mem))

theorem hidden_opaque (pre rest : List Piece) (a : Bool) :
    scan (pre ++ .hidden a :: rest) = none := by
  induction pre with
  | nil => rfl
  | cons p pre ih =>
    cases p with
    | hidden _ => rfl
    | retired => exact ih
    | live => exact congrArg (Option.map Nat.succ) ih

theorem hidden_piece_standing_is_uniform (pre left right : List Piece) (a b : Bool)
    (before after : List Use) (id : Nat) (changed : Bool) :
    let x := compute (some (pre ++ .hidden a :: left))
    let y := compute (some (pre ++ .hidden b :: right))
    x = .unresolved ∧ y = .unresolved ∧
      gate (before ++ (id, changed, x) :: after) = gate (before ++ (id, changed, y) :: after) := by
  have opaqueAnswer (tail : List Piece) (bit : Bool) :
      compute (some (pre ++ .hidden bit :: tail)) = .unresolved :=
    congrArg (fun count => ((count : Option Nat).map classify).getD .unresolved)
      (hidden_opaque pre tail bit)
  dsimp only
  rw [opaqueAnswer, opaqueAnswer]
  exact ⟨rfl, rfl, rfl⟩

def code : Standing → Nat
  | .unresolved => 0
  | .live => 1
  | .choose => 2
  | .retired => 3

def initial : World := ⟨fun _ => 0, fun _ => some [.live]⟩
def changeTarget (xs : List Piece) : Merge :=
  ⟨fun _ => none, fun n => if n == 0 then some (some xs) else none⟩

def standingTrace : List Nat :=
  let start := (initial, fresh initial)
  let split := advance start (changeTarget [.live, .live])
  let untouched := advance split ⟨fun _ => none, fun _ => none⟩
  let one := advance untouched (changeTarget [.retired, .retired, .live])
  let gone := advance one (changeTarget [.retired, .retired, .retired])
  [start, split, untouched, one, gone].map fun s => code (s.2 0)

def standingVector : List Nat := [1, 2, 2, 1, 3]

theorem standing_reachable : standingTrace = standingVector ∧
    gate [(0, true, .live), (1, false, .choose)] = some (1, .choose) ∧
    gate [(1, true, .live)] = none ∧
    compute (some [.live, .hidden true]) = .unresolved ∧
    settle (.failed .budget) = .stopped .budget ∧
    settle (.failed .cancelled) = .stopped .cancelled ∧
    settle (.failed .store) = .stopped .store := by decide

-- Two divergent heads. The other changes a fact outside the use's
-- dependency set. Merge the split into it and merge it into the split.
def historyTrace (reverse : Bool) : List Nat :=
  let start := (initial, fresh initial)
  let split := changeTarget [.live, .live]
  let unrelated : Merge := ⟨fun _ => none, fun n => if n == 9 then some none else none⟩
  let fork := advance start split
  let reverted := advance fork (changeTarget [.live])
  let merged := if reverse then advance (advance reverted split) unrelated
                else advance (advance start unrelated) split
  let reopened := merged.2
  [fork.2, start.2, fork.2, reverted.2, merged.2, reopened].map fun cache => code (cache 0)

def standingHistoryVector : List Nat := [2, 1, 2, 1, 2, 2]

theorem standing_history_conforms :
    historyTrace false = standingHistoryVector ∧ historyTrace true = standingHistoryVector := by decide

end PersistentNaming
