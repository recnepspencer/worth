/-!
# Branch and data separation, and path-rule deny dominance

Models how `crates/worth-authz/src/rebac/access.rs` (`Access::row_tally`,
`partition_tally`, `branch_row_share`) and
`crates/worth-authz/src/rebac/path_walk.rs` (`path_tally`, `path_reaches`) fold the
grants that decide one row, and how `crates/worth-authz/src/rebac/tally.rs`
(`Tally::decide`) decides it.

A branch grant opens operations on the branch itself (entering, committing,
merging). A row's data rights come only from its own grants (its entity,
what it inherits from, its scope) and the policy's path rules. The grants
on the audience's branch contribute their denies and withheld rights to
every row of the branch, never an allow. A path rule applies exactly when
its hops, walked from the row, lead to one of the audience's subjects; a
path deny then dominates every allow.

Mutant check (`mutants.py`): letting the branch share keep its allows breaks
`branch_allow_discloses_no_row` and `separation_vector`; dropping its denies
breaks `branch_deny_dominates_rows`; ignoring a hop's predicate or skipping
a hop breaks `walk_exact`; folding a path deny as an allow breaks
`path_deny_dominates`.

`crates/worth-authz/tests/suite/lean_conformance.rs` runs `fixtureGrants`
and `fixtureNeeds` through production and compares with `separation_vector`.
-/

/- Assumptions & Code-Path Map
System guarantee: no grant on a branch, however broad, discloses or lets the
audience write a row; a deny on the branch, on the row, or from an applying
path rule withholds the denied rights whatever allows the audience holds
(`branch_allow_discloses_no_row`, `branch_deny_dominates_rows`,
`path_deny_dominates`); a path rule applies exactly along a chain of its
hops (`walk_exact`).

Assumptions:
  A1 The tallies on the row's own targets (entity, inherited entities,
     scope) are inputs here; their reachability is RebacReachability.lean.
  A2 Live, purpose-admitted grants held by a subject are already selected
     (`Access::target_tally`); delegation attenuation narrows a grant's
     rights before it is tallied.
  A3 The traversal budget fails a walk closed (an error, never a partial
     answer), so the modelled walk is the complete one.

Modeled Rust paths: crates/worth-authz/src/rebac/access.rs,
  crates/worth-authz/src/rebac/path_walk.rs, crates/worth-authz/src/rebac/tally.rs,
  crates/worth-authz/src/kernel/tally.rs (`branch_row_share`, also Verus).

Unmodeled Rust paths: the partition fast path (`partition_access`), which
  answers whole only when no deny, conflict or path rule can withhold a needed
  right; the early exit (RebacEarlyExit.lean); conflict-of-interest relations.

Rust witnesses:
  crates/worth-authz/tests/suite/lean_conformance.rs::production_row_decisions_match_the_lean_separation_vector
-/

namespace BranchDataSeparation

/-- What applicable grants allow, deny and withhold, abilities as naturals. -/
structure Tally where
  allow : List Nat
  deny : List Nat
  conflict : List Nat
  deriving DecidableEq, Repr

def Tally.union (a b : Tally) : Tally :=
  ⟨a.allow ++ b.allow, a.deny ++ b.deny, a.conflict ++ b.conflict⟩

/-- `Tally::decide`: allowed iff no needed right is denied, every needed
right is allowed, and none is withheld. -/
def decide (t : Tally) (needed : List Nat) : Bool :=
  needed.all (fun a => !t.deny.contains a) && needed.all t.allow.contains &&
    needed.all (fun a => !t.conflict.contains a)

/-- `branch_row_share`: a branch's denies and withheld rights, never an allow. -/
def branchRowShare (branch : Tally) : Tally := ⟨[], branch.deny, branch.conflict⟩

/-- `Access::row_tally`: the row's own grants, the branch's share, path rules. -/
def rowTally (own branch paths : Tally) : Tally :=
  (own.union (branchRowShare branch)).union paths

/-- The row decision does not depend on what the branch allows. -/
theorem branch_allow_discloses_no_row (own paths : Tally) (b₁ b₂ : Tally)
    (deny : b₁.deny = b₂.deny) (conflict : b₁.conflict = b₂.conflict) (needed : List Nat) :
    decide (rowTally own b₁ paths) needed = decide (rowTally own b₂ paths) needed := by
  simp [rowTally, branchRowShare, deny, conflict]

