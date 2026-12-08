/-!
Naming precedence is evaluated on origin-qualified lineage evidence. Resolution
of a record's authored fields occurs only after the lineage decision.

After derived-index loss a name's successors are rebuilt from its canonical
lineage events (`add_edge`), and resolution selects the edges of the latest
commit at or before the basis (`ordmap_prev`), provided that commit is not
before the ending (`selected_edges`, `committed_state`). `LineageReplayExact`
equates that selection with an independent fold over the events, so it
depends only on which events there are: their order and duplicates cannot
change it, while skipping a transfer or ignoring the ending can.

proof-mirror: crates/worth-merge-algebra/src/naming.rs:35-49 sha256:5d21839bcdde2aaee6396e892581b9db3d56f7f01e52021f80822016daec375a
proof-mirror: crates/worth-relational-lineage/src/lineage/index/entry.rs:22-27 sha256:6cb1fef575318ae82ebd44dd64ba876716871427ee86ba96b2702df971681a40
proof-mirror: crates/worth-relational-lineage/src/lineage/index/entry.rs:245-252 sha256:317227dcfb873034ae2baa325b104e5899fc5c1de81d77c56a71e13c4b54772e
proof-mirror: crates/worth-relational-lineage/src/lineage/index/entry.rs:315-329 sha256:f25aa45e471ac706c5a3cd4b3e55362571542ae23fd946d8b30f645b2780bdec
proof-mirror: crates/worth-relational-lineage/src/lineage/access/name_resolution.rs:92-107 sha256:75e30505cceebb56e8f27df402f566cb59d886ca7fb805d51fecfb64a073cec4
proof-mirror: crates/worth-relational-durability/src/durability/authority/runtime_rebuild/history_parity.rs:91-95 sha256:7fdffc23825a8043efca7c9191240e5740cc8f70d5fd1d36643573d78efe7106
proof-mirror: crates/worth-relational-contracts/src/lineage/data/artifacts/published_artifact.rs:118-145 sha256:65bd7b5f3f2d8b437091369b2f130e823d46666841290d84db11c13838b01124
-/

namespace SemanticGit.NamingMerge

inductive Verdict where
  | keep | carry | reconcileFields | conflict
  deriving DecidableEq

def decideNaming (targetLineage sourceLineage sameLineage targetAmend sourceAmend : Bool) :
    Verdict :=
  if sameLineage then .reconcileFields
  else if (targetLineage && (sourceLineage || sourceAmend)) || (sourceLineage && targetAmend)
    then .conflict
  else if sourceLineage then .carry
  else if targetLineage then .keep
  else .reconcileFields

theorem split_precedes_amend :
    decideNaming false true false true false = .conflict ∧
    decideNaming true false false false true = .conflict := by
  decide

theorem same_origin_has_no_duplicate_birth (target source left right : Bool) :
    decideNaming target source true left right = .reconcileFields := by
  rfl

theorem one_sided_lineage_is_carried :
    decideNaming false true false false false = .carry := by
  rfl

theorem without_lineage_reconcile_fields (same targetAmend sourceAmend : Bool) :
    decideNaming false false same targetAmend sourceAmend = .reconcileFields := by
  cases same <;> rfl

/-- `add_edge`'s sorted, duplicate-free insertion of one successor. -/
def insertSorted (successor : Nat) : List Nat → List Nat
  | [] => [successor]
  | held :: rest =>
    if successor = held then held :: rest
    else if successor < held then successor :: held :: rest
    else held :: insertSorted successor rest

/-- `NameEntry::add_edge`: `forward_edges` maps each commit to its successors. -/
def addEdge (edges : Nat → List Nat) (commit successor : Nat) : Nat → List Nat :=
  fun at_ => if at_ = commit then insertSorted successor (edges at_) else edges at_

/-- The successor index rebuilt from lineage events after the derived row is lost. -/
def rebuild (events : List (Nat × Nat)) : Nat → List Nat :=
  events.foldl (fun edges event => addEdge edges event.1 event.2) fun _ => []

/-- `ordmap_prev`: the greatest commit at or before `basis` that has edges. -/
def prevKey (edges : Nat → List Nat) : Nat → Option Nat
  | 0 => if edges 0 = [] then none else some 0
  | basis + 1 => if edges (basis + 1) = [] then prevKey edges basis else some (basis + 1)

/-- `selected_edges`: the edges selected at `basis` during the ending since `since`. -/
def selectedEdges (edges : Nat → List Nat) (since basis : Nat) : List Nat :=
  match prevKey edges basis with
  | some at_ => if since ≤ at_ then edges at_ else []
  | none => []

/-- The independent fold: the latest commit at or before `basis` with an event. -/
def latestEvent (events : List (Nat × Nat)) : Nat → Option Nat
  | 0 => if events.any (·.1 = 0) then some 0 else none
  | basis + 1 => if events.any (·.1 = basis + 1) then some (basis + 1) else latestEvent events basis

theorem mem_insertSorted (successor x : Nat) (held : List Nat) :
    x ∈ insertSorted successor held ↔ x = successor ∨ x ∈ held := by
  induction held with
  | nil => simp [insertSorted]
  | cons first rest ih =>
    unfold insertSorted
    by_cases same : successor = first
    · subst same; simp
    · by_cases lower : successor < first
      · simp [same, lower]
      · simp only [same, lower, ite_false, List.mem_cons, ih]
        constructor <;> intro h <;> rcases h with h | h | h <;> simp_all

