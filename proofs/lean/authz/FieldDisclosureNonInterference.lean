/-!
# Field disclosure non-interference

Models `crates/worth-authz/src/disclosure` (`FieldPolicy`, `RowDisclosure`,
`DisclosedRow::project`) and the post-disclosure operations of
`crates/worth-authz/src/disclosed` (filter, order, keyset page, aggregates,
ranking statistics, release fence).

The hypothesis is about *domain inputs*, not outputs: two worlds correspond
when their visible rows agree on identity, rights and the fields those rights
disclose, while hidden rows may be inserted anywhere with arbitrary values and
visible rows may differ in every withheld field. Under that hypothesis the
audience's view is identical, so every operation computed from the view is
identical, and a commit touching only hidden inputs wakes no one.

Mutant check (`mutants.py`): making `discloseField` show a sensitive field
without `readSensitive`, or `disclose` keep a row without `read`, breaks
`field_noninterference` / `view_noninterference`; releasing a secret without
`reveal` breaks `revealable_requires_read_and_reveal`; letting a withheld
optional field tell set from unset breaks `optional_withheld_hides_presence`;
yielding an optional secret without `reveal` breaks
`optional_secret_requires_reveal` and `optional_vector`; disclosing a
capability field with `readSensitive` instead of its domain ability breaks
`field_noninterference`, `capability_requires_its_ability` and
`capability_vector`.

`crates/worth-authz/tests/suite/lean_conformance.rs` runs the fixtures below
through production and compares with `pageOrderVector`, `aggregateVector`,
`optionalVector` and `capabilityVector`.
-/

/- Assumptions & Code-Path Map
System guarantee: an audience's disclosed view, and every operation computed
from it (filter, order, keyset page, aggregates, ranking statistics, release
fence, optional fields), is identical across worlds that differ only in rows
or fields the audience cannot see; a commit touching only hidden inputs wakes
no one (`view_noninterference`, `operations_noninterference`,
`hidden_commit_does_not_wake`, `optional_noninterference`).

Assumptions:
  A1 A row is disclosed only with `read`, a sensitive field only with
     `readSensitive`, a capability field only with its domain ability
     (`Ability::Custom`), a secret only with `reveal`: `FieldPolicy`
     (crates/worth-authz/src/disclosure/shape.rs), `RowDisclosure`
     (crates/worth-authz/src/disclosure/decision.rs), `DisclosedRow::project`
     (crates/worth-authz/src/disclosure/row.rs,
     crates/worth-authz/src/disclosure/engine.rs). Killed by `mutants.py`.
  A2 Post-disclosure operations read only the disclosed view: the
     operations of crates/worth-authz/src/disclosed/
     (crates/worth-authz/src/disclosed/filter.rs,
     crates/worth-authz/src/disclosed/order.rs,
     crates/worth-authz/src/disclosed/page.rs,
     crates/worth-authz/src/disclosed/aggregate.rs,
     crates/worth-authz/src/disclosed/fence.rs) and ranking/ take a `DisclosedRow`.
     Rows tied on every key are placed by entity, never by the scope that discloses
     them (`SortKey`), so the model's rows need no scope; the conformance run
     stands each fixture row in a scope of its own.
  A3 Rights per row are an input here; how they were decided is
     RebacReachability.lean / RebacEarlyExit.lean and Rebac.qnt.
  Reachability: the fixtures `optional_vector`, `page_order_vector` and
  `aggregate_vector` (pinned in theorems.json) exercise each path concretely,
  and `observed_change_wakes` shows a visible change does wake.

Modeled Rust paths:
  crates/worth-authz/src/disclosure/shape.rs,
  crates/worth-authz/src/disclosure/decision.rs,
  crates/worth-authz/src/disclosure/row.rs,
  crates/worth-authz/src/disclosure/engine.rs,
  crates/worth-authz/src/disclosure/mask.rs,
  crates/worth-authz/src/disclosure/optional.rs;
  crates/worth-authz/src/disclosed/filter.rs,
  crates/worth-authz/src/disclosed/order.rs,
  crates/worth-authz/src/disclosed/page.rs,
  crates/worth-authz/src/disclosed/aggregate.rs,
  crates/worth-authz/src/disclosed/fence.rs;
  crates/worth-authz/src/ranking/score.rs.

