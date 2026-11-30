import SemanticGit.MergeAlgebra.CounterLedger
import SemanticGit.MergeAlgebra.SetMember

/-!
# Policy first, then values (`OneSidedChangePreserved`, `NoSilentResolution`,
`ConditionalSymmetry`, `AllBasesAgree`)

proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:19-86 sha256:6384a4fc1bdf6c1b1e8ec91d92ca61720e50fad9366549a8be0dca1e7a7d0198
proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:172-186 sha256:5673fa432f9459c47aa9b4373ca8a689ab65ad06ec54b3e24166d94aef3922cf
proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:188-198 sha256:29a4e8df497796c0f3b05e40c9a5d453fb18f285ff848cd7d5cfd1fd459acaa4
proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:200-211 sha256:c8c28ba5b1522af1d5e5faf5cf21fa6becdb8c964822abfcb0e1223440d3e7d7
proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:213-231 sha256:f6dc459e8a609becd5461105ed9f5607acd6540df22d7f46b738e535dd23c4db
proof-mirror: crates/worth-merge-algebra/src/reconciler/field.rs:233-273 sha256:60f48f8942993c3b3eca57c02f22a8292d4382199fea6117b5473d59e55d7e29
proof-mirror: crates/worth-merge-algebra/src/reconciler/all_bases.rs:29-51 sha256:aa99f545f3f2b5bd3eb002128c72dc1319088164d762a4572ae43ede58dc3e0e
proof-mirror: crates/worth-merge-algebra/src/reconciler/all_bases.rs:59-77 sha256:c6aa91f76de504528788fcd6a090b85bbcbdfb655ccbec60187574c4c72e5f01
proof-mirror: crates/worth-merge-algebra/src/reconciler/all_bases.rs:97-130 sha256:14958a4d1602ea6d38dc885539e64aaa7dd9b7dea68a0b41bc45e3678d984df4

Models `reconcile_field` (`crates/worth-merge-algebra/src/reconciler/field.rs`)
and `check_all_bases_agree`
(`crates/worth-merge-algebra/src/reconciler/all_bases.rs`).
-/
namespace SemanticGit.MergeAlgebra

/-- Rust `CustomPolicyLaws`. -/
inductive Laws where
  | symmetric
  | targetBiased
deriving DecidableEq, Repr

/-- Rust `MergePolicy`. -/
inductive Policy where
  | failOnConflict
  | monotonicCounter
  | unionOnlySet
  | tombstonedSet (rule : Rule)
  | custom (laws : Laws)
deriving DecidableEq, Repr

/-- Rust `ComparatorVerdict`. -/
inductive Verdict where
  | target
  | source
  | conflict
deriving DecidableEq, Repr

def Verdict.mirrored : Verdict → Verdict
  | .target => .source
  | .source => .target
  | .conflict => .conflict

/-- Rust `FieldSides`. An absent value is `none`; event lists are newest first. -/
structure Sides where
  base : Option (List Nat)
  target : Option (List Nat)
  source : Option (List Nat)
  baseCount : Int
  targetEvents : List Event
  sourceEvents : List Event
  minimum : Int
  maximum : Int
  tags : List Tag
  verdict : Verdict
  exchangedVerdict : Verdict
deriving DecidableEq, Repr

def Sides.exchanged (f : Sides) : Sides :=
  { f with
    target := f.source, source := f.target
    targetEvents := f.sourceEvents, sourceEvents := f.targetEvents
    tags := f.tags.map Tag.exchanged
    verdict := f.exchangedVerdict, exchangedVerdict := f.verdict }

/-- Rust `FieldOutcome`. -/
inductive Outcome where
  | target
  | source
  | count (value : Int)
  | members (live : List Nat)
  | bothModified
  | concurrentAddRemove
  | setRemovalForbidden
  | counterOutOfRange
  | historyUnavailable
  | asymmetricComparator
deriving DecidableEq, Repr

/-- Rust `reconcile_state`. -/
def reconcileState (f : Sides) : Outcome :=
  if f.target = f.source then .target
  else if f.target = f.base then .source
  else if f.source = f.base then .target
  else .bothModified

/-- Rust `decided`. -/
def decided : Verdict → Outcome
  | .target => .target
  | .source => .source
  | .conflict => .bothModified

