/- Assumptions & Code-Path Map
System guarantee: hidden_edit_is_quiet, fork_reuse_is_authorized,
adopted_answer_is_fresh, carried_child_is_fresh and adoption_is_noninterfering.
Assumptions: the view supplies a deterministic disclosed projection. A raw
crossing can change work even when disclosed content is equal. A producer
reads only what it recorded (Computed), which Confined enforces, and a parent
records the answers it received in Engine::below.
Modeled Rust paths: crates/worth-query-host/src/memo/answers/dependencies.rs
compare, crates/worth-query-host/src/memo/answers/engine/recall.rs
resident and candidate, crates/worth-query-host/src/memo/answers/engine/recall/sources.rs
forked and adopted,
crates/worth-query-runtime/src/core/pinned/kept.rs release_kept, and
crates/worth-query-runtime/src/memo/store.rs MemoStats.
Unmodeled Rust paths: grant evaluation, IO failures, waiting, which preview
the budget lets go of first, and witnesses, which WitnessProjection models.

Rust witnesses:
  crates/worth-authz/tests/suite/witness_release_vectors.rs::crossing_hidden_rows_never_confers_their_read_rights
  crates/worth-authz/tests/suite/witness_release_vectors.rs::fork_equivalence_uses_each_views_own_grant
  crates/worth-query-open/tests/suite/adopted_previews/mismatches.rs::adoption_follows_the_modelled_release_reads_and_posture
  crates/worth-query-open/tests/suite/footprint_memo/frontier.rs::fork_vector_compares_each_branches_own_disclosure
  crates/worth-query-open/tests/suite/footprint_memo/predicates/hidden.rs::crossing_the_frontier_limit_changes_work_only_for_the_operator
-/
namespace ReadingDisclosure

def lookup (posture now : Nat) (variants : List Nat) (new crossed : Nat) :=
  let compared := if crossed > 64 then 66 else crossed
  let hit := posture == now && variants.any (fun old => old == new)
  ((hit, if hit then 0 else 1), compared)

theorem hidden_edit_is_quiet (p row n : Nat) (variants : List Nat)
    (known : row ∈ variants) : (lookup p p variants row n).1 = (true, 0) := by
  have hit : variants.any (fun old => old == row) = true :=
    List.any_eq_true.mpr ⟨row, known, by simp⟩
  simp [lookup, hit]

theorem moved_posture : (lookup 1 2 [7] 7 0).1.1 = false := by decide

structure View where
  raw : Nat
  disclose : Nat → Option Nat
  evidence : Nat

def fork (required opened : Nat) (parent forked : View) : Option Nat :=
  if required == opened && parent.disclose parent.raw == forked.disclose forked.raw
  then some forked.evidence else none

theorem fork_reuse_is_authorized (required opened : Nat) (parent forked : View) (release : Nat)
    (accepted : fork required opened parent forked = some release) :
    required = opened ∧ parent.disclose parent.raw = forked.disclose forked.raw ∧
    release = forked.evidence := by
  simp [fork] at accepted
  exact ⟨accepted.1.1, accepted.1.2, accepted.2.symm⟩

def disclosureVector : List Nat := [0, 1, 64, 65]
theorem disclosure_vector : disclosureVector.map (fun n => lookup 1 1 [0,7] 7 n) =
    [((true,0),0), ((true,0),1), ((true,0),64), ((true,0),66)] := by decide


-- Grants in the two views are independent. Raw equality does not imply reuse.
def forkVector : List (Nat × Nat) := [(1,1),(1,0),(0,1),(0,0)]
def replayFork (grants : Nat × Nat) : Nat :=
  let view := fun (granted evidence : Nat) =>
    View.mk 7 (fun n => if granted = 1 then some n else none) evidence
  (fork 1 1 (view grants.1 2) (view grants.2 1)).getD 0

theorem fork_vector : forkVector.map replayFork = [1,0,0,1] := by decide

/-- A head, published or not. `position` is where the log puts it: an
unpublished head claims the one the next commit takes. -/
structure Head where
  position : Nat
  rows : Nat → Nat
  grants : Nat → Bool

def Head.reads (h : Head) (row : Nat) : Option Nat :=
  if h.grants row then some (h.rows row) else none

