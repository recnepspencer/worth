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
  (decision and least witness against an independent model). A path whose
  transitive steps must saturate keeps the forward walk. The fork ceiling is
  proved in `fork_ceiling/roster` (Verus) and
  `proofs/lean/semantic_git/SemanticGit/ForkGrantCeiling.lean`.

  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:19-40 sha256:f636576ff66767b77d0061e46864fbc2f31ef4b505d256160d0b8c8f1c9d3506
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:42-118 sha256:ff76f0e0e36f7d1eb350ac5d601e35311207f3d2d056f496bf0eeb08fe1ab8d3
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/resource_path.rs:120-158 sha256:7f37cdefc1679cc8e79d89eea7da294eddf823f76f64d778d9a2c6c7e6119a44
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted.rs:26-76 sha256:42d67fd333b3499ae25f80595543188ea95b05062d2d9385a4d09f0ad68b64f5
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/transitive.rs:140-191 sha256:d4239fc802677ad4165bc8fe7db117e5e248a2a9be08a1940c6f8e236df898fa
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/transitive.rs:234-257 sha256:c4445df813a71c7a4f1ee5f1f37804cc216d88841543a463b302eda198dc97fa
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/universal.rs:18-124 sha256:8efbd4aa8a3487d349cc23869dec1131a9d9a715a09d47c1b49bb3c908c4f902
  proof-mirror: crates/worth-relational-mutation/src/authorization/reachability.rs:149-220 sha256:beb6d483cc6ef49183d8ccc8889caeee6729731d66450cf96f157e9a01efd419
  proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/authorization/lowering.rs:20-80 sha256:438d1fb1e09fb72530b332fe084eb84cc875e0ba6618c93bfc81515274daca50
  proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/eligibility/batch/index.rs:80-99 sha256:583399aa7b3299808eb83fa8aa3700ef9d65a4480e375cce4be2e07c6d736da4
  proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/eligibility/batch/index.rs:212-280 sha256:6fa0a6b8e4ce2e6b02ae3769058a91b221164802e9a29d359ea7dd60213de32d
  proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/anchored/recorded.rs:1-278 sha256:ec17f612fc077e5fe658c535ad606d972ed6373ccc05f265b3fa0cfa761785f1
-/

namespace Worth.RebacReachability

universe u