/-- Rust `reconcile_custom`. -/
def reconcileCustom (f : Sides) : Laws → Outcome
  | .targetBiased => decided f.verdict
  | .symmetric =>
    match reconcileState f with
    | .bothModified =>
      if f.exchangedVerdict = f.verdict.mirrored then decided f.verdict
      else .asymmetricComparator
    | oneSided => oneSided

/-- Rust `reconcile_field`. -/
def reconcileField (f : Sides) : Policy → Outcome
  | .failOnConflict => reconcileState f
  | .monotonicCounter =>
    match reconcileCounter f.baseCount f.targetEvents f.sourceEvents f.minimum f.maximum with
    | .ok value => .count value
    | .error .outOfRange => .counterOutOfRange
    | .error .foreignEvents => .historyUnavailable
  | .unionOnlySet =>
    match admitUnionOnly f.tags with
    | some live => .members live
    | none => .setRemovalForbidden
  | .tombstonedSet rule =>
    match reconcileMember f.tags rule with
    | some live => .members live
    | none => .concurrentAddRemove
  | .custom laws => reconcileCustom f laws

/-- What a reader sees after the merge: the value, the count, the members, or
why nothing was decided. -/
inductive Effective where
  | value (image : Option (List Nat))
  | other (outcome : Outcome)
deriving DecidableEq, Repr

def effective (f : Sides) : Outcome → Effective
  | .target => .value f.target
  | .source => .value f.source
  | outcome => .other outcome

/-- Whether an outcome decides a value. Every other one is reported. -/
def Outcome.Decided : Outcome → Prop
  | .target | .source | .count _ | .members _ => True
  | _ => False

theorem state_cases (f : Sides) :
    (f.target = f.source ∧ reconcileState f = .target) ∨
    (f.target ≠ f.source ∧ f.target = f.base ∧ reconcileState f = .source) ∨
    (f.target ≠ f.source ∧ f.source = f.base ∧ reconcileState f = .target) ∨
    (f.target ≠ f.source ∧ f.target ≠ f.base ∧ f.source ≠ f.base ∧
      reconcileState f = .bothModified) := by
  unfold reconcileState
  by_cases same : f.target = f.source
  · exact .inl ⟨same, ite_eq_left same⟩
  rw [ite_eq_right same]
  by_cases t : f.target = f.base
  · exact .inr (.inl ⟨same, t, ite_eq_left t⟩)
  rw [ite_eq_right t]
  by_cases s : f.source = f.base
  · exact .inr (.inr (.inl ⟨same, s, ite_eq_left s⟩))
  · exact .inr (.inr (.inr ⟨same, t, s, ite_eq_right s⟩))

/-- A symmetric comparator is asked only where the value rule decides nothing. -/
theorem custom_keeps {f : Sides} (decides : reconcileState f ≠ .bothModified) :
    reconcileField f (.custom .symmetric) = reconcileState f := by
  simp only [reconcileField, reconcileCustom]

/-- `OneSidedChangePreserved`, for a state field and a symmetric comparator:
where the target did not change, the source's value is the merge's. -/
theorem one_sided_change_preserved (f : Sides) (policy : Policy)
    (one : policy = .failOnConflict ∨ policy = .custom .symmetric) :
    (f.target = f.base → effective f (reconcileField f policy) = .value f.source) ∧
    (f.source = f.base → effective f (reconcileField f policy) = .value f.target) := by
  have state :
      (f.target = f.base → effective f (reconcileState f) = .value f.source ∧
        reconcileState f ≠ .bothModified) ∧
      (f.source = f.base → effective f (reconcileState f) = .value f.target ∧
        reconcileState f ≠ .bothModified) := by
    rcases state_cases f with ⟨same, h⟩ | ⟨apart, t, h⟩ | ⟨apart, s, h⟩ | ⟨_, t, s, h⟩ <;> rw [h]
    · exact ⟨fun _ => ⟨by rw [effective, same], nofun⟩, fun _ => ⟨rfl, nofun⟩⟩
    · exact ⟨fun _ => ⟨rfl, nofun⟩, fun s => absurd (t.trans s.symm) apart⟩
    · exact ⟨fun t => absurd (t.trans s.symm) apart, fun _ => ⟨rfl, nofun⟩⟩
    · exact ⟨fun h => absurd h t, fun h => absurd h s⟩
  rcases one with rfl | rfl
  · exact ⟨fun h => (state.1 h).1, fun h => (state.2 h).1⟩
  · exact ⟨fun h => by rw [custom_keeps (state.1 h).2]; exact (state.1 h).1,
      fun h => by rw [custom_keeps (state.2 h).2]; exact (state.2 h).1⟩

