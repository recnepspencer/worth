/-
Why `worth-authz` may stop a decision at the first covering ancestor.

`Access::decide` (`crates/worth-authz/src/rebac/access.rs`) hands the decision to
`decide_deny_free` (`crates/worth-authz/src/rebac/early_exit.rs`): when the
reader vouches that no subject holds a live deny, the allows of the targets a
request reaches are folded nearest first and the walk stops at the first
target where they cover the needed rights. `early_exit_equivalence` proves
that under the voucher this answers exactly what the complete walk with deny
dominance answers; `early_exit_needs_the_guard` shows the voucher cannot be
dropped.

Conformance: `crates/worth-authz/tests/suite/lean_conformance.rs` builds the
fixture below in a fact world and requires production to decide `earlyExitVector`
without denies and `denyVector` with the deep deny. Mutants: `mutants.py`.
-/

/- Assumptions & Code-Path Map
System guarantee: under the reader's no-deny voucher, the early-exit walk
decides exactly what the complete walk with deny dominance decides
(`early_exit_equivalence`), and the voucher is necessary
(`early_exit_needs_the_guard`).

Assumptions:
  A1 The early exit runs only when the reader vouched that no subject holds
     a live deny: `Access::decide` (crates/worth-authz/src/rebac/access.rs)
     checks `Standing::deny_free`, which `Authorizer::access`
     (crates/worth-authz/src/rebac/authorizer.rs) sets from
     `FactReader::subjects_have_any_deny`
     (crates/worth-authz/src/facts/reader.rs). The default answer is `true`,
     i.e. no voucher.
  A2 Ancestors are folded nearest first and the walk stops at the first
     covering target: `Access::decide_deny_free`
     (crates/worth-authz/src/rebac/early_exit.rs).
  A3 Environment: the reader's voucher is truthful (a `FactReader`
     obligation; the relational snapshot implements it).
  Reachability: `early_exit_vector` and `deny_vector` are concrete runs of
  both paths, replayed by crates/worth-authz/tests/suite/lean_conformance.rs.

Modeled Rust paths: crates/worth-authz/src/rebac/early_exit.rs
  (decide_deny_free, search_ancestors), crates/worth-authz/src/rebac/access.rs
  (Access::decide), crates/worth-authz/src/rebac/tally.rs (Tally::decide).

Unmodeled Rust paths: grant expiry windows, conflict-of-interest rules,
  partition and branch targets (crates/worth-authz/src/rebac/access.rs tally
  paths), the inherited memo (crates/worth-authz/src/rebac/inherited.rs), and
  traversal budgets (crates/worth-authz/src/rebac/traversal.rs).

Rust witnesses:
  crates/worth-authz/tests/suite/lean_conformance.rs::production_early_exit_matches_the_lean_exit_vectors
-/

namespace RebacEarlyExit

/-- One grant of a set of abilities to one subject on one target. -/
structure RightsGrant where
  subject : Nat
  target : Nat
  allow : Bool
  rights : List Nat
  deriving DecidableEq, Repr

/-- The abilities the grants of effect `allow` held by a subject give on `target`. -/
def rightsOn (holds : Nat → Bool) (grants : List RightsGrant) (allow : Bool) (target : Nat) :
    List Nat :=
  (grants.filter (fun g => g.allow == allow && holds g.subject && g.target == target)).flatMap
    (·.rights)

def covers (held needed : List Nat) : Bool := needed.all (fun a => held.contains a)

/-- The complete walk: allows over every reached target cover `needed`, and no
reached deny takes a needed ability. -/
def fullAllows (holds : Nat → Bool) (grants : List RightsGrant) (needed reached : List Nat) :
    Bool :=
  covers (reached.flatMap (rightsOn holds grants true)) needed &&
    needed.all (fun a => !(reached.flatMap (rightsOn holds grants false)).contains a)

/-- The early-exit walk: fold allows target by target, stopping at the first
cover; denies are not read. -/
def earlyExit (holds : Nat → Bool) (grants : List RightsGrant) (needed : List Nat) :
    List Nat → List Nat → Bool
  | held, [] => covers held needed
  | held, t :: rest =>
    covers (held ++ rightsOn holds grants true t) needed ||
      earlyExit holds grants needed (held ++ rightsOn holds grants true t) rest

/-- The reader's voucher: no grant held by a subject is a deny. -/
def NoActiveDenyFor (holds : Nat → Bool) (grants : List RightsGrant) : Prop :=
  ∀ g, g ∈ grants → holds g.subject = true → g.allow = true