theorem all_false_of_mem {p : Nat → Bool} {l : List Nat} {a : Nat} (mem : a ∈ l)
    (fails : p a = false) : l.all p = false := by
  rw [List.all_eq_false]
  exact ⟨a, mem, by simp [fails]⟩

/-- A needed right the tally denies is refused. -/
theorem denied_refused {t : Tally} {a : Nat} {needed : List Nat} (mem : a ∈ needed)
    (denied : a ∈ t.deny) : decide t needed = false := by
  have refused : needed.all (fun a => !t.deny.contains a) = false :=
    all_false_of_mem mem (by simp [denied])
  simp only [decide, refused, Bool.false_and]

/-- Without a row or path allow, no branch grant opens a row. -/
theorem branch_grants_alone_open_no_row (branch : Tally) {a : Nat} (needed : List Nat)
    (mem : a ∈ needed) :
    decide (rowTally ⟨[], [], []⟩ branch ⟨[], [], []⟩) needed = false := by
  have unallowed : needed.all (rowTally ⟨[], [], []⟩ branch ⟨[], [], []⟩).allow.contains = false :=
    all_false_of_mem mem (by simp [rowTally, branchRowShare, Tally.union])
  simp only [decide, unallowed, Bool.and_false, Bool.false_and]

/-- A deny on the branch withholds the right from every row of the branch. -/
theorem branch_deny_dominates_rows (own branch paths : Tally) {a : Nat} {needed : List Nat}
    (mem : a ∈ needed) (denied : a ∈ branch.deny) :
    decide (rowTally own branch paths) needed = false :=
  denied_refused mem (by simp [rowTally, branchRowShare, Tally.union, denied])

/-! ## Path rules -/

/-- One hop: the relation's edges `(from, to)` in the hop's direction, and
the predicate a reached node's field must satisfy. -/
structure Hop where
  edges : List (Nat × Nat)
  admits : Nat → Bool

/-- One hop from every frontier node: the admitted nodes its edges reach. -/
def step (hop : Hop) (frontier : List Nat) : List Nat :=
  frontier.flatMap fun n =>
    (hop.edges.filter fun e => e.1 == n && hop.admits e.2).map (·.2)

def walk : List Hop → List Nat → List Nat
  | [], frontier => frontier
  | hop :: hops, frontier => walk hops (step hop frontier)

/-- A chain of exactly the rule's hops, in order, each to an admitted node. -/
inductive Chain : List Hop → Nat → Nat → Prop
  | done (n : Nat) : Chain [] n n
  | hop {h : Hop} {hs : List Hop} {a b c : Nat} :
      (a, b) ∈ h.edges → h.admits b = true → Chain hs b c → Chain (h :: hs) a c

