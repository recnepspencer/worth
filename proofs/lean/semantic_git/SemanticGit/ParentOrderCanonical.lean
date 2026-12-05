import SemanticGit.CommitDag

/-!
# Parent order is canonical (`ParentOrderCanonical`)

proof-mirror: crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs:9-12 sha256:b0f0a97d6f3f836ab6950c1d2240888ad9b36c22c6cc8431e787df37bfe93a38
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs:16-25 sha256:c8335b23858387ede1326184bc79f9b08373026a31fb8c32d9ed6b1a998e1c67
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs:29-37 sha256:2efaa2166cbe4c634279827f56cb70947e4a0c3886baf1757d62632e73b60271
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs:56-87 sha256:aecd18149b4c829456b8402f491628384828f5fd69dbf110e3abe777636cb5f5
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs:100-127 sha256:7d66faf255fe3d3a47b2481256ab225db5a9b50224f2f6fbbaae063aabee6a29
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/first_parent.rs:12-20 sha256:e58364838540fa27c15afbeb36a855a277d558b569573bcafab606c373824a4e
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/first_parent.rs:62-145 sha256:3bb6ca93141514181fb07d9d8eebe68726b8fbf3967ca026fbd70ac357983905

Models `admit_merge` and `successor_generation`
(`crates/worth-runtime-world-history-dag/src/dag/merge_parents.rs`) and
`FirstParentFastForward::check`
(`crates/worth-runtime-world-history-dag/src/dag/first_parent.rs`).

* `admitted_iff`: a merge names exactly two distinct owned commits, the selected
  one first and a retained one second.
* `successor_above`: a commit's generation is above both of its parents'.
* `extended_topological`, `history_acyclic`: so no history that only such
  commits extend has a cycle.
* `forward_exact`: a reference moves without a commit exactly along the source's
  first parents.
* `second_parent_refused`: a merged commit is an ancestor, and still refused.
-/
namespace SemanticGit.ParentOrder

open SemanticGit.CommitDag

/-- Rust `MergeClaim`. -/
structure Claim where
  selected : Nat
  mainline : Nat
  source : Nat
  sameOwner : Bool
  sourceRetained : Bool
deriving DecidableEq, Repr

/-- Rust `MergeParentsDenial`. -/
inductive Denial where
  | foreignOwner
  | mainlineMoved
  | sourceUnavailable
  | sameCommit
deriving DecidableEq, Repr

/-- Rust `admit_merge`: the ordered parents, or why they are not. -/
def admitMerge (claim : Claim) : Except Denial (Nat × Nat) :=
  if !claim.sameOwner then .error .foreignOwner
  else if claim.mainline ≠ claim.selected then .error .mainlineMoved
  else if claim.mainline = claim.source then .error .sameCommit
  else if !claim.sourceRetained then .error .sourceUnavailable
  else .ok (claim.mainline, claim.source)

/-- The greatest Rust `u64`. -/
def limit : Nat := 2 ^ 64 - 1

/-- Rust `successor_generation`. -/
def successor (mainline : Nat) (source : Option Nat) : Option Nat :=
  let newest := match source with
    | some source => if source > mainline then source else mainline
    | none => mainline
  if newest = limit then none else some (newest + 1)