/-- What a preview computed on `basis`. -/
structure Kept where
  posture : Nat
  released : Bool
  basis : Head
  footprint : List Nat
  value : Nat

def adopt (asked : Nat) (kept : Kept) (now : Head) : Option Nat :=
  if kept.released && kept.posture == asked &&
    kept.footprint.all (fun row => kept.basis.reads row == now.reads row)
  then some kept.value else none

/-- `kept` holds the answer of `run`, which reads its footprint alone. -/
def Computed (run : (Nat → Option Nat) → Nat) (kept : Kept) : Prop :=
  kept.value = run kept.basis.reads ∧
  ∀ a b : Nat → Option Nat, (∀ row ∈ kept.footprint, a row = b row) → run a = run b

theorem adopted_reads_stand (asked : Nat) (kept : Kept) (now : Head) (value : Nat)
    (accepted : adopt asked kept now = some value) :
    kept.released = true ∧ kept.posture = asked ∧ value = kept.value ∧
    ∀ row ∈ kept.footprint, kept.basis.reads row = now.reads row := by
  simp [adopt] at accepted
  exact ⟨accepted.1.1.1, accepted.1.1.2, accepted.2.symm, accepted.1.2⟩

theorem adopted_answer_is_fresh (run : (Nat → Option Nat) → Nat) (asked : Nat) (kept : Kept)
    (now : Head) (value : Nat) (computed : Computed run kept)
    (accepted : adopt asked kept now = some value) :
    kept.released = true ∧ kept.posture = asked ∧ value = run now.reads := by
  obtain ⟨released, posture, same, stand⟩ := adopted_reads_stand asked kept now value accepted
  exact ⟨released, posture, same.trans (computed.1.trans (computed.2 _ _ stand))⟩

/-- Adopting a parent carries its children without comparing them again. -/
theorem carried_child_is_fresh (run : (Nat → Option Nat) → Nat) (asked : Nat)
    (parent child : Kept) (now : Head) (value : Nat) (computed : Computed run child)
    (basis : child.basis = parent.basis)
    (merged : ∀ row ∈ child.footprint, row ∈ parent.footprint)
    (accepted : adopt asked parent now = some value) : child.value = run now.reads := by
  obtain ⟨_, _, _, stand⟩ := adopted_reads_stand asked parent now value accepted
  exact computed.1.trans (computed.2 _ _ (fun row read => basis ▸ stand row (merged row read)))

/-- S8: heads that show a reader the same adopt the same. -/
theorem adoption_is_noninterfering (asked : Nat) (kept : Kept) (a b : Head)
    (twin : ∀ row, a.reads row = b.reads row) : adopt asked kept a = adopt asked kept b := by
  simp [adopt, twin]

def previewedHead : Head := ⟨5, fun _ => 10, fun _ => true⟩
/-- Row 1 is withheld and differs; row 0 is all the producer read. -/
def withheldHead (hidden : Nat) : Head := ⟨6, fun row => if row = 1 then hidden else 10, (· != 1)⟩

/-- Another commit can take the position the preview claimed, so an equal
position says nothing; a change to a withheld row reaches no answer. -/
theorem position_is_no_evidence :
    adopt 1 ⟨1, true, previewedHead, [0], 100⟩ ⟨5, fun _ => 11, fun _ => true⟩ = none := by decide
theorem withheld_rows_are_quiet :
    adopt 1 ⟨1, true, withheldHead 7, [1, 0], 100⟩ (withheldHead 8) = some 100 := by decide

-- Released, the read row left as previewed, the posture left as previewed.
def adoptVector : List (Nat × Nat × Nat) := [(1,1,1),(0,1,1),(1,0,1),(1,1,0)]
def replayAdopt : Nat × Nat × Nat → Nat
  | (released, kept, posture) =>
    let now : Head := ⟨5, fun _ => if kept = 1 then 10 else 11, fun _ => true⟩
    (adopt posture ⟨1, released == 1, previewedHead, [0], 1⟩ now).getD 0

theorem adopt_vector : adoptVector.map replayAdopt = [1,0,0,0] := by decide

end ReadingDisclosure
