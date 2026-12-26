/-
Why what a plugin reads depends only on the rows its grants disclose for
its own purpose: twin homes that differ only elsewhere look the same to it,
and no other purpose ever opens a restricted field it was granted.

Conformance: `splitVector` is the exact split an install makes of each
non-empty entry on a data target, rights `Read`, `ReadSensitive`,
`Reveal` and `Write` as bits 1, 2, 4 and 8: for each entry, in order of
its bits, the rights it binds to the plugin's purpose, then those it
leaves unbound. The worth-jobs suite
(`crates/worth-jobs/tests/suite/formal_vectors.rs`) parses the list from
this file and compares it with the grants a live install holds, and
`split_vector` proves the model produces it.
-/

/- Assumptions & Code-Path Map
System guarantee: a plugin session's view is a function of the rows its
grants disclose for the plugin's purpose alone
(`plugin_view_noninterference`); an entry its manifest only reads from
discloses its rows to no other purpose
(`a_read_only_entry_discloses_only_for_its_purpose`), and no entry, read
or written, opens a restricted field to another purpose
(`a_restricted_field_opens_only_for_its_purpose`).

Assumptions:
  signed_extension_tamper_rejected assumes the publisher signature binds
  exactly the canonical body (environment assumption, no cryptographic
  proof). PluginManifest::sign_pq and verify_pq in crates/worth-jobs/src/plugin/manifest.rs
  cover the same bytes including framed extensions from crates/worth-jobs/src/plugin/codec.rs.
  The omission mutant drops the extension from both transcripts. The
  extension_vector is replayed by the Rust formal_vectors suite.
  A1 A plugin session reads as the plugin's principal for its manifest's
     purpose and nothing else: `PluginHost::open_session`
     (crates/worth-jobs/src/plugin/host.rs) opens it with that purpose, and
     `PluginSession::pin` (crates/worth-jobs/src/plugin/session.rs) is its
     only read. It hands out no governance or raw home (the worth-jobs
     `sealed_surface` compile-fail suite).
  A2 An install splits each entry on a data target in two grants: it
     binds to the plugin's purpose `ReadSensitive` and `Reveal`, and
     `Read` unless the entry writes, and leaves unbound only `Write` and
     the `Read` beside it, since no purpose binds a write; a branch's
     rights open no row and stay unbound: `split` and `grants_of` in
     crates/worth-jobs/src/plugin/provision.rs. A manifest holds no
     branch lifecycle right on a data target (`PluginManifest::new`,
     crates/worth-jobs/src/plugin/manifest.rs). Mutants: a read-only
     entry's `Read` left unbound, the restricted rights left unbound
     beside a write.
  A3 An unbound grant applies to every purpose and a bound one only to
     exactly its purpose: `PurposeId::admits`
     (crates/worth-authz/src/facts/purpose.rs). Mutant: a bound grant
     opens for any purpose (the purpose filter bypassed).
  A4 Rows are disclosed per target and a target nothing discloses reads
     as empty; a restricted field opens with `ReadSensitive` or `Reveal`
     on its target; masking and relationship paths are not modelled.
  Reachability: `plugin_view_is_reachable` reads a catalog bound to the
  plugin's purpose and its own orders, and twin homes that differ in a
  vault read alike while their vaults differ; `splitVector` is the
  production split.

Modeled Rust paths: crates/worth-jobs/src/plugin/host.rs,
  crates/worth-jobs/src/plugin/provision.rs,
  crates/worth-jobs/src/plugin/manifest.rs,
  crates/worth-jobs/src/plugin/session.rs,
  crates/worth-authz/src/facts/purpose.rs.

Unmodeled Rust paths: delegated and group grants, denies, grant windows,
  field masking in worth-query-host; the certification kit's
  `S8PluginNonInterference` check runs the real platform
  (courts/dst-court/tests/suite/plugin_certification.rs).
-/

namespace PluginS8

/-- Whether a grant bound to `bound` applies to a reader acting for `acting`. -/
def admits (bound acting : Option Nat) : Bool :=
  match bound with
  | none => true
  | some purpose => acting == some purpose

/-- The rights an entry on a data target may hold. -/
structure Rights where
  read : Bool
  sensitive : Bool
  reveal : Bool
  write : Bool
  deriving DecidableEq, Repr

def Rights.none : Rights := ⟨false, false, false, false⟩

def Rights.isEmpty (r : Rights) : Bool := !(r.read || r.sensitive || r.reveal || r.write)

/-- One installed grant: its target, its rights, its purpose. -/
structure Grant where
  target : Nat
  rights : Rights
  purpose : Option Nat
  deriving DecidableEq, Repr

/-- One manifest entry: its target, its rights, whether the target is a branch. -/
structure Spec where
  target : Nat
  rights : Rights
  branch : Bool
  deriving DecidableEq, Repr