Unmodeled Rust paths: deciding the rights themselves (rebac/**), expression
  evaluation inside filters (worth-expr), the relational read paths that call
  disclosure (crates/worth-relational/src/view/**, covered for indexed reads
  by composition/indexed_disclosure), timing and allocation side channels.

Rust witnesses:
  crates/worth-authz/tests/suite/lean_conformance.rs::production_aggregates_match_the_lean_aggregate_vector
  crates/worth-authz/tests/suite/lean_conformance.rs::production_capability_fields_match_the_lean_capability_vector
  crates/worth-authz/tests/suite/lean_conformance.rs::production_optional_fields_match_the_lean_optional_vector
  crates/worth-authz/tests/suite/lean_conformance.rs::production_pages_match_the_lean_page_order_vector
-/

namespace FieldDisclosureNonInterference

inductive Policy where
  | open
  | sensitive
  /-- Gated by the domain ability in `slot`: disclosed only to an audience
  holding it, never to read-sensitive alone. -/
  | capability (slot : Nat)
  | secret
  deriving DecidableEq, Repr

/-- The abilities disclosure reads, already resolved for one row and audience. -/
structure Rights where
  read : Bool
  readSensitive : Bool
  reveal : Bool
  /-- The domain-ability slots held. -/
  caps : List Nat
  deriving DecidableEq, Repr

/-- A stored row: identity, the audience's rights over it, field values. A
secret field's value stands for its sealed envelope. -/
structure Row where
  id : Nat
  rights : Rights
  values : List Nat
  deriving DecidableEq, Repr

inductive Field where
  | value (v : Nat)
  | withheld
  | redacted (summary : Nat)
  | revealable (envelope : Nat)
  deriving DecidableEq, Repr

section
-- The public summary of a sealed envelope.
variable (summary : Nat → Nat)

/-- `field_bits(..).disclosed` on a visible row: the influence bit. -/
def influences (r : Rights) : Policy → Bool
  | .open => true
  | .sensitive => r.readSensitive
  | .capability c => r.caps.contains c
  | .secret => true

def discloseField (r : Rights) : Policy → Nat → Field
  | .open, v => .value v
  | .sensitive, v => if r.readSensitive then .value v else .withheld
  | .capability c, v => if r.caps.contains c then .value v else .withheld
  | .secret, v => if r.reveal then .revealable v else .redacted (summary v)

structure Disclosed where
  id : Nat
  fields : List Field
  deriving DecidableEq, Repr

/-- `DisclosedRow::project`: a hidden row discloses nothing. -/
def disclose (schema : List Policy) (row : Row) : Option Disclosed :=
  if row.rights.read then
    some ⟨row.id, schema.mapIdx fun i p => discloseField summary row.rights p (row.values.getD i 0)⟩
  else none

def view (schema : List Policy) (rows : List Row) : List Disclosed :=
  rows.filterMap (disclose summary schema)

/-- Two copies of one visible row the audience cannot tell apart: same
identity and rights, same value in every field the rights disclose. -/
def RowAgree (schema : List Policy) (r₁ r₂ : Row) : Prop :=
  r₁.id = r₂.id ∧ r₁.rights = r₂.rights ∧ r₁.rights.read = true ∧
    ∀ i p, schema[i]? = some p → influences r₁.rights p = true →
      r₁.values.getD i 0 = r₂.values.getD i 0

/-- Corresponding worlds: visible rows agree pairwise in order; hidden rows
appear on either side with any values. -/
inductive Corresponds (schema : List Policy) : List Row → List Row → Prop
  | nil : Corresponds schema [] []
  | both {r₁ r₂ rs₁ rs₂} :
      RowAgree schema r₁ r₂ → Corresponds schema rs₁ rs₂ →
      Corresponds schema (r₁ :: rs₁) (r₂ :: rs₂)
  | hiddenLeft {r rs₁ rs₂} :
      r.rights.read = false → Corresponds schema rs₁ rs₂ → Corresponds schema (r :: rs₁) rs₂
  | hiddenRight {r rs₁ rs₂} :
      r.rights.read = false → Corresponds schema rs₁ rs₂ → Corresponds schema rs₁ (r :: rs₂)

theorem field_noninterference {r : Rights} {p : Policy} {v₁ v₂ : Nat}
    (agree : influences r p = true → v₁ = v₂) :
    discloseField summary r p v₁ = discloseField summary r p v₂ := by
  cases p with
  | «open» => simp [discloseField, agree rfl]
  | sensitive =>
    by_cases h : r.readSensitive = true
    · simp [discloseField, agree (by simp [influences, h])]
    · simp [discloseField, h]
  | capability c =>
    by_cases h : c ∈ r.caps
    · simp [discloseField, agree (by simpa [influences] using h)]
    · simp [discloseField, h]
  | secret => simp [discloseField, agree rfl]

theorem row_noninterference {schema : List Policy} {r₁ r₂ : Row}
    (agree : RowAgree schema r₁ r₂) : disclose summary schema r₁ = disclose summary schema r₂ := by
  obtain ⟨id₁, rights, values₁⟩ := r₁
  obtain ⟨id₂, rights₂, values₂⟩ := r₂
  obtain ⟨same_id, same_rights, read, fields⟩ := agree
  simp only at same_id same_rights read fields
  subst same_id same_rights
  simp only [disclose, read, ite_true, Option.some.injEq, Disclosed.mk.injEq, true_and]
  apply List.ext_getElem (by simp)
  intro i h₁ _
  simp only [List.getElem_mapIdx]
  have bound : i < schema.length := by simpa using h₁
  exact field_noninterference summary
    (fields i schema[i] (List.getElem?_eq_getElem bound))

theorem view_noninterference {schema : List Policy} {rows₁ rows₂ : List Row}
    (corr : Corresponds schema rows₁ rows₂) :
    view summary schema rows₁ = view summary schema rows₂ := by
  induction corr with
  | nil => rfl
  | both agree _ ih =>
    simp only [view, List.filterMap_cons] at ih ⊢
    rw [row_noninterference summary agree, ih]
  | hiddenLeft hidden _ ih =>
    simp only [view, List.filterMap_cons, disclose, hidden] at ih ⊢
    exact ih
  | hiddenRight hidden _ ih =>
    simp only [view, List.filterMap_cons, disclose, hidden] at ih ⊢
    exact ih

theorem revealable_field {r : Rights} {p : Policy} {v e : Nat}
    (hit : discloseField summary r p v = .revealable e) : r.reveal = true := by
  cases p with
  | capability c => by_cases h : c ∈ r.caps <;> simp_all [discloseField]
  | _ => cases hr : r.reveal <;> cases hs : r.readSensitive <;> simp_all [discloseField]

/-- A capability field is disclosed only to an audience holding its domain
ability; read-sensitive alone never discloses it. -/
theorem capability_requires_its_ability {r : Rights} {c v : Nat} {f : Field}
    (shown : discloseField summary r (.capability c) v = f) (notWithheld : f ≠ .withheld) :
    c ∈ r.caps := by
  by_cases h : c ∈ r.caps
  · exact h
  · simp only [discloseField, List.contains_iff_mem, h, ite_false] at shown
    exact absurd shown.symm notWithheld

/-- Dual ability: a secret field is released for revealing only on a row the
audience may read *and* only when it holds `reveal`. -/
theorem revealable_requires_read_and_reveal {schema : List Policy} {row : Row} {d : Disclosed}
    {e : Nat} (disclosed : disclose summary schema row = some d) (mem : Field.revealable e ∈ d.fields) :
    row.rights.read = true ∧ row.rights.reveal = true := by
  unfold disclose at disclosed
  by_cases read : row.rights.read = true
  · simp only [read, ite_true, Option.some.injEq] at disclosed
    subst disclosed
    obtain ⟨i, bound, hit⟩ := List.getElem_of_mem mem
    simp only [List.getElem_mapIdx] at hit
    exact ⟨read, revealable_field summary hit⟩
  · simp [read] at disclosed

/-! ## Non-vacuity: the hypothesis admits differing worlds -/

theorem corresponds_refl_visible (schema : List Policy) :
    ∀ rows : List Row, (∀ r ∈ rows, r.rights.read = true) → Corresponds schema rows rows
  | [], _ => .nil
  | r :: rs, all =>
    .both ⟨rfl, rfl, all r (by simp), fun _ _ _ _ => rfl⟩
      (corresponds_refl_visible schema rs fun x mem => all x (by simp [mem]))

/-- Appending any hidden rows to one world keeps it corresponding. -/
theorem hidden_suffix {schema : List Policy} {rows₁ rows₂ : List Row}
    (corr : Corresponds schema rows₁ rows₂) :
    ∀ hidden : List Row, (∀ r ∈ hidden, r.rights.read = false) →
      Corresponds schema rows₁ (rows₂ ++ hidden) := by
  induction corr with
  | nil =>
    intro hidden all
    induction hidden with
    | nil => exact .nil
    | cons r rs ih =>
      exact .hiddenRight (all r (by simp)) (ih fun x mem => all x (by simp [mem]))
  | both agree _ ih => exact fun hidden all => .both agree (ih hidden all)
  | hiddenLeft h _ ih => exact fun hidden all => .hiddenLeft h (ih hidden all)
  | hiddenRight h _ ih => exact fun hidden all => .hiddenRight h (ih hidden all)

/-! ## Post-disclosure operations -/

/-- The disclosed value of `field`, if the row discloses a plain value. -/
def valueOf (row : Disclosed) (field : Nat) : Option Nat :=
  match row.fields[field]? with
  | some (.value v) => some v
  | _ => none

/-- `RowFilter`: `field > bound`; an undisclosed field never matches. -/
def filterAbove (field bound : Nat) (rows : List Disclosed) : List Disclosed :=
  rows.filter fun row => (valueOf row field).any (· > bound)

/-- Descending by `field`, ties by row identity, as `RowOrder` with one key. -/
def before (field : Nat) (a b : Disclosed) : Bool :=
  let ka := (valueOf a field).getD 0
  let kb := (valueOf b field).getD 0
  ka > kb || (ka == kb && a.id < b.id)

def insertSorted (field : Nat) (x : Disclosed) : List Disclosed → List Disclosed
  | [] => [x]
  | y :: ys => if before field x y then x :: y :: ys else y :: insertSorted field x ys

def sortDesc (field : Nat) (rows : List Disclosed) : List Disclosed :=
  rows.foldr (insertSorted field) []

/-- Keyset page: rows strictly after the cursor row, then `limit` of them. -/
def page (field limit : Nat) (after : Option Disclosed) (rows : List Disclosed) :
    List Disclosed :=
  let sorted := sortDesc field rows
  let rest := match after with
    | none => sorted
    | some cursor => sorted.filter fun row => before field cursor row
  rest.take limit

def countRows (rows : List Disclosed) : Nat := rows.length

def countDisclosed (field : Nat) (rows : List Disclosed) : Nat :=
  (rows.filter fun row => (valueOf row field).isSome).length

def sumField (field : Nat) (rows : List Disclosed) : Nat :=
  (rows.map fun row => (valueOf row field).getD 0).sum

/-- The collection statistics BM25 scores with: documents disclosing the text
field and their total length. Computed over the view, never a hidden row. -/
def corpusStats (field : Nat) (rows : List Disclosed) : Nat × Nat :=
  (countDisclosed field rows, sumField field rows)

/-- `ReleaseFence::wakes`: whether the audience's observation changed. -/
def wakes (schema : List Policy) (before after : List Row) : Bool :=
  view summary schema before != view summary schema after

theorem operations_noninterference {schema : List Policy} {rows₁ rows₂ : List Row}
    (corr : Corresponds schema rows₁ rows₂) (field bound limit : Nat)
    (after : Option Disclosed) :
    let v₁ := filterAbove field bound (view summary schema rows₁)
    let v₂ := filterAbove field bound (view summary schema rows₂)
    page field limit after v₁ = page field limit after v₂ ∧
      countRows v₁ = countRows v₂ ∧ sumField field v₁ = sumField field v₂ ∧
      countDisclosed field v₁ = countDisclosed field v₂ ∧
      corpusStats field (view summary schema rows₁) =
        corpusStats field (view summary schema rows₂) := by
  simp only [view_noninterference summary corr, and_self]

/-- A commit changing only inputs the audience cannot observe wakes no one. -/
theorem hidden_commit_does_not_wake {schema : List Policy} {before after : List Row}
    (corr : Corresponds schema before after) : wakes summary schema before after = false := by
  simp [wakes, view_noninterference summary corr]

end

/-! ## Optional fields: present, absent or withheld

Models `DisclosedOptional` and `RowDisclosure::optional`: a field the audience
may observe discloses whether it is set; one it may not observe is withheld,
set or not, so presence never leaks through a withheld field. -/

inductive OptField where
  | present (v : Nat)
  | absent
  | withheld
  deriving DecidableEq, Repr

/-- Whether `RowDisclosure::optional` lets a visible row's field through: a
disclosed field, except a secret the audience may not reveal, which it sees
only as a summary and so must not observe raw, set or unset. -/
def observesOptional (r : Rights) : Policy → Bool
  | .secret => r.reveal
  | p => influences r p

/-- `RowDisclosure::optional`: withheld on a hidden row, an undisclosed
field, or a secret the audience may not reveal. -/
def discloseOptional (r : Rights) (p : Policy) (o : Option Nat) : OptField :=
  if r.read && observesOptional r p then
    match o with
    | some v => .present v
    | none => .absent
  else .withheld

/-- Withheld exactly when the row is hidden or the field undisclosed. -/
theorem optional_withheld_iff {r : Rights} {p : Policy} {o : Option Nat} :
    discloseOptional r p o = .withheld ↔ (r.read && observesOptional r p) = false := by
  cases h : (r.read && observesOptional r p) <;> cases o <;> simp [discloseOptional, h]

/-- A withheld field does not depend on what it holds: set, unset, any value. -/
theorem optional_withheld_hides_presence {r : Rights} {p : Policy}
    (hidden : (r.read && observesOptional r p) = false) (o₁ o₂ : Option Nat) :
    discloseOptional r p o₁ = discloseOptional r p o₂ := by
  simp [discloseOptional, hidden]

/-- Non-interference: options that agree wherever the audience may look
disclose alike. -/
theorem optional_noninterference {r : Rights} {p : Policy} {o₁ o₂ : Option Nat}
    (agree : (r.read && observesOptional r p) = true → o₁ = o₂) :
    discloseOptional r p o₁ = discloseOptional r p o₂ := by
  cases h : (r.read && observesOptional r p)
  · exact optional_withheld_hides_presence h o₁ o₂
  · rw [agree h]

/-- A secret the audience may not reveal is withheld, set or unset, read or not. -/
theorem optional_secret_requires_reveal {r : Rights} (o : Option Nat)
    (sealed : r.reveal = false) : discloseOptional r .secret o = .withheld := by
  simp [discloseOptional, observesOptional, sealed]

/-- `0` withheld, `1` absent, `2 + v` present `v`. -/
def encodeOptional : OptField → Nat
  | .withheld => 0
  | .absent => 1
  | .present v => 2 + v

/-- One case per row: read, readSensitive, reveal, policy (`0` open, `1`
sensitive, `2` secret), whether the field is set, and its value. -/
def optionalCases : List (Nat × Nat × Nat × Nat × Nat × Nat) :=
  [(1, 0, 0, 0, 1, 4), (1, 0, 0, 0, 0, 4), (1, 0, 0, 1, 1, 4), (1, 0, 0, 1, 0, 4),
   (1, 1, 0, 1, 1, 9), (1, 1, 0, 1, 0, 9), (0, 0, 0, 0, 1, 4), (0, 1, 0, 1, 0, 4),
   (1, 0, 0, 2, 1, 4), (1, 0, 0, 2, 0, 4), (1, 1, 0, 2, 1, 4), (1, 0, 1, 2, 1, 4),
   (1, 0, 1, 2, 0, 4), (0, 0, 1, 2, 1, 4)]

def decideOptionalCase (c : Nat × Nat × Nat × Nat × Nat × Nat) : Nat :=
  let (read, sensitive, reveal, policy, set, value) := c
  let rights : Rights := ⟨read == 1, sensitive == 1, reveal == 1, []⟩
  let p : Policy := if policy == 2 then .secret else if policy == 1 then .sensitive else .open
  encodeOptional (discloseOptional rights p (if set == 1 then some value else none))

def optionalVector : Array Nat := #[6, 1, 0, 0, 11, 1, 0, 0, 0, 0, 0, 6, 1, 0]

theorem optional_vector : optionalCases.map decideOptionalCase = optionalVector.toList := by
  decide

/-- One case per row of a field gated by domain ability `0`: read,
readSensitive, whether the ability is held, whether the field is set, and
its value. -/
def capabilityCases : List (Nat × Nat × Nat × Nat × Nat) :=
  [(1, 1, 0, 1, 4), (1, 0, 1, 1, 4), (1, 0, 1, 0, 4), (0, 0, 1, 1, 4), (1, 1, 1, 1, 9),
   (1, 0, 0, 0, 4)]

def decideCapabilityCase (c : Nat × Nat × Nat × Nat × Nat) : Nat :=
  let (read, sensitive, held, set, value) := c
  let rights : Rights := ⟨read == 1, sensitive == 1, false, if held == 1 then [0] else []⟩
  encodeOptional (discloseOptional rights (.capability 0) (if set == 1 then some value else none))

def capabilityVector : Array Nat := #[0, 6, 1, 0, 11, 0]

theorem capability_vector :
    capabilityCases.map decideCapabilityCase = capabilityVector.toList := by
  decide

/-- Non-vacuity: a disclosed optional field does tell set from unset. -/
theorem disclosed_optional_tells_presence :
    discloseOptional ⟨true, true, false, []⟩ .sensitive (some 1) ≠
      discloseOptional ⟨true, true, false, []⟩ .sensitive none := by
  decide

/-! ## Concrete fixture -/

/-- Field 0 kind (open), field 1 amount (open), field 2 salary (sensitive). -/
def fixtureSchema : List Policy := [.open, .open, .sensitive]

def readOnly : Rights := ⟨true, false, false, []⟩
def readAll : Rights := ⟨true, true, false, []⟩
def hidden : Rights := ⟨false, false, false, []⟩

def fixtureRows : List Row :=
  [⟨0, readOnly, [1, 5, 100]⟩, ⟨1, readOnly, [2, 30, 7]⟩, ⟨2, hidden, [3, 50, 9]⟩,
   ⟨3, readOnly, [1, 20, 4]⟩, ⟨4, readAll, [2, 20, 8]⟩, ⟨5, readOnly, [3, 12, 3]⟩]

def fixtureSummary : Nat → Nat := id

def fixtureView : List Disclosed :=
  filterAbove 1 10 (view fixtureSummary fixtureSchema fixtureRows)

/-- Row identities of the first page of two, then of the page after it. -/
def fixturePages : List Nat :=
  let first := page 1 2 none fixtureView
  let second := page 1 2 first.getLast? fixtureView
  (first ++ second).map (·.id)

def pageOrderVector : Array Nat := #[1, 3, 4, 5]

/-- Count, sum of amount, count of disclosed salaries, over the filtered view. -/
def aggregateVector : Array Nat := #[4, 82, 1]

theorem page_order_vector : fixturePages = pageOrderVector.toList := by decide

theorem aggregate_vector :
    [countRows fixtureView, sumField 1 fixtureView, countDisclosed 2 fixtureView] =
      aggregateVector.toList := by decide

/-- Hidden row 2 holds a larger amount and any salary; changing it is invisible. -/
theorem hidden_row_change_is_invisible :
    wakes fixtureSummary fixtureSchema fixtureRows
      (fixtureRows.set 2 ⟨2, hidden, [9, 999, 999]⟩) = false := by decide

/-- A withheld salary changing is invisible too. -/
theorem withheld_field_change_is_invisible :
    wakes fixtureSummary fixtureSchema fixtureRows
      (fixtureRows.set 1 ⟨1, readOnly, [2, 30, 70000]⟩) = false := by decide

/-- But an observed amount changing wakes the audience: the model is not vacuous. -/
theorem observed_change_wakes :
    wakes fixtureSummary fixtureSchema fixtureRows
      (fixtureRows.set 1 ⟨1, readOnly, [2, 31, 7]⟩) = true := by decide

end FieldDisclosureNonInterference