theorem step_exact {h : Hop} {frontier : List Nat} {b : Nat} :
    b ∈ step h frontier ↔ ∃ a ∈ frontier, (a, b) ∈ h.edges ∧ h.admits b = true := by
  simp only [step, List.mem_flatMap, List.mem_map, List.mem_filter, Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro ⟨a, mem, ⟨x, y⟩, ⟨edge, rfl, admits⟩, rfl⟩
    exact ⟨x, mem, edge, admits⟩
  · rintro ⟨a, mem, edge, admits⟩
    exact ⟨a, mem, (a, b), ⟨edge, rfl, admits⟩, rfl⟩

/-- The walk reaches exactly the ends of chains of the rule's hops. -/
theorem walk_exact (hops : List Hop) :
    ∀ (frontier : List Nat) (c : Nat), c ∈ walk hops frontier ↔ ∃ a ∈ frontier, Chain hops a c := by
  induction hops with
  | nil =>
    intro frontier c
    constructor
    · exact fun mem => ⟨c, mem, .done c⟩
    · rintro ⟨a, mem, chain⟩
      cases chain
      exact mem
  | cons h hs ih =>
    intro frontier c
    simp only [walk, ih, step_exact]
    constructor
    · rintro ⟨b, ⟨a, mem, edge, admits⟩, chain⟩
      exact ⟨a, mem, .hop edge admits chain⟩
    · rintro ⟨a, mem, chain⟩
      cases chain with
      | hop edge admits rest => exact ⟨_, ⟨a, mem, edge, admits⟩, rest⟩

structure PathRule where
  hops : List Hop
  allow : Bool
  rights : List Nat

/-- `path_reaches`: a non-empty rule whose walk from `entity` ends at a subject. -/
def reaches (rule : PathRule) (subjects : List Nat) (entity : Nat) : Bool :=
  !rule.hops.isEmpty && (walk rule.hops [entity]).any subjects.contains

/-- `path_tally`: every applying rule's rights, as an allow or a deny. -/
def pathTally (rules : List PathRule) (subjects : List Nat) (entity : Nat) : Tally :=
  rules.foldr (fun rule t =>
    if reaches rule subjects entity then
      if rule.allow then ⟨rule.rights ++ t.allow, t.deny, t.conflict⟩
      else ⟨t.allow, rule.rights ++ t.deny, t.conflict⟩
    else t) ⟨[], [], []⟩

theorem path_deny_in_tally {rules : List PathRule} {subjects : List Nat} {entity a : Nat}
    {rule : PathRule} (mem : rule ∈ rules) (deny : rule.allow = false)
    (applies : reaches rule subjects entity = true) (held : a ∈ rule.rights) :
    a ∈ (pathTally rules subjects entity).deny := by
  induction rules with
  | nil => cases mem
  | cons r rs ih =>
    simp only [pathTally, List.foldr_cons] at ih ⊢
    rcases List.mem_cons.mp mem with rfl | tail
    · simp [applies, deny, held]
    · have := ih tail
      split <;> (try split) <;> simp [this]

/-- A path deny that applies withholds its rights whatever else allows them. -/
theorem path_deny_dominates (own branch : Tally) {rules : List PathRule} {subjects : List Nat}
    {entity a : Nat} {needed : List Nat} {rule : PathRule} (mem : rule ∈ rules)
    (deny : rule.allow = false) (applies : reaches rule subjects entity = true)
    (held : a ∈ rule.rights) (need : a ∈ needed) :
    decide (rowTally own branch (pathTally rules subjects entity)) needed = false := by
  have denied := path_deny_in_tally mem deny applies held
  exact denied_refused need (by simp [rowTally, Tally.union, denied])

/-- A path rule applies only along a chain of its hops to a subject. -/
theorem reaches_exact {rule : PathRule} {subjects : List Nat} {entity : Nat} :
    reaches rule subjects entity = true ↔
      rule.hops ≠ [] ∧ ∃ s ∈ subjects, Chain rule.hops entity s := by
  simp only [reaches, Bool.and_eq_true, Bool.not_eq_true', List.isEmpty_eq_false_iff,
    List.any_eq_true, List.contains_iff_mem, ne_eq]
  constructor
  · rintro ⟨hops, s, walked, subject⟩
    obtain ⟨a, start, chain⟩ := (walk_exact rule.hops [entity] s).mp walked
    simp only [List.mem_singleton] at start
    exact ⟨hops, s, subject, start ▸ chain⟩
  · rintro ⟨hops, s, subject, chain⟩
    exact ⟨hops, s, (walk_exact rule.hops [entity] s).mpr ⟨entity, by simp, chain⟩, subject⟩

/-! ## Concrete fixture

Grants as `⟨subject, target, allow, [abilities]⟩`: target `0` is the
reader's branch, `1` the row. Abilities are `Ability::ALL` positions:
`0` read, `1` read-sensitive, `3` write, `6` enter, `7` commit. The branch
allows every one of them and denies write; the row allows read and write. -/
structure Grant where
  subject : Nat
  target : Nat
  allow : Bool
  rights : List Nat

def fixtureGrants : List Grant :=
  [⟨1, 0, true, [0, 1, 3, 6, 7]⟩, ⟨1, 1, true, [0, 3]⟩, ⟨1, 0, false, [3]⟩]

def tallyOn (target : Nat) : Tally :=
  let on := fixtureGrants.filter (·.target == target)
  ⟨(on.filter (·.allow)).flatMap (·.rights), (on.filter (!·.allow)).flatMap (·.rights), []⟩

def fixtureNeeds : List (List Nat) := [[0], [1], [3], [6], [7], [0, 1]]

def separationDecisions : List Bool :=
  fixtureNeeds.map (decide (rowTally (tallyOn 1) (tallyOn 0) ⟨[], [], []⟩))

theorem separation_vector : separationDecisions = [true, false, false, false, false, false] := by decide

end BranchDataSeparation