/-- One single-hop relational step from a frontier `S` along relation `R`. -/
def step {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (S : Î± â†’ Prop) (y : Î±) : Prop :=
  âˆƒ x, S x âˆ§ R x y

/-- Monotonicity of a single step in the frontier set. -/
theorem step_monotone {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {Sâ‚ Sâ‚‚ : Î± â†’ Prop}
    (hSub : âˆ€ x, Sâ‚ x â†’ Sâ‚‚ x) :
    âˆ€ y, step R Sâ‚ y â†’ step R Sâ‚‚ y := by
  intro y âŸ¨x, hx, hRâŸ©
  exact âŸ¨x, hSub x hx, hRâŸ©

/-- Bounded cumulative reachability: `iterReach R base k` is the set reached
    from `base` in `0..=k` hops along `R`. Mirrors the layered `ClosureMemo::walk` up to `max_depth`. -/
def iterReach {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (base : Î± â†’ Prop) : Nat â†’ Î± â†’ Prop
  | 0 => base
  | k + 1 => fun y => iterReach R base k y âˆ¨ step R (iterReach R base k) y

/-- Reflexive-transitive reachability (`0..=max_depth`, `include_self = true`). -/
def transRefl {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (maxDepth : Nat) (x y : Î±) : Prop :=
  iterReach R (fun z => z = x) maxDepth y

/-- Strict transitive reachability (`1..=max_depth`, `include_self = false`). -/
def transStrict {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (maxDepth : Nat) (x y : Î±) : Prop :=
  match maxDepth with
  | 0 => False
  | k + 1 => iterReach R (fun z => R x z) k y

/-- `iterReach` is monotone in its base frontier. -/
theorem iterReach_monotone {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {Sâ‚ Sâ‚‚ : Î± â†’ Prop}
    (hSub : âˆ€ x, Sâ‚ x â†’ Sâ‚‚ x) :
    âˆ€ k y, iterReach R Sâ‚ k y â†’ iterReach R Sâ‚‚ k y
  | 0, _, hy => hSub _ hy
  | k + 1, y, Or.inl hy => Or.inl (iterReach_monotone hSub k y hy)
  | k + 1, _, Or.inr âŸ¨x, hx, hRâŸ© =>
      Or.inr âŸ¨x, iterReach_monotone hSub k x hx, hRâŸ©

/-- `iterReach` is monotone in the relation `R` (adding edges only widens reach). -/
theorem iterReach_monotone_rel {Î± : Type u} {Râ‚ Râ‚‚ : Î± â†’ Î± â†’ Prop} {base : Î± â†’ Prop}
    (hRel : âˆ€ x y, Râ‚ x y â†’ Râ‚‚ x y) :
    âˆ€ k y, iterReach Râ‚ base k y â†’ iterReach Râ‚‚ base k y
  | 0, _, hy => hy
  | k + 1, y, Or.inl hy => Or.inl (iterReach_monotone_rel hRel k y hy)
  | k + 1, y, Or.inr âŸ¨x, hx, hRâŸ© =>
      Or.inr âŸ¨x, iterReach_monotone_rel hRel k x hx, hRel x y hRâŸ©

/-- Increasing the depth bound never shrinks `iterReach`. -/
theorem iterReach_increasing {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {base : Î± â†’ Prop}
    {kâ‚ kâ‚‚ : Nat} (hle : kâ‚ â‰¤ kâ‚‚) :
    âˆ€ y, iterReach R base kâ‚ y â†’ iterReach R base kâ‚‚ y := by
  induction hle with
  | refl => intro _ hy; exact hy
  | step _ ih => intro y hy; exact Or.inl (ih y hy)

/-- Fixed-point stabilization: once one round discovers no new entity (matching
    `current_layer.is_empty()` in `tabulate_fixed_point`), every deeper bound
    `m â‰¥ k` yields the exact same reachable set. -/
theorem lfp_stabilizes {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {base : Î± â†’ Prop} {k : Nat}
    (hFix : âˆ€ y, step R (iterReach R base k) y â†’ iterReach R base k y) :
    âˆ€ m, k â‰¤ m â†’ âˆ€ y, iterReach R base m y â†” iterReach R base k y := by
  intro m hle
  induction hle with
  | refl => intro y; exact Iff.rfl
  | step hkm ih =>
      intro y
      constructor
      Â· intro hy
        cases hy with
        | inl hprev => exact (ih y).mp hprev
        | inr hstep =>
            rcases hstep with âŸ¨x, hx, hRâŸ©
            exact hFix y âŸ¨x, (ih x).mp hx, hRâŸ©
      Â· intro hk
        exact Or.inl ((ih y).mpr hk)

/-- Strict transitive reachability emits `start` on a 1-hop self-loop, while an
    isolated entity with no outgoing edges is never emitted. -/
theorem strict_emits_on_self_loop {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {x : Î±} {k : Nat}
    (hLoop : R x x) :
    transStrict R (k + 1) x x := by
  exact iterReach_increasing (Nat.zero_le k) x hLoop

theorem strict_isolated_not_emitted {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {x : Î±}
    (hNoOut : âˆ€ z, Â¬ R x z) :
    âˆ€ k y, Â¬ transStrict R k x y := by
  intro k y
  cases k with
  | zero => exact False.elim
  | succ k' =>
      suffices h : âˆ€ n z, Â¬ iterReach R (fun w => R x w) n z from h k' y
      intro n
      induction n with
      | zero => exact hNoOut
      | succ n' ih =>
          intro z hz
          cases hz with
          | inl hprev => exact ih z hprev
          | inr hstep =>
              rcases hstep with âŸ¨w, hw, _âŸ©
              exact ih w hw

/-- Non-vacuous fail-closed universal traversal step (`throughAll`):
    `y` is admitted iff it has at least one live predecessor and every live
    predecessor is in the prior frontier `S`. Mirrors `universal::traverse_all`. -/
def throughAll {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (S : Î± â†’ Prop) (y : Î±) : Prop :=
  (âˆƒ x, R x y) âˆ§ (âˆ€ x, R x y â†’ S x)

/-- Vacuous universal check fails closed: an entity with zero predecessors
    never passes `throughAll`. -/
theorem throughAll_vacuous_fails_closed {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {S : Î± â†’ Prop} {y : Î±}
    (hEmpty : âˆ€ x, Â¬ R x y) :
    Â¬ throughAll R S y := by
  intro âŸ¨âŸ¨x, hRâŸ©, _âŸ©
  exact hEmpty x hR

/-- `throughAll` is monotone in the prior frontier `S`. -/
theorem throughAll_monotone {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {Sâ‚ Sâ‚‚ : Î± â†’ Prop}
    (hSub : âˆ€ x, Sâ‚ x â†’ Sâ‚‚ x) :
    âˆ€ y, throughAll R Sâ‚ y â†’ throughAll R Sâ‚‚ y := by
  intro y âŸ¨hNonEmpty, hAllâŸ©
  exact âŸ¨hNonEmpty, fun x hR => hSub x (hAll x hR)âŸ©

/-- Adding a new unsatisfied predecessor edge revokes `throughAll` (justifying
    capturing the full inverse adjacency dependency on every candidate). -/
theorem throughAll_revoked_by_new_unsatisfied_predecessor {Î± : Type u}
    {R : Î± â†’ Î± â†’ Prop} {S : Î± â†’ Prop} {xâ‚€ y : Î±}
    (hMissing : Â¬ S xâ‚€) :
    Â¬ throughAll (fun a b => R a b âˆ¨ (a = xâ‚€ âˆ§ b = y)) S y := by
  intro âŸ¨_, hAllâŸ©
  exact hMissing (hAll xâ‚€ (Or.inr âŸ¨rfl, rflâŸ©))

/-- One lowered traversal step in the authorization IR. -/
inductive TraversalStep (Î± : Type u) where
  | single (R : Î± â†’ Î± â†’ Prop)
  | transitive (includeSelf : Bool) (maxDepth : Nat) (R : Î± â†’ Î± â†’ Prop)
  | all (R : Î± â†’ Î± â†’ Prop)

/-- One step evaluated on a frontier set `S`. -/
def evalStep {Î± : Type u} : TraversalStep Î± â†’ (Î± â†’ Prop) â†’ (Î± â†’ Prop)
  | .single R, S => step R S
  | .transitive true d R, S => fun y => âˆƒ x, S x âˆ§ transRefl R d x y
  | .transitive false d R, S => fun y => âˆƒ x, S x âˆ§ transStrict R d x y
  | .all R, S => throughAll R S

/-- Every traversal step is monotone in its input frontier `S`. -/
theorem evalStep_monotone {Î± : Type u} (s : TraversalStep Î±) {Sâ‚ Sâ‚‚ : Î± â†’ Prop}
    (hSub : âˆ€ x, Sâ‚ x â†’ Sâ‚‚ x) :
    âˆ€ y, evalStep s Sâ‚ y â†’ evalStep s Sâ‚‚ y := by
  cases s with
  | single R => exact step_monotone hSub
  | transitive inc d R =>
      cases inc with
      | true =>
          intro y âŸ¨x, hx, hTâŸ©
          exact âŸ¨x, hSub x hx, hTâŸ©
      | false =>
          intro y âŸ¨x, hx, hTâŸ©
          exact âŸ¨x, hSub x hx, hTâŸ©
  | all R => exact throughAll_monotone hSub

/-- A lowered authorization path is a sequence of traversal steps paired with
    optional per-ordinal predicates (`pred i : Î± â†’ Prop`). -/
structure AuthPath (Î± : Type u) where
  steps : List (TraversalStep Î±)
  pred : Nat â†’ Î± â†’ Prop

/-- Single-pass frontier evaluation starting from principal `u` at ordinal `idx`,
    mirroring `reach` in the admitted path evaluator. -/
def evalStepsFrom {Î± : Type u} (pred : Nat â†’ Î± â†’ Prop) :
    Nat â†’ List (TraversalStep Î±) â†’ (Î± â†’ Prop) â†’ (Î± â†’ Prop)
  | _, [], S => S
  | idx, s :: rest, S =>
      let next : Î± â†’ Prop := fun y => evalStep s S y âˆ§ pred (idx + 1) y
      evalStepsFrom pred (idx + 1) rest next

def evalPathReach {Î± : Type u} (p : AuthPath Î±) (u : Î±) : Î± â†’ Prop :=
  evalStepsFrom p.pred 0 p.steps (fun x => x = u âˆ§ p.pred 0 x)

/-- Point-by-point forward evaluation for `(u, r)` mirroring `observe_authorization`. -/
def evalPathForward {Î± : Type u} (p : AuthPath Î±) (u r : Î±) : Prop :=
  evalPathReach p u r

/-- Helper: an empty frontier propagates to an empty frontier under every step. -/
theorem evalStep_empty {Î± : Type u} (s : TraversalStep Î±) :
    âˆ€ y, Â¬ evalStep s (fun _ => False) y := by
  cases s with
  | single R =>
      intro y âŸ¨_, hF, _âŸ©
      exact hF
  | transitive inc d R =>
      cases inc with
      | true => intro y âŸ¨_, hF, _âŸ©; exact hF
      | false => intro y âŸ¨_, hF, _âŸ©; exact hF
  | all R =>
      intro y âŸ¨âŸ¨x, hRâŸ©, hAllâŸ©
      exact hAll x hR

theorem evalStepsFrom_empty {Î± : Type u} (pred : Nat â†’ Î± â†’ Prop) :
    âˆ€ idx steps y, Â¬ evalStepsFrom pred idx steps (fun _ => False) y
  | _, [], _, hF => hF
  | idx, s :: rest, y, hy => by
      have hSub : âˆ€ z, (evalStep s (fun _ => False) z âˆ§ pred (idx + 1) z) â†’ False := by
        intro z âŸ¨hs, _âŸ©
        exact evalStep_empty s z hs
      have hMono : âˆ€ {Sâ‚ Sâ‚‚ : Î± â†’ Prop}, (âˆ€ z, Sâ‚ z â†’ Sâ‚‚ z) â†’
          âˆ€ i l w, evalStepsFrom pred i l Sâ‚ w â†’ evalStepsFrom pred i l Sâ‚‚ w := by
        intro Sâ‚ Sâ‚‚ hS i l
        induction l generalizing Sâ‚ Sâ‚‚ i with
        | nil => intro w hw; exact hS w hw
        | cons t ts ih =>
            intro w hw
            exact ih (fun z âŸ¨ht, hpâŸ© => âŸ¨evalStep_monotone t hS z ht, hpâŸ©) (i + 1) w hw
      exact evalStepsFrom_empty pred (idx + 1) rest y (hMono hSub (idx + 1) rest y hy)

/-- Disjunction over a list of authorization paths. -/
def evalAny {Î± : Type u} (paths : List (AuthPath Î±)) (u r : Î±) : Prop :=
  âˆƒ p, p âˆˆ paths âˆ§ evalPathForward p u r

/-- Policy decision with explicit deny precedence (`unless` / `Prohibited`). -/
def policyAllowed {Î± : Type u} (allowPaths denyPaths : List (AuthPath Î±)) (u r : Î±) : Prop :=
  evalAny allowPaths u r âˆ§ Â¬ evalAny denyPaths u r

/-- Deny precedence (`unless_dominance`): any matching deny path refuses access
    regardless of how many allow paths hold. -/
theorem unless_dominance {Î± : Type u} {allowPaths denyPaths : List (AuthPath Î±)} {u r : Î±}
    (hDeny : evalAny denyPaths u r) :
    Â¬ policyAllowed allowPaths denyPaths u r := by
  intro âŸ¨_, hNotDenyâŸ©
  exact hNotDeny hDeny

/-- Revocation never escalates: shrinking the allowed set or growing the denied
    set can never admit a previously refused `(u, r)`. -/
theorem revocation_no_escalation {Î± : Type u}
    {allowâ‚ allowâ‚‚ denyâ‚ denyâ‚‚ : Î± â†’ Î± â†’ Prop} {u r : Î±}
    (hAllowSub : allowâ‚‚ u r â†’ allowâ‚ u r)
    (hDenySup : denyâ‚ u r â†’ denyâ‚‚ u r) :
    (allowâ‚‚ u r âˆ§ Â¬ denyâ‚‚ u r) â†’ (allowâ‚ u r âˆ§ Â¬ denyâ‚ u r) := by
  intro âŸ¨hA, hNDâŸ©
  exact âŸ¨hAllowSub hA, fun hD => hND (hDenySup hD)âŸ©

/-- Dead-branch outsider short-circuit soundness: when no allow path reaches any
    scope for `u`, skipping all deny paths returns the exact empty set. -/
theorem outsider_short_circuit_sound {Î± : Type u}
    {allowPaths denyPaths : List (AuthPath Î±)} {u : Î±}
    (hEmptyAllow : âˆ€ r, Â¬ evalAny allowPaths u r) :
    âˆ€ r, Â¬ policyAllowed allowPaths denyPaths u r := by
  intro r âŸ¨hAllow, _âŸ©
  exact hEmptyAllow r hAllow

/-- Reversed relation `Râ»Â¹ y x := R x y`. -/
def revRel {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (y x : Î±) : Prop := R x y

/-- Helper: `iterReach` splits a final step cleanly for reversal induction. -/
theorem transRefl_step_left {Î± : Type u} {R : Î± â†’ Î± â†’ Prop} {x y z : Î±} {k : Nat}
    (hxy : R x y) (hyz : transRefl R k y z) :
    transRefl R (k + 1) x z := by
  induction k generalizing z with
  | zero =>
      subst hyz
      exact Or.inr âŸ¨x, rfl, hxyâŸ©
  | succ k' ih =>
      cases hyz with
      | inl hprev => exact Or.inl (ih hprev)
      | inr hstep =>
          rcases hstep with âŸ¨w, hw, hRâŸ©
          exact Or.inr âŸ¨w, ih hw, hRâŸ©

/-- Reversal symmetry of bounded reflexive-transitive closure:
    `transRefl R k x y â†” transRefl (revRel R) k y x`. -/
theorem transRefl_reverse_iff {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) :
    âˆ€ k (x y : Î±), transRefl R k x y â†” transRefl (revRel R) k y x := by
  intro k
  induction k with
  | zero =>
      intro x y
      constructor <;> (intro h; exact h.symm)
  | succ k' ih =>
      intro x y
      constructor
      Â· intro h
        cases h with
        | inl hprev => exact Or.inl ((ih x y).mp hprev)
        | inr hstep =>
            rcases hstep with âŸ¨w, hw, hRâŸ©
            exact transRefl_step_left (R := revRel R) hR ((ih x w).mp hw)
      Â· intro h
        cases h with
        | inl hprev => exact Or.inl ((ih x y).mpr hprev)
        | inr hstep =>
            rcases hstep with âŸ¨w, hw, hRâŸ©
            exact transRefl_step_left (R := R) hR ((ih w y).mpr hw)

/-- Forward vs reverse multi-hop path equivalence over sequences of relations
    (including bounded transitive hops): reaching `r` forward from `u` holds
    iff reaching `u` backward from `r` along reversed steps. -/
def forwardChain {Î± : Type u} : List (Î± â†’ Î± â†’ Prop) â†’ Î± â†’ Î± â†’ Prop
  | [], u, r => u = r
  | R :: rest, u, r => âˆƒ v, R u v âˆ§ forwardChain rest v r

def reverseChain {Î± : Type u} : List (Î± â†’ Î± â†’ Prop) â†’ Î± â†’ Î± â†’ Prop
  | [], r, u => r = u
  | R :: rest, r, u => âˆƒ v, reverseChain rest r v âˆ§ revRel R v u

theorem forward_reverse_equiv {Î± : Type u} (chain : List (Î± â†’ Î± â†’ Prop)) (u r : Î±) :
    forwardChain chain u r â†” reverseChain chain r u := by
  induction chain generalizing u with
  | nil =>
      constructor <;> (intro h; exact h.symm)
  | cons R rest ih =>
      constructor
      Â· intro âŸ¨v, hR, hRestâŸ©
        exact âŸ¨v, (ih v).mp hRest, hRâŸ©
      Â· intro âŸ¨v, hRest, hRâŸ©
        exact âŸ¨v, hR, (ih v).mpr hRestâŸ©

/-- The backward layer keeps every live input of a retained target.
    Restricting the frontier to that layer cannot hide a missing input
    when the original forward step requires all inputs. -/
theorem throughAll_exact_predecessors {Î± : Type u} {R : Î± â†’ Î± â†’ Prop}
    {S retained : Î± â†’ Prop} {target : Î±}
    (keeps : âˆ€ input, R input target â†’ retained input) :
    throughAll R (fun v => S v âˆ§ retained v) target â†” throughAll R S target := by
  constructor
  Â· exact throughAll_monotone (fun _ h => h.1) target
  Â· intro âŸ¨existsPred, eachPredâŸ©
    exact âŸ¨existsPred, fun input h => âŸ¨eachPred input h, keeps input hâŸ©âŸ©


/-- A deny BFS either establishes saturation or refuses the entire decision.
    For strict traversal the base is the one-hop neighborhood, so the same
    test detects a cycle returning to an otherwise un-emitted root. -/
def denyClosureComplete {Î± : Type u} (R : Î± â†’ Î± â†’ Prop) (base : Î± â†’ Prop)
    (depth : Nat) : Prop :=
  âˆ€ y, step R (iterReach R base depth) y â†’ iterReach R base depth y

def grantAfterTransitiveDeny {Î± : Type u} (allow : Prop) (R : Î± â†’ Î± â†’ Prop)
    (base : Î± â†’ Prop) (depth : Nat) (target : Î±) : Prop :=
  allow âˆ§ denyClosureComplete R base depth âˆ§ Â¬ iterReach R base depth target

/-- Even a path that needs more than the admitted depth cannot turn into a
    grant. A saturated prefix contains every deeper witness. -/
theorem transitive_deny_dominates_allow {Î± : Type u} (allow : Prop)
    {R : Î± â†’ Î± â†’ Prop} {base : Î± â†’ Prop} {depth distance : Nat} {target : Î±}
    (matched : iterReach R base distance target) :
    Â¬ grantAfterTransitiveDeny allow R base depth target := by
  intro âŸ¨_, complete, noDenyâŸ©
  apply noDeny
  by_cases under : distance â‰¤ depth
  Â· exact iterReach_increasing under target matched
  Â· exact (lfp_stabilizes complete distance (by omega) target).mp matched

def seekAfter (cursor : Nat) (keys : List Nat) : List Nat :=
  keys.dropWhile (fun key => decide (key â‰¤ cursor))

/-- The ordered seek drops exactly the excluded prefix. -/
theorem keyset_seek_complete {keys : List Nat} (ordered : keys.Pairwise (Â· < Â·))
    (cursor : Nat) :
    seekAfter cursor keys = keys.filter (fun key => decide (cursor < key)) := by
  induction keys with
  | nil => rfl
  | cons key rest ih =>
    have âŸ¨before, tailâŸ© := List.pairwise_cons.mp ordered
    by_cases excluded : key â‰¤ cursor
    Â· have included : Â¬ cursor < key := by omega
      simp [seekAfter, excluded, included, â† ih tail, seekAfter]
    Â· have included : cursor < key := by omega
      have unchanged : rest.filter (fun k => decide (cursor < k)) = rest := by
        apply List.filter_eq_self.mpr
        intro k hk
        exact decide_eq_true (Nat.lt_trans included (before k hk))
      simp [seekAfter, excluded, included, unchanged]

theorem keyset_page_ordered {keys : List Nat} (ordered : keys.Pairwise (Â· < Â·))
    (cursor width : Nat) :
    ((seekAfter cursor keys).take width).Pairwise (Â· < Â·) :=
  (ordered.sublist (List.dropWhile_sublist _)).take

theorem keyset_page_complete {keys : List Nat} (ordered : keys.Pairwise (Â· < Â·))
    (cursor width : Nat) :
    (seekAfter cursor keys).take width ++ (seekAfter cursor keys).drop width =
      keys.filter (fun key => decide (cursor < key)) := by
  rw [List.take_append_drop, keyset_seek_complete ordered]

/-- Every key in a page sorts strictly before every key left for later pages. -/
theorem keyset_pages_disjoint {keys : List Nat} (ordered : keys.Pairwise (Â· < Â·))
    (cursor width : Nat) :
    âˆ€ x âˆˆ (seekAfter cursor keys).take width,
      âˆ€ y âˆˆ (seekAfter cursor keys).drop width, x < y := by
  have whole : (seekAfter cursor keys).Pairwise (Â· < Â·) :=
    ordered.sublist (List.dropWhile_sublist _)
  have combined : ((seekAfter cursor keys).take width ++
      (seekAfter cursor keys).drop width).Pairwise (Â· < Â·) := by
    rwa [List.take_append_drop]
  exact (List.pairwise_append.mp combined).2.2


/-- Resuming at a page's last key leaves precisely the unreturned tail,
    including when that key is the final entry in the index. -/
theorem keyset_resume_at_last (served rest : List Nat) (cursor : Nat)
    (ordered : (served ++ cursor :: rest).Pairwise (Â· < Â·)) :
    seekAfter cursor (served ++ cursor :: rest) = rest := by
  have âŸ¨_, orderedTail, beforeâŸ© := List.pairwise_append.mp ordered
  have removed : served.filter (fun key => decide (cursor < key)) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro key hk
    have h := before key hk cursor (by simp)
    simp [show Â¬ cursor < key by omega]
  have kept : rest.filter (fun key => decide (cursor < key)) = rest := by
    apply List.filter_eq_self.mpr
    intro key hk
    exact decide_eq_true ((List.pairwise_cons.mp orderedTail).1 key hk)
  rw [keyset_seek_complete ordered, List.filter_append, removed]
  simp [kept]

end Worth.RebacReachability
