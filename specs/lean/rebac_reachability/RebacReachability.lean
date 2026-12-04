/-!
  ReBAC bounded transitive traversal, non-vacuous `throughAll`, deny
  precedence and outsider short-circuit proofs (Issue #614).

  Subject reach enumerates each path with the forward walk
  (`path_evaluation::admitted::reach`). Point checks (#777) anchor on their
  scope: they grow candidate layers from both ends and then apply the same
  single, bounded-transitive and universal steps over the edges discovery
  recorded (`admitted/anchored/recorded.rs`). Their agreement with the forward
  walk is certified by the differential courts
  `authorization_reachability_oracle.rs` and `point_check/equivalence.rs`
  (decision and least witness against an independent model). The fork
  ceiling is proved in `fork_ceiling/roster` (Verus) and `proofs/lean/semantic_git/SemanticGit/ForkGrantCeiling.lean`.

  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:40-109 sha256:9d231529763c8e66ea5042a0216cb5c77805fc897d263f17785bfe003eef0ca4
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:111-149 sha256:7f37cdefc1679cc8e79d89eea7da294eddf823f76f64d778d9a2c6c7e6119a44
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/modes.rs:17-123 sha256:23495960ce1aa95238b6f11c68737aa3fe72294e5d94951f69ec14c2192b3a62
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted.rs:23-65 sha256:75ae02724a6215f57998f33044a3ac2673ad469b119c893917cbe9a1c906302c
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/anchored/recorded.rs:1-253 sha256:b0c7fe19c5ff1e405021ca3910894f123560b80e74ddfe1d229a034d93658eb9
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/modes.rs:131-227 sha256:9ec73adcb7d4b6a31cc553ce9ee1a7ad1cba77595292e6754c9097d97f6ac578
  proof-mirror: crates/worth-relational-mutation/src/authorization/reachability.rs:161-245 sha256:87d1607bf761c9ace68808a4eb413f0ff00ba88a4e0c441ce43398a306598fe2
-/

namespace Worth.RebacReachability

universe u

/-- One single-hop relational step from a frontier `S` along relation `R`. -/
def step {α : Type u} (R : α → α → Prop) (S : α → Prop) (y : α) : Prop :=
  ∃ x, S x ∧ R x y

/-- Monotonicity of a single step in the frontier set. -/
theorem step_monotone {α : Type u} {R : α → α → Prop} {S₁ S₂ : α → Prop}
    (hSub : ∀ x, S₁ x → S₂ x) :
    ∀ y, step R S₁ y → step R S₂ y := by
  intro y ⟨x, hx, hR⟩
  exact ⟨x, hSub x hx, hR⟩

/-- Bounded cumulative reachability: `iterReach R base k` is the set reached
    from `base` in `0..=k` hops along `R`. Mirrors `tabulate_fixed_point` and
    `compute_transitive_closure` up to `max_depth`. -/
def iterReach {α : Type u} (R : α → α → Prop) (base : α → Prop) : Nat → α → Prop
  | 0 => base
  | k + 1 => fun y => iterReach R base k y ∨ step R (iterReach R base k) y

/-- Reflexive-transitive reachability (`0..=max_depth`, `include_self = true`). -/
def transRefl {α : Type u} (R : α → α → Prop) (maxDepth : Nat) (x y : α) : Prop :=
  iterReach R (fun z => z = x) maxDepth y

/-- Strict transitive reachability (`1..=max_depth`, `include_self = false`). -/
def transStrict {α : Type u} (R : α → α → Prop) (maxDepth : Nat) (x y : α) : Prop :=
  match maxDepth with
  | 0 => False
  | k + 1 => iterReach R (fun z => R x z) k y

/-- `iterReach` is monotone in its base frontier. -/
theorem iterReach_monotone {α : Type u} {R : α → α → Prop} {S₁ S₂ : α → Prop}
    (hSub : ∀ x, S₁ x → S₂ x) :
    ∀ k y, iterReach R S₁ k y → iterReach R S₂ k y
  | 0, _, hy => hSub _ hy
  | k + 1, y, Or.inl hy => Or.inl (iterReach_monotone hSub k y hy)
  | k + 1, _, Or.inr ⟨x, hx, hR⟩ =>
      Or.inr ⟨x, iterReach_monotone hSub k x hx, hR⟩

/-- `iterReach` is monotone in the relation `R` (adding edges only widens reach). -/
theorem iterReach_monotone_rel {α : Type u} {R₁ R₂ : α → α → Prop} {base : α → Prop}
    (hRel : ∀ x y, R₁ x y → R₂ x y) :
    ∀ k y, iterReach R₁ base k y → iterReach R₂ base k y
  | 0, _, hy => hy
  | k + 1, y, Or.inl hy => Or.inl (iterReach_monotone_rel hRel k y hy)
  | k + 1, y, Or.inr ⟨x, hx, hR⟩ =>
      Or.inr ⟨x, iterReach_monotone_rel hRel k x hx, hRel x y hR⟩

/-- Increasing the depth bound never shrinks `iterReach`. -/
theorem iterReach_increasing {α : Type u} {R : α → α → Prop} {base : α → Prop}
    {k₁ k₂ : Nat} (hle : k₁ ≤ k₂) :
    ∀ y, iterReach R base k₁ y → iterReach R base k₂ y := by
  induction hle with
  | refl => intro _ hy; exact hy
  | step _ ih => intro y hy; exact Or.inl (ih y hy)

/-- Fixed-point stabilization: once one round discovers no new entity (matching
    `current_layer.is_empty()` in `tabulate_fixed_point`), every deeper bound
    `m ≥ k` yields the exact same reachable set. -/
theorem lfp_stabilizes {α : Type u} {R : α → α → Prop} {base : α → Prop} {k : Nat}
    (hFix : ∀ y, step R (iterReach R base k) y → iterReach R base k y) :
    ∀ m, k ≤ m → ∀ y, iterReach R base m y ↔ iterReach R base k y := by
  intro m hle
  induction hle with
  | refl => intro y; exact Iff.rfl
  | step hkm ih =>
      intro y
      constructor
      · intro hy
        cases hy with
        | inl hprev => exact (ih y).mp hprev
        | inr hstep =>
            rcases hstep with ⟨x, hx, hR⟩
            exact hFix y ⟨x, (ih x).mp hx, hR⟩
      · intro hk
        exact Or.inl ((ih y).mpr hk)

/-- Strict transitive reachability emits `start` on a 1-hop self-loop, while an
    isolated entity with no outgoing edges is never emitted. -/
theorem strict_emits_on_self_loop {α : Type u} {R : α → α → Prop} {x : α} {k : Nat}
    (hLoop : R x x) :
    transStrict R (k + 1) x x := by
  exact iterReach_increasing (Nat.zero_le k) x hLoop

theorem strict_isolated_not_emitted {α : Type u} {R : α → α → Prop} {x : α}
    (hNoOut : ∀ z, ¬ R x z) :
    ∀ k y, ¬ transStrict R k x y := by
  intro k y
  cases k with
  | zero => exact False.elim
  | succ k' =>
      suffices h : ∀ n z, ¬ iterReach R (fun w => R x w) n z from h k' y
      intro n
      induction n with
      | zero => exact hNoOut
      | succ n' ih =>
          intro z hz
          cases hz with
          | inl hprev => exact ih z hprev
          | inr hstep =>
              rcases hstep with ⟨w, hw, _⟩
              exact ih w hw

/-- Non-vacuous fail-closed universal traversal step (`throughAll`):
    `y` is admitted iff it has at least one live predecessor and every live
    predecessor is in the prior frontier `S`. Mirrors `modes::traverse_all` and
    `ReachabilityMemo::step_all`. -/
def throughAll {α : Type u} (R : α → α → Prop) (S : α → Prop) (y : α) : Prop :=
  (∃ x, R x y) ∧ (∀ x, R x y → S x)

/-- Vacuous universal check fails closed: an entity with zero predecessors
    never passes `throughAll`. -/
theorem throughAll_vacuous_fails_closed {α : Type u} {R : α → α → Prop} {S : α → Prop} {y : α}
    (hEmpty : ∀ x, ¬ R x y) :
    ¬ throughAll R S y := by
  intro ⟨⟨x, hR⟩, _⟩
  exact hEmpty x hR

/-- `throughAll` is monotone in the prior frontier `S`. -/
theorem throughAll_monotone {α : Type u} {R : α → α → Prop} {S₁ S₂ : α → Prop}
    (hSub : ∀ x, S₁ x → S₂ x) :
    ∀ y, throughAll R S₁ y → throughAll R S₂ y := by
  intro y ⟨hNonEmpty, hAll⟩
  exact ⟨hNonEmpty, fun x hR => hSub x (hAll x hR)⟩

/-- Adding a new unsatisfied predecessor edge revokes `throughAll` (justifying
    capturing the full inverse adjacency dependency on every candidate). -/
theorem throughAll_revoked_by_new_unsatisfied_predecessor {α : Type u}
    {R : α → α → Prop} {S : α → Prop} {x₀ y : α}
    (hMissing : ¬ S x₀) :
    ¬ throughAll (fun a b => R a b ∨ (a = x₀ ∧ b = y)) S y := by
  intro ⟨_, hAll⟩
  exact hMissing (hAll x₀ (Or.inr ⟨rfl, rfl⟩))

/-- One lowered traversal step in the authorization IR. -/
inductive TraversalStep (α : Type u) where
  | single (R : α → α → Prop)
  | transitive (includeSelf : Bool) (maxDepth : Nat) (R : α → α → Prop)
  | all (R : α → α → Prop)

/-- One step evaluated on a frontier set `S`. -/
def evalStep {α : Type u} : TraversalStep α → (α → Prop) → (α → Prop)
  | .single R, S => step R S
  | .transitive true d R, S => fun y => ∃ x, S x ∧ transRefl R d x y
  | .transitive false d R, S => fun y => ∃ x, S x ∧ transStrict R d x y
  | .all R, S => throughAll R S

/-- Every traversal step is monotone in its input frontier `S`. -/
theorem evalStep_monotone {α : Type u} (s : TraversalStep α) {S₁ S₂ : α → Prop}
    (hSub : ∀ x, S₁ x → S₂ x) :
    ∀ y, evalStep s S₁ y → evalStep s S₂ y := by
  cases s with
  | single R => exact step_monotone hSub
  | transitive inc d R =>
      cases inc with
      | true =>
          intro y ⟨x, hx, hT⟩
          exact ⟨x, hSub x hx, hT⟩
      | false =>
          intro y ⟨x, hx, hT⟩
          exact ⟨x, hSub x hx, hT⟩
  | all R => exact throughAll_monotone hSub

/-- A lowered authorization path is a sequence of traversal steps paired with
    optional per-ordinal predicates (`pred i : α → Prop`). -/
structure AuthPath (α : Type u) where
  steps : List (TraversalStep α)
  pred : Nat → α → Prop

/-- Single-pass frontier evaluation starting from principal `u` at ordinal `idx`,
    mirroring `eval_path_scopes` in `reachability.rs`. -/
def evalStepsFrom {α : Type u} (pred : Nat → α → Prop) :
    Nat → List (TraversalStep α) → (α → Prop) → (α → Prop)
  | _, [], S => S
  | idx, s :: rest, S =>
      let next : α → Prop := fun y => evalStep s S y ∧ pred (idx + 1) y
      evalStepsFrom pred (idx + 1) rest next

def evalPathReach {α : Type u} (p : AuthPath α) (u : α) : α → Prop :=
  evalStepsFrom p.pred 0 p.steps (fun x => x = u ∧ p.pred 0 x)

/-- Point-by-point forward evaluation for `(u, r)` mirroring `observe_authorization`. -/
def evalPathForward {α : Type u} (p : AuthPath α) (u r : α) : Prop :=
  evalPathReach p u r

/-- Helper: an empty frontier propagates to an empty frontier under every step. -/
theorem evalStep_empty {α : Type u} (s : TraversalStep α) :
    ∀ y, ¬ evalStep s (fun _ => False) y := by
  cases s with
  | single R =>
      intro y ⟨_, hF, _⟩
      exact hF
  | transitive inc d R =>
      cases inc with
      | true => intro y ⟨_, hF, _⟩; exact hF
      | false => intro y ⟨_, hF, _⟩; exact hF
  | all R =>
      intro y ⟨⟨x, hR⟩, hAll⟩
      exact hAll x hR

theorem evalStepsFrom_empty {α : Type u} (pred : Nat → α → Prop) :
    ∀ idx steps y, ¬ evalStepsFrom pred idx steps (fun _ => False) y
  | _, [], _, hF => hF
  | idx, s :: rest, y, hy => by
      have hSub : ∀ z, (evalStep s (fun _ => False) z ∧ pred (idx + 1) z) → False := by
        intro z ⟨hs, _⟩
        exact evalStep_empty s z hs
      have hMono : ∀ {S₁ S₂ : α → Prop}, (∀ z, S₁ z → S₂ z) →
          ∀ i l w, evalStepsFrom pred i l S₁ w → evalStepsFrom pred i l S₂ w := by
        intro S₁ S₂ hS i l
        induction l generalizing S₁ S₂ i with
        | nil => intro w hw; exact hS w hw
        | cons t ts ih =>
            intro w hw
            exact ih (fun z ⟨ht, hp⟩ => ⟨evalStep_monotone t hS z ht, hp⟩) (i + 1) w hw
      exact evalStepsFrom_empty pred (idx + 1) rest y (hMono hSub (idx + 1) rest y hy)

/-- Disjunction over a list of authorization paths. -/
def evalAny {α : Type u} (paths : List (AuthPath α)) (u r : α) : Prop :=
  ∃ p, p ∈ paths ∧ evalPathForward p u r

/-- Policy decision with explicit deny precedence (`unless` / `Prohibited`). -/
def policyAllowed {α : Type u} (allowPaths denyPaths : List (AuthPath α)) (u r : α) : Prop :=
  evalAny allowPaths u r ∧ ¬ evalAny denyPaths u r

/-- Deny precedence (`unless_dominance`): any matching deny path refuses access
    regardless of how many allow paths hold. -/
theorem unless_dominance {α : Type u} {allowPaths denyPaths : List (AuthPath α)} {u r : α}
    (hDeny : evalAny denyPaths u r) :
    ¬ policyAllowed allowPaths denyPaths u r := by
  intro ⟨_, hNotDeny⟩
  exact hNotDeny hDeny

/-- Revocation never escalates: shrinking the allowed set or growing the denied
    set can never admit a previously refused `(u, r)`. -/
theorem revocation_no_escalation {α : Type u}
    {allow₁ allow₂ deny₁ deny₂ : α → α → Prop} {u r : α}
    (hAllowSub : allow₂ u r → allow₁ u r)
    (hDenySup : deny₁ u r → deny₂ u r) :
    (allow₂ u r ∧ ¬ deny₂ u r) → (allow₁ u r ∧ ¬ deny₁ u r) := by
  intro ⟨hA, hND⟩
  exact ⟨hAllowSub hA, fun hD => hND (hDenySup hD)⟩

/-- Dead-branch outsider short-circuit soundness: when no allow path reaches any
    scope for `u`, skipping all deny paths returns the exact empty set. -/
theorem outsider_short_circuit_sound {α : Type u}
    {allowPaths denyPaths : List (AuthPath α)} {u : α}
    (hEmptyAllow : ∀ r, ¬ evalAny allowPaths u r) :
    ∀ r, ¬ policyAllowed allowPaths denyPaths u r := by
  intro r ⟨hAllow, _⟩
  exact hEmptyAllow r hAllow

/-- Reversed relation `R⁻¹ y x := R x y`. -/
def revRel {α : Type u} (R : α → α → Prop) (y x : α) : Prop := R x y

/-- Helper: `iterReach` splits a final step cleanly for reversal induction. -/
theorem transRefl_step_left {α : Type u} {R : α → α → Prop} {x y z : α} {k : Nat}
    (hxy : R x y) (hyz : transRefl R k y z) :
    transRefl R (k + 1) x z := by
  induction k generalizing z with
  | zero =>
      subst hyz
      exact Or.inr ⟨x, rfl, hxy⟩
  | succ k' ih =>
      cases hyz with
      | inl hprev => exact Or.inl (ih hprev)
      | inr hstep =>
          rcases hstep with ⟨w, hw, hR⟩
          exact Or.inr ⟨w, ih hw, hR⟩

/-- Reversal symmetry of bounded reflexive-transitive closure:
    `transRefl R k x y ↔ transRefl (revRel R) k y x`. -/
theorem transRefl_reverse_iff {α : Type u} (R : α → α → Prop) :
    ∀ k (x y : α), transRefl R k x y ↔ transRefl (revRel R) k y x := by
  intro k
  induction k with
  | zero =>
      intro x y
      constructor <;> (intro h; exact h.symm)
  | succ k' ih =>
      intro x y
      constructor
      · intro h
        cases h with
        | inl hprev => exact Or.inl ((ih x y).mp hprev)
        | inr hstep =>
            rcases hstep with ⟨w, hw, hR⟩
            exact transRefl_step_left (R := revRel R) hR ((ih x w).mp hw)
      · intro h
        cases h with
        | inl hprev => exact Or.inl ((ih x y).mpr hprev)
        | inr hstep =>
            rcases hstep with ⟨w, hw, hR⟩
            exact transRefl_step_left (R := R) hR ((ih w y).mpr hw)

/-- Forward vs reverse multi-hop path equivalence over sequences of relations
    (including bounded transitive hops): reaching `r` forward from `u` holds
    iff reaching `u` backward from `r` along reversed steps. -/
def forwardChain {α : Type u} : List (α → α → Prop) → α → α → Prop
  | [], u, r => u = r
  | R :: rest, u, r => ∃ v, R u v ∧ forwardChain rest v r

def reverseChain {α : Type u} : List (α → α → Prop) → α → α → Prop
  | [], r, u => r = u
  | R :: rest, r, u => ∃ v, reverseChain rest r v ∧ revRel R v u

theorem forward_reverse_equiv {α : Type u} (chain : List (α → α → Prop)) (u r : α) :
    forwardChain chain u r ↔ reverseChain chain r u := by
  induction chain generalizing u with
  | nil =>
      constructor <;> (intro h; exact h.symm)
  | cons R rest ih =>
      constructor
      · intro ⟨v, hR, hRest⟩
        exact ⟨v, (ih v).mp hRest, hR⟩
      · intro ⟨v, hRest, hR⟩
        exact ⟨v, hR, (ih v).mpr hRest⟩

/-- The backward layer keeps every live input of a retained target.
    Restricting the frontier to that layer cannot hide a missing input
    when the original forward step requires all inputs. -/
theorem throughAll_exact_predecessors {α : Type u} {R : α → α → Prop}
    {S retained : α → Prop} {target : α}
    (keeps : ∀ input, R input target → retained input) :
    throughAll R (fun v => S v ∧ retained v) target ↔ throughAll R S target := by
  constructor
  · exact throughAll_monotone (fun _ h => h.1) target
  · intro ⟨existsPred, eachPred⟩
    exact ⟨existsPred, fun input h => ⟨eachPred input h, keeps input h⟩⟩

end Worth.RebacReachability