theorem admitted_iff (claim : Claim) (parents : Nat × Nat) :
    admitMerge claim = .ok parents ↔
      parents = (claim.selected, claim.source) ∧ claim.mainline = claim.selected ∧
        claim.source ≠ claim.selected ∧ claim.sameOwner = true ∧
        claim.sourceRetained = true := by
  unfold admitMerge
  constructor
  · intro ok
    split at ok
    · cases ok
    · split at ok
      · cases ok
      · split at ok
        · cases ok
        · split at ok
          · cases ok
          · rename_i owner mainline distinct retained
            cases ok
            simp only [Bool.not_eq_true', Bool.not_eq_false] at owner retained
            have selected := Classical.byContradiction mainline
            exact ⟨by rw [selected], selected,
              fun same => distinct (selected.trans same.symm), owner, retained⟩
  · rintro ⟨rfl, selected, distinct, owner, retained⟩
    have apart : claim.selected ≠ claim.source := fun same => distinct same.symm
    simp [owner, retained, selected, apart]

theorem successor_above {mainline : Nat} {source : Option Nat} {generation : Nat}
    (next : successor mainline source = some generation) :
    mainline < generation ∧ ∀ s, source = some s → s < generation := by
  unfold successor at next
  cases source with
  | none =>
    simp only [Option.ite_none_left_eq_some, Option.some.injEq] at next
    exact ⟨by omega, by simp⟩
  | some s =>
    simp only [Option.ite_none_left_eq_some, Option.some.injEq] at next
    have above : mainline < generation ∧ s < generation := by
      obtain ⟨_, next⟩ := next
      split at next <;> omega
    refine ⟨above.1, fun s' same => ?_⟩
    cases same
    exact above.2

variable {h : History}

/-- Record a new commit. -/
def extend (h : History) (c : Nat) (commit : Commit) : History :=
  fun x => if x = c then some commit else h x

/-- Every parent a recorded commit names is itself recorded. -/
def Closed (h : History) : Prop := ∀ c p, Parent h c p → (h p).isSome = true

theorem extended_topological (topo : Topological h) (closed : Closed h) {c : Nat}
    {mainline : Nat} {source : Option Nat} {generation : Nat}
    (fresh : h c = none) (at_mainline : (h mainline).isSome = true)
    (at_source : ∀ s, source = some s → (h s).isSome = true)
    (next : successor (gen h mainline) (source.map (gen h)) = some generation) :
    Topological (extend h c ⟨generation, some mainline, source⟩) ∧
      Closed (extend h c ⟨generation, some mainline, source⟩) := by
  have above := successor_above next
  have other : ∀ p, (h p).isSome = true → p ≠ c := by
    rintro p recorded rfl
    rw [fresh] at recorded
    cases recorded
  have kept : ∀ p, p ≠ c → gen (extend h c ⟨generation, some mainline, source⟩) p = gen h p := by
    intro p different
    simp [gen, extend, different]
  have mine : gen (extend h c ⟨generation, some mainline, source⟩) c = generation := by
    simp [gen, extend]
  have older : ∀ x p, Parent (extend h c ⟨generation, some mainline, source⟩) x p →
      (x = c ∧ (h p).isSome = true ∧ gen h p < generation) ∨ (x ≠ c ∧ Parent h x p) := by
    rintro x p ⟨r, at_x, either⟩
    by_cases here : x = c
    · subst here
      simp only [extend, ite_true, Option.some.injEq] at at_x
      subst at_x
      refine .inl ⟨rfl, ?_⟩
      rcases either with first | second
      · simp only [Option.some.injEq] at first
        subst first
        exact ⟨at_mainline, above.1⟩
      · simp only at second
        exact ⟨at_source p second, above.2 _ (by simp [second])⟩
    · simp only [extend, here, ite_false] at at_x
      exact .inr ⟨here, r, at_x, either⟩
  constructor
  · intro x p parent
    rcases older x p parent with ⟨rfl, recorded, less⟩ | ⟨here, parent⟩
    · rw [mine, kept p (other p recorded)]
      exact less
    · rw [kept x here, kept p (other p (closed x p parent))]
      exact topo x p parent
  · intro x p parent
    have recorded : (h p).isSome = true := by
      rcases older x p parent with ⟨_, recorded, _⟩ | ⟨_, parent⟩
      · exact recorded
      · exact closed x p parent
    simp [extend, other p recorded, recorded]

theorem history_acyclic (topo : Topological h) {a b : Nat}
    (ab : Reaches h a b) (ba : Reaches h b a) : a = b := by
  rcases ab.older topo with same | one
  · exact same
  · rcases ba.older topo with same | two
    · exact same.symm
    · omega

/-! ## Fast-forward -/

inductive Forward where
  | same
  | fastForward
  | notFirstParent
deriving DecidableEq, Repr

inductive Refusal where
  | historyUnavailable (missing : Nat)
  | walkBudgetExhausted
deriving DecidableEq, Repr

/-- `a` is `c` or lies on its first-parent chain. -/
inductive OnMainline (h : History) : Nat → Nat → Prop where
  | refl (c : Nat) : OnMainline h c c
  | step {c p a : Nat} {r : Commit} :
    h c = some r → r.mainline = some p → OnMainline h p a → OnMainline h c a

/-- The Rust loop: from `current`, whose commit is `at_current`. -/
def climb (read : Nat → Option Commit) (oldest target source : Nat) :
    Nat → Nat → Commit → Except Refusal Forward
  | budget, current, commit =>
    if commit.generation > oldest then
      match budget with
      | 0 => .error .walkBudgetExhausted
      | budget + 1 =>
        match commit.mainline with
        | none => .ok .notFirstParent
        | some parent =>
          match read parent with
          | none => .error (.historyUnavailable parent)
          | some next => climb read oldest target source budget parent next
    else
      .ok (if target = source then .same
        else if current = target then .fastForward
        else .notFirstParent)

/-- Rust `FirstParentFastForward::check`. -/
def check (read : Nat → Option Commit) (target source budget : Nat) :
    Except Refusal Forward :=
  match read target with
  | none => .error (.historyUnavailable target)
  | some oldest =>
    match read source with
    | none => .error (.historyUnavailable source)
    | some first => climb read oldest.generation target source budget source first

theorem OnMainline.reaches {c a : Nat} (on : OnMainline h c a) : Reaches h c a := by
  induction on with
  | refl => exact .refl _
  | step at_c first _ ih => exact .step ⟨_, at_c, .inl first⟩ ih

/-- What each answer means, given that the climb has reached `current`. -/
def Means (h : History) (target source : Nat) : Forward → Prop
  | .same => target = source
  | .fastForward => target ≠ source ∧ OnMainline h source target
  | .notFirstParent => ¬ OnMainline h source target

theorem climb_exact (topo : Topological h) {retained : Nat → Bool} {target source : Nat}
    (budget : Nat) {current : Nat} {commit : Commit}
    (at_current : read h retained current = some commit)
    (reached : OnMainline h current target ↔ OnMainline h source target)
    (moved : current = source ∨ target ≠ source) {answer : Forward}
    (climbed : climb (read h retained) (gen h target) target source budget current commit
      = .ok answer) : Means h target source answer := by
  induction budget generalizing current commit with
  | zero =>
    unfold climb at climbed
    split at climbed
    · cases climbed
    · rename_i settled
      exact landed topo at_current reached settled climbed
  | succ budget ih =>
    unfold climb at climbed
    split at climbed
    · rename_i above
      have different : current ≠ target := by
        rintro rfl
        rw [read_gen at_current] at above
        omega
      have real := (read_some at_current).2
      simp only at climbed
      split at climbed
      · rename_i ended
        cases climbed
        intro on
        cases reached.mpr on with
        | refl => exact different rfl
        | step at_c first _ =>
          rw [real] at at_c
          cases at_c
          rw [ended] at first
          cases first
      · rename_i parent first
        split at climbed
        · cases climbed
        · rename_i next at_parent
          refine ih at_parent ?_ ?_ climbed
          · rw [← reached]
            constructor
            · exact fun on => .step real first on
            · intro on
              cases on with
              | refl => exact (different rfl).elim
              | step at_c first' rest =>
                rw [real] at at_c
                cases at_c
                rw [first] at first'
                cases first'
                exact rest
          · refine .inr fun same => ?_
            subst same
            rcases moved with here | apart
            · exact different here
            · exact apart rfl
    · rename_i settled
      exact landed topo at_current reached settled climbed
where
  landed (topo : Topological h) {retained : Nat → Bool} {target source current : Nat}
      {commit : Commit} {answer : Forward}
      (at_current : read h retained current = some commit)
      (reached : OnMainline h current target ↔ OnMainline h source target)
      (settled : ¬ commit.generation > gen h target)
      (climbed : (Except.ok (if target = source then Forward.same
        else if current = target then .fastForward
        else .notFirstParent) : Except Refusal Forward) = .ok answer) :
      Means h target source answer := by
    cases climbed
    split
    · assumption
    · rename_i apart
      split
      · rename_i here
        subst here
        exact ⟨apart, reached.mp (.refl _)⟩
      · rename_i elsewhere
        intro on
        rw [read_gen at_current] at settled
        rcases (reached.mpr on).reaches.older topo with same | older
        · exact elsewhere same
        · omega

/-- The only rule by which a reference moves without a commit of its own. -/
theorem forward_exact (topo : Topological h) {retained : Nat → Bool}
    {target source budget : Nat} {answer : Forward}
    (checked : check (read h retained) target source budget = .ok answer) :
    Means h target source answer := by
  unfold check at checked
  split at checked
  · cases checked
  · rename_i oldest at_target
    split at checked
    · cases checked
    · rename_i first at_source
      rw [read_gen at_target] at checked
      exact climb_exact topo budget at_source Iff.rfl (.inl rfl) checked

/-- `M = merge(B, A)`: 4 merges 3 into 2, and 5 follows it. -/
def merged : History
  | 1 => some ⟨0, none, none⟩
  | 2 => some ⟨1, some 1, none⟩
  | 3 => some ⟨1, some 1, none⟩
  | 4 => some ⟨2, some 2, some 3⟩
  | 5 => some ⟨3, some 4, none⟩
  | _ => none

/-- `A` is an ancestor of `M`, yet `A` never fast-forwards to it: that would drop
`A` from the mainline. `B` does. -/
theorem second_parent_refused :
    Reaches merged 4 3 ∧
    check (read merged (fun _ => true)) 3 4 9 = .ok .notFirstParent ∧
    check (read merged (fun _ => true)) 2 4 9 = .ok .fastForward ∧
    check (read merged (fun _ => true)) 1 5 9 = .ok .fastForward ∧
    check (read merged (fun _ => true)) 4 4 0 = .ok .same ∧
    check (read merged (fun c => c != 2)) 1 4 9 = .error (.historyUnavailable 2) ∧
    check (read merged (fun _ => true)) 1 5 1 = .error .walkBudgetExhausted :=
  ⟨.step ⟨_, rfl, .inr rfl⟩ (.refl _), rfl, rfl, rfl, rfl, rfl, rfl⟩

end SemanticGit.ParentOrder