theorem mem_rebuild_from (events : List (Nat × Nat)) (start : Nat → List Nat) (commit x : Nat) :
    x ∈ events.foldl (fun edges event => addEdge edges event.1 event.2) start commit ↔
      x ∈ start commit ∨ (commit, x) ∈ events := by
  induction events generalizing start with
  | nil => simp
  | cons event rest ih =>
    obtain ⟨c, successor⟩ := event
    rw [List.foldl_cons, ih]
    simp only [addEdge, List.mem_cons, Prod.mk.injEq]
    by_cases at_ : commit = c
    · subst at_
      simp only [ite_true, mem_insertSorted, true_and]
      simp only [or_assoc, or_left_comm]
    · simp [at_]

theorem mem_rebuild (events : List (Nat × Nat)) (commit x : Nat) :
    x ∈ rebuild events commit ↔ (commit, x) ∈ events := by
  simp [rebuild, mem_rebuild_from]

theorem rebuild_empty (events : List (Nat × Nat)) (commit : Nat) :
    rebuild events commit = [] ↔ events.any (·.1 = commit) = false := by
  constructor
  · intro empty
    simp only [List.any_eq_false, decide_eq_true_eq]
    intro event mem same
    have : event.2 ∈ rebuild events commit := (mem_rebuild _ _ _).2 (by rw [← same]; exact mem)
    rw [empty] at this
    cases this
  · intro none
    simp only [List.any_eq_false, decide_eq_true_eq] at none
    apply List.eq_nil_iff_forall_not_mem.2
    intro x mem
    exact none _ ((mem_rebuild _ _ _).1 mem) rfl

theorem prevKey_rebuild (events : List (Nat × Nat)) (basis : Nat) :
    prevKey (rebuild events) basis = latestEvent events basis := by
  induction basis with
  | zero =>
    simp only [prevKey, latestEvent]
    cases h : events.any (·.1 = 0) <;> simp [(rebuild_empty events 0).2, h] <;>
      intro empty <;> rw [(rebuild_empty events 0)] at empty <;> simp_all
  | succ basis ih =>
    simp only [prevKey, latestEvent, ih]
    cases h : events.any (·.1 = basis + 1)
    · simp [(rebuild_empty events (basis + 1)).2 h]
    · have : rebuild events (basis + 1) ≠ [] := by
        intro empty; rw [rebuild_empty] at empty; simp_all
      simp [this]

/-- Resolution after the index is lost and rebuilt from the canonical events
selects exactly the successors of the latest event at or before the basis, and
none when that event precedes the ending. -/
theorem lineage_replay_exact (events : List (Nat × Nat)) (since basis successor : Nat) :
    successor ∈ selectedEdges (rebuild events) since basis ↔
      ∃ commit, latestEvent events basis = some commit ∧ since ≤ commit ∧
        (commit, successor) ∈ events := by
  unfold selectedEdges
  rw [prevKey_rebuild]
  cases latestEvent events basis with
  | none => simp
  | some commit =>
    by_cases after : since ≤ commit <;> simp [after, mem_rebuild]

/-- Replaying the same events in another order, or with duplicates, selects the
same successors. -/
theorem replay_ignores_order_and_duplicates (events other : List (Nat × Nat))
    (same : ∀ event, event ∈ events ↔ event ∈ other) (since basis successor : Nat) :
    successor ∈ selectedEdges (rebuild events) since basis ↔
      successor ∈ selectedEdges (rebuild other) since basis := by
  have any : ∀ p : Nat × Nat → Bool, events.any p = other.any p := by
    intro p
    cases h1 : events.any p <;> cases h2 : other.any p
    · rfl
    · obtain ⟨e, m, pe⟩ := List.any_eq_true.1 h2
      have := List.any_eq_false.1 h1 e ((same e).2 m)
      simp_all
    · obtain ⟨e, m, pe⟩ := List.any_eq_true.1 h1
      have := List.any_eq_false.1 h2 e ((same e).1 m)
      simp_all
    · rfl
  have latest : ∀ basis, latestEvent events basis = latestEvent other basis := by
    intro basis
    induction basis with
    | zero => simp only [latestEvent, any]
    | succ basis ih => simp only [latestEvent, any, ih]
  rw [lineage_replay_exact, lineage_replay_exact, latest]
  simp [same]

/-- Replaying only the prefix can leave the same name ended while pointing to
the wrong successor; ignoring the ending selects a successor from an earlier
one. Checking that the name is ended detects neither. -/
theorem skipped_transfer_changes_binding :
    selectedEdges (rebuild [(2, 2)]) 2 5 = [2] ∧ selectedEdges (rebuild [(2, 2), (4, 3)]) 2 5 = [3] ∧
      selectedEdges (rebuild [(2, 2), (4, 3)]) 6 7 = [] ∧
      (prevKey (rebuild [(2, 2), (4, 3)]) 7).map (rebuild [(2, 2), (4, 3)]) = some [3] := by
  decide

end SemanticGit.NamingMerge
