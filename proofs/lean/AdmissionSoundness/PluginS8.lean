/-
Why what a plugin reads depends only on the rows its grants disclose for
its own purpose: twin homes that differ only elsewhere look the same to it.
-/

/- Assumptions & Code-Path Map
System guarantee: a plugin session's view is a function of the rows its
grants disclose for the plugin's purpose alone
(`plugin_view_noninterference`), and an entry its manifest only reads
from is installed bound to that purpose, so it discloses nothing to any
other (`a_read_only_entry_discloses_only_for_its_purpose`).

Assumptions:
  A1 A plugin session reads as the plugin's principal for its manifest's
     purpose and nothing else: `PluginHost::open_session`
     (crates/worth-jobs/src/plugin/host.rs) opens it with that purpose, and
     `PluginSession::pin` (crates/worth-jobs/src/plugin/session.rs) is its
     only read. It hands out no governance or raw home (the worth-jobs
     `sealed_surface` compile-fail suite).
  A2 An install binds every entry that discloses rows and writes none to
     the plugin's purpose, and leaves a branch's lifecycle rights and a
     write unbound, since no purpose binds a write: `grants_of` and
     `DISCLOSES` in crates/worth-jobs/src/plugin/host.rs. Mutant: the
     binding dropped.
  A3 An unbound grant applies to every purpose and a bound one only to
     exactly its purpose: `PurposeId::admits`
     (crates/worth-authz/src/facts/purpose.rs). Mutant: a bound grant
     opens for any purpose (the purpose filter bypassed).
  A4 Rows are disclosed per target and a target nothing discloses reads
     as empty; field redaction and relationship paths are not modelled.
  Reachability: `plugin_view_is_reachable` reads a catalog bound to the
  plugin's purpose and its own orders, and twin homes that differ in a
  vault read alike while their vaults differ.

Modeled Rust paths: crates/worth-jobs/src/plugin/host.rs,
  crates/worth-jobs/src/plugin/session.rs,
  crates/worth-authz/src/facts/purpose.rs.

Unmodeled Rust paths: delegated and group grants, denies, grant windows,
  field-level disclosure in worth-query-host; the certification kit's
  `S8PluginNonInterference` check runs the real platform
  (courts/dst-court/tests/suite/plugin_certification.rs).
-/

namespace PluginS8

/-- Whether a grant bound to `bound` applies to a reader acting for `acting`. -/
def admits (bound acting : Option Nat) : Bool :=
  match bound with
  | none => true
  | some purpose => acting == some purpose

/-- One installed grant: its target, whether it reads rows, its purpose. -/
structure Grant where
  target : Nat
  reads : Bool
  purpose : Option Nat
  deriving DecidableEq, Repr

/-- One manifest entry. -/
structure Spec where
  target : Nat
  reads : Bool
  writes : Bool
  branch : Bool
  deriving DecidableEq, Repr

/-- The grant an install gives `spec`: one that discloses rows and writes
none is bound to the plugin's purpose. -/
def grantOf (purpose : Nat) (spec : Spec) : Grant :=
  { target := spec.target, reads := spec.reads,
    purpose := if !spec.branch && spec.reads && !spec.writes then some purpose else none }

/-- Whether `grants` disclose the rows of `target` to a reader acting for `acting`. -/
def discloses (grants : List Grant) (acting : Option Nat) (target : Nat) : Bool :=
  grants.any fun g => g.target == target && g.reads && admits g.purpose acting

/-- A home: the rows under each target. -/
abbrev Home := Nat → List Nat

/-- What a session acting for `acting` reads over `targets`. -/
def view (grants : List Grant) (acting : Option Nat) (targets : List Nat) (home : Home) :
    List (List Nat) :=
  targets.map fun t => if discloses grants acting t then home t else []

theorem plugin_view_noninterference (grants : List Grant) (acting : Option Nat)
    (targets : List Nat) (first second : Home)
    (agree : ∀ t, discloses grants acting t = true → first t = second t) :
    view grants acting targets first = view grants acting targets second := by
  induction targets with
  | nil => rfl
  | cons t rest ih =>
    simp only [view, List.map_cons] at ih ⊢
    rw [ih]
    by_cases h : discloses grants acting t = true
    · simp [h, agree t h]
    · simp [h]

theorem a_read_only_entry_discloses_only_for_its_purpose (purpose acting : Nat) (spec : Spec)
    (other : acting ≠ purpose) (readOnly : spec.writes = false) (rows : spec.branch = false) :
    discloses [grantOf purpose spec] (some acting) spec.target = false := by
  simp only [discloses, grantOf, readOnly, rows, List.any_cons, List.any_nil, Bool.or_false]
  cases spec.reads <;> simp [admits, other]

/-- The ERP plugin's manifest: it reads and writes its orders (9) and only
reads its catalog (10); the vault (11) is no entry's. -/
def erp : List Grant :=
  [grantOf 21 ⟨9, true, true, false⟩, grantOf 21 ⟨10, true, false, false⟩]

def vaultHolds (secret : Nat) : Home := fun t => if t == 11 then [secret] else [t]

theorem plugin_view_is_reachable :
    view erp (some 21) [9, 10, 11] (vaultHolds 1) = [[9], [10], []] ∧
    view erp (some 22) [9, 10, 11] (vaultHolds 1) = [[9], [], []] ∧
    view erp (some 21) [9, 10, 11] (vaultHolds 1) = view erp (some 21) [9, 10, 11] (vaultHolds 2) ∧
    vaultHolds 1 11 ≠ vaultHolds 2 11 := by
  decide

end PluginS8