/-- `OneSidedChangePreserved`, for the policies that read events and tags. -/
theorem one_sided_delta_preserved (f : Sides) :
    (∀ value, f.targetEvents = [] → accountsFor f.baseCount f.sourceEvents value = true →
      ∀ merged, reconcileField f .monotonicCounter = .count merged → merged = value) ∧
    (TargetIdle f.tags → ∀ rule, reconcileField f (.tombstonedSet rule) =
      .members ((f.tags.filter (·.source)).map (·.tag))) ∧
    (TargetIdle f.tags → ∀ live, reconcileField f .unionOnlySet = .members live →
      live = (f.tags.filter (·.source)).map (·.tag)) := by
  refine ⟨?_, ?_, ?_⟩
  · intro value idle accounted merged h
    simp only [reconcileField] at h
    split at h
    · rename_i counted hc
      cases h
      rw [idle] at hc
      exact counter_one_sided accounted hc
    · cases h
    · cases h
  · intro idle rule
    simp [reconcileField, member_one_sided idle rule]
  · intro idle live h
    simp only [reconcileField] at h
    split at h
    · rename_i admitted ha
      cases h
      exact union_only_one_sided idle ha
    · cases h

/-- `NoSilentResolution`. Where both sides changed a value to different ones, a
state field is never decided; a member added by one side and removed by the
other is never decided by default; a removal from a set that only grows and a
count outside its range are refused, never dropped or clamped. -/
theorem no_silent_resolution (f : Sides) :
    (f.target ≠ f.base → f.source ≠ f.base → f.target ≠ f.source →
      reconcileField f .failOnConflict = .bothModified) ∧
    ((targetRaced f.tags || sourceRaced f.tags) = true →
      reconcileField f (.tombstonedSet .conflict) = .concurrentAddRemove) ∧
    ((∃ p ∈ f.tags, p.removedByTarget = true ∨ p.removedBySource = true) →
      reconcileField f .unionOnlySet = .setRemovalForbidden) ∧
    (∀ merged, reconcileField f .monotonicCounter = .count merged →
      merged + shared f.targetEvents f.sourceEvents
        = f.baseCount + total f.targetEvents + total f.sourceEvents) := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro t s apart
    simp [reconcileField, reconcileState, t, s, apart]
  · intro race
    simp [reconcileField, race_conflicts_by_default race]
  · intro removal
    simp [reconcileField, (removal_forbidden_iff f.tags).mpr removal]
  · intro merged h
    simp only [reconcileField] at h
    split at h
    · rename_i counted hc
      cases h
      exact (counter_delta_conservation hc).1
    · cases h
    · cases h

/-- A symmetric comparator's law, as its declaration promises it. -/
def ComparatorMirrors (f : Sides) : Prop := f.exchangedVerdict = f.verdict.mirrored

theorem mirrored_mirrored (v : Verdict) : v.mirrored.mirrored = v := by cases v <;> rfl