/-- `split`: the rights an install binds to the plugin's purpose, and those
it leaves unbound. -/
def split (spec : Spec) : Rights × Rights :=
  if spec.branch then (Rights.none, spec.rights)
  else
    let r := spec.rights
    (⟨r.read && !r.write, r.sensitive, r.reveal, false⟩, ⟨r.read && r.write, false, false, r.write⟩)

/-- `grants_of`: the grants an install gives `spec`, the unbound one first. -/
def grantsOf (purpose : Nat) (spec : Spec) : List Grant :=
  let (bound, free) := split spec
  (if free.isEmpty then [] else [⟨spec.target, free, none⟩]) ++
    (if bound.isEmpty then [] else [⟨spec.target, bound, some purpose⟩])

/-- Whether `grants` disclose the rows of `target` to a reader acting for `acting`. -/
def discloses (grants : List Grant) (acting : Option Nat) (target : Nat) : Bool :=
  grants.any fun g => g.target == target && g.rights.read && admits g.purpose acting

/-- Whether `grants` open the restricted fields of `target` to `acting`. -/
def opens (grants : List Grant) (acting : Option Nat) (target : Nat) : Bool :=
  grants.any fun g =>
    g.target == target && (g.rights.sensitive || g.rights.reveal) && admits g.purpose acting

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
    (other : acting ≠ purpose) (readOnly : spec.rights.write = false)
    (rows : spec.branch = false) :
    discloses (grantsOf purpose spec) (some acting) spec.target = false := by
  obtain ⟨target, ⟨r, s, v, w⟩, b⟩ := spec
  simp only at readOnly rows
  subst readOnly rows
  cases r <;> cases s <;> cases v <;>
    simp [discloses, grantsOf, split, Rights.isEmpty, admits, other]

theorem a_restricted_field_opens_only_for_its_purpose (purpose acting : Nat) (spec : Spec)
    (other : acting ≠ purpose) (rows : spec.branch = false) :
    opens (grantsOf purpose spec) (some acting) spec.target = false := by
  obtain ⟨target, ⟨r, s, v, w⟩, b⟩ := spec
  simp only at rows
  subst rows
  cases r <;> cases s <;> cases v <;> cases w <;>
    simp [opens, grantsOf, split, Rights.isEmpty, admits, other]

/-- The ERP plugin's manifest: it reads and writes its orders (9) and only
reads its catalog (10); the vault (11) is no entry's. -/
def erp : List Grant :=
  grantsOf 21 ⟨9, ⟨true, false, false, true⟩, false⟩ ++
    grantsOf 21 ⟨10, ⟨true, false, false, false⟩, false⟩

def vaultHolds (secret : Nat) : Home := fun t => if t == 11 then [secret] else [t]

theorem plugin_view_is_reachable :
    view erp (some 21) [9, 10, 11] (vaultHolds 1) = [[9], [10], []] ∧
    view erp (some 22) [9, 10, 11] (vaultHolds 1) = [[9], [], []] ∧
    view erp (some 21) [9, 10, 11] (vaultHolds 1) = view erp (some 21) [9, 10, 11] (vaultHolds 2) ∧
    vaultHolds 1 11 ≠ vaultHolds 2 11 := by
  decide

/-- Rights as production's conformance bits: `Read` 1, `ReadSensitive` 2,
`Reveal` 4, `Write` 8. -/
def Rights.bits (r : Rights) : UInt8 :=
  (if r.read then 1 else 0) + (if r.sensitive then 2 else 0) + (if r.reveal then 4 else 0) +
    (if r.write then 8 else 0)

def Rights.ofBits (m : Nat) : Rights :=
  ⟨m % 2 == 1, m / 2 % 2 == 1, m / 4 % 2 == 1, m / 8 % 2 == 1⟩

/-- For each non-empty data entry in order of its bits, its bound rights,
then its unbound ones. -/
def splitVector : Array UInt8 :=
  #[1,0, 2,0, 3,0, 4,0, 5,0, 6,0, 7,0, 0,8, 0,9, 2,8, 2,9, 4,8, 4,9, 6,8, 6,9]

theorem split_vector :
    ((List.range 15).flatMap fun i =>
      let (bound, free) := split ⟨0, Rights.ofBits (i + 1), false⟩
      [bound.bits, free.bits]) = splitVector.toList := by
  decide

-- Abstract the two authenticated regions by their exact canonical bytes.
def transcript (body extension : List UInt8) := (body, extension)
def verifies (body signed received : List UInt8) : Bool :=
  decide (transcript body signed = transcript body received)

theorem signed_extension_tamper_rejected (body signed received : List UInt8)
    (changed : signed ≠ received) : verifies body signed received = false := by
  simp [verifies, transcript, changed]

def extensionVector : Array UInt8 := #[1,0]
theorem extension_vector :
    [verifies [7] [42] [42], verifies [7] [42] [43]].map Bool.toUInt8 =
      extensionVector.toList := by decide

end PluginS8