theorem covers_append {held more needed : List Nat} (hit : covers held needed = true) :
    covers (held ++ more) needed = true := by
  simp only [covers, List.all_eq_true, List.contains_eq_any_beq, List.any_eq_true,
    beq_iff_eq] at hit ⊢
  intro a mem
  obtain ⟨x, xmem, same⟩ := hit a mem
  exact ⟨x, List.mem_append_left _ xmem, same⟩

/-- Stopping early never changes the answer of folding every allow. -/
theorem earlyExit_eq_covers (holds : Nat → Bool) (grants : List RightsGrant)
    (needed : List Nat) : ∀ (order held : List Nat),
    earlyExit holds grants needed held order =
      covers (held ++ order.flatMap (rightsOn holds grants true)) needed
  | [], held => by simp [earlyExit]
  | t :: rest, held => by
    rw [earlyExit, earlyExit_eq_covers holds grants needed rest, List.flatMap_cons,
      ← List.append_assoc]
    cases hit : covers (held ++ rightsOn holds grants true t) needed with
    | true =>
      have rest_too := covers_append (more := rest.flatMap (rightsOn holds grants true)) hit
      simp only [List.append_assoc] at rest_too
      simp [rest_too]
    | false => simp

/-- Under the voucher no reached target carries a deny the subjects hold. -/
theorem no_denies_on {holds : Nat → Bool} {grants : List RightsGrant}
    (guard : NoActiveDenyFor holds grants) (t : Nat) : rightsOn holds grants false t = [] := by
  have none : grants.filter
      (fun g => g.allow == false && holds g.subject && g.target == t) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro g mem
    cases held : holds g.subject with
    | false => simp
    | true => simp [guard g mem held]
  rw [rightsOn, none]
  rfl

/-- Early-exit BFS equivalence: with no active deny for the subjects, the walk
that stops at the first covering target allows exactly what the complete walk
with deny dominance allows. -/
theorem early_exit_equivalence {holds : Nat → Bool} {grants : List RightsGrant}
    (guard : NoActiveDenyFor holds grants) (needed reached : List Nat) :
    earlyExit holds grants needed [] reached = fullAllows holds grants needed reached := by
  have quiet : reached.flatMap (rightsOn holds grants false) = [] := by
    simp [no_denies_on guard]
  rw [earlyExit_eq_covers, fullAllows, quiet]
  simp

/-! ### Early-exit conformance fixture -/

/-- A row (target 0) under ancestors `1 <- 2 <- 3 <- 4`, visited nearest first. -/
def exitOrder : List Nat := [0, 1, 2, 3, 4]

def exitHolds (s : Nat) : Bool := s == 1

/-- Abilities are `Ability::ALL` positions: read 0, write 3, approve 5. -/
def exitAllows : List RightsGrant :=
  [⟨1, 1, true, [0]⟩, ⟨1, 3, true, [3]⟩, ⟨2, 2, true, [5]⟩]

/-- The same world plus a deny of write at depth 4. -/
def exitDenies : List RightsGrant := exitAllows ++ [⟨1, 4, false, [3]⟩]

def exitNeeds : List (List Nat) := [[0], [3], [0, 3], [5], []]

/-- What `Access::decide` must answer for each need when no deny exists, by
the early-exit walk. -/
def earlyExitVector : List Bool :=
  exitNeeds.map fun needed => earlyExit exitHolds exitAllows needed [] exitOrder

/-- What it must answer once the deep deny exists, by the complete walk. -/
def denyVector : List Bool :=
  exitNeeds.map fun needed => fullAllows exitHolds exitDenies needed exitOrder

theorem early_exit_vector : earlyExitVector = [true, true, true, false, true] := by decide

theorem deny_vector : denyVector = [true, false, false, false, true] := by decide

/-- The voucher is load-bearing: with a deny present, stopping early allows
what deny dominance refuses. -/
theorem early_exit_needs_the_guard :
    ¬ NoActiveDenyFor exitHolds exitDenies ∧
      earlyExit exitHolds exitDenies [3] [] exitOrder = true ∧
      fullAllows exitHolds exitDenies [3] exitOrder = false := by
  refine ⟨fun guard => ?_, by decide, by decide⟩
  have := guard ⟨1, 4, false, [3]⟩ (by decide) rfl
  exact Bool.false_ne_true this

end RebacEarlyExit