theorem state_symmetric (f : Sides) :
    effective f.exchanged (reconcileState f.exchanged) = effective f (reconcileState f) ∧
    (reconcileState f.exchanged = .bothModified ↔ reconcileState f = .bothModified) := by
  rcases state_cases f with ⟨same, h⟩ | ⟨apart, t, h⟩ | ⟨apart, s, h⟩ | ⟨apart, t, s, h⟩ <;>
    rcases state_cases f.exchanged with ⟨same', h'⟩ | ⟨apart', t', h'⟩ | ⟨apart', s', h'⟩ |
      ⟨apart', t', s', h'⟩ <;>
    simp only [Sides.exchanged] at * <;> rw [h, h'] <;>
    simp_all [effective]

/-- `ConditionalSymmetry`. Exchanging the sides changes nothing, unless the
policy declares that it may. -/
theorem conditional_symmetry (f : Sides) (policy : Policy)
    (declared : policy ≠ .custom .targetBiased) :
    effective f.exchanged (reconcileField f.exchanged policy)
      = effective f (reconcileField f policy) := by
  cases policy with
  | failOnConflict => exact (state_symmetric f).1
  | monotonicCounter =>
    simp only [reconcileField, Sides.exchanged]
    rw [counter_symmetric f.baseCount f.sourceEvents f.targetEvents]
    split <;> rfl
  | unionOnlySet =>
    simp only [reconcileField, Sides.exchanged, union_only_symmetric]
    split <;> rfl
  | tombstonedSet rule =>
    simp only [reconcileField, Sides.exchanged, member_symmetric]
    split <;> rfl
  | custom laws =>
    cases laws with
    | targetBiased => exact absurd rfl declared
    | symmetric =>
      obtain ⟨state, both⟩ := state_symmetric f
      by_cases conflicted : reconcileState f = .bothModified
      · have other := both.mpr conflicted
        simp only [reconcileField, reconcileCustom, conflicted, other]
        by_cases law : f.exchangedVerdict = f.verdict.mirrored
        · have back : f.exchanged.exchangedVerdict = f.exchanged.verdict.mirrored := by
            simp only [Sides.exchanged]; rw [law, mirrored_mirrored]
          rw [ite_eq_left law, ite_eq_left back]
          simp only [Sides.exchanged, law]
          cases f.verdict <;> rfl
        · have back : ¬ f.exchanged.exchangedVerdict = f.exchanged.verdict.mirrored := by
            simp only [Sides.exchanged]
            intro h
            exact law (by rw [h, mirrored_mirrored])
          rw [ite_eq_right law, ite_eq_right back]
          rfl
      · have other : reconcileState f.exchanged ≠ .bothModified :=
          fun h => conflicted (both.mp h)
        rw [custom_keeps conflicted, custom_keeps other]
        exact state

/-- The condition is needed: a target-biased comparator takes its own side. -/
theorem target_bias_is_not_symmetric :
    ∃ f : Sides, effective f.exchanged (reconcileField f.exchanged (.custom .targetBiased))
      ≠ effective f (reconcileField f (.custom .targetBiased)) :=
  ⟨⟨none, some [1], some [2], 0, [], [], 0, 0, [], .target, .target⟩, by decide⟩

/-- Rust `check_all_bases_agree`. -/
def checkAllBasesAgree : List Outcome → Bool
  | [] => false
  | first :: rest => rest.all (· = first)

/-- `AllBasesAgree`. A criss-cross is decided exactly where every base reaches
one result, and then by any of them. -/
theorem all_bases_agree (outcomes : List Outcome) :
    checkAllBasesAgree outcomes = true ↔
      outcomes ≠ [] ∧ ∀ a ∈ outcomes, ∀ b ∈ outcomes, a = b := by
  cases outcomes with
  | nil => simp [checkAllBasesAgree]
  | cons first rest =>
    simp only [checkAllBasesAgree, List.all_eq_true, decide_eq_true_eq, ne_eq, reduceCtorEq,
      not_false_eq_true, true_and]
    constructor
    · intro same a ha b hb
      have is : ∀ x ∈ first :: rest, x = first := by
        intro x hx
        cases hx with
        | head => rfl
        | tail _ hx => exact same x hx
      rw [is a ha, is b hb]
    · intro same x hx
      exact same x (.tail _ hx) first (.head _)

/-- The bases of a criss-cross answer in any order. -/
theorem bases_agree_in_any_order {a b : List Outcome} (perm : a.Perm b) :
    checkAllBasesAgree a = checkAllBasesAgree b := by
  rw [Bool.eq_iff_iff, all_bases_agree, all_bases_agree]
  constructor
  · rintro ⟨some, same⟩
    exact ⟨fun h => some (by subst h; exact perm.eq_nil),
      fun x hx y hy => same x (perm.mem_iff.mpr hx) y (perm.mem_iff.mpr hy)⟩
  · rintro ⟨some, same⟩
    exact ⟨fun h => some (by subst h; exact perm.symm.eq_nil),
      fun x hx y hy => same x (perm.mem_iff.mp hx) y (perm.mem_iff.mp hy)⟩

/-- Both sides of one field, against a base that holds `value`. -/
def parted (value : Nat) : Sides :=
  ⟨some [value], some [1], some [2], 0, [], [], 0, 0, [], .conflict, .conflict⟩

/-- M2. One base says the source changed it, the other that the target did. -/
theorem parted_bases_are_not_resolved :
    checkAllBasesAgree
      [reconcileField (parted 1) .failOnConflict, reconcileField (parted 2) .failOnConflict]
      = false := by decide

end SemanticGit.MergeAlgebra
