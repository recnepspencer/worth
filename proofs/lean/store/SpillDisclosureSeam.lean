/-!
# A field a reader may not see is never opened

A long field's bytes are in a blob, read from the store when the field is
read. Were a read to load them before it asked whether its reader may see
the field, the read's cost, and whether it failed on a damaged blob, would
tell the reader something about a field it was refused.

A read decides each field first and opens a blob only for a field it shows.
`withheld_spill_never_reads_blob` says every blob a read opens belongs to a
field its verdict shows. `s8_twin_world_spilled_noninterference` says two
homes that agree on what a reader may see hand that reader the same fields
and open the same blobs, however the fields it may not see differ: short in
one home and long in the other, or long with its blob missing or damaged.
-/

/- Assumptions & Code-Path Map
System guarantee: `withheld_spill_never_reads_blob` and
`s8_twin_world_spilled_noninterference`.

Assumptions:
  A1 A reader's verdict on a field is decided from its grants and the
     field's policy, never from the field's value: `disclosable`
     (crates/worth-relational/src/view/fields.rs). So twin homes give one
     list of verdicts.
  A2 A stored field is read from its row without its blob: a spilled field
     is the reference `StoredValue`
     (crates/worth-relational/src/rows/spill.rs) holds, and only
     `materialize` there opens the store.
  A3 The store answers for a blob by its identity alone, and a missing or
     damaged blob refuses: `Store`.

Modeled Rust paths:
  - crates/worth-relational/src/view/fields.rs (`disclosable`)
  - crates/worth-relational/src/rows/spill.rs (`materialize`, `withheld`)
  - crates/worth-relational/src/rows/cell.rs (`materialize`, `field`)

Unmodeled Rust paths:
  - How a verdict is reached: the grant walk and its proofs are
    proofs/lean/rebac.
  - Time. A read that opens no blob takes no time that depends on one; the
    time of the reads it does make is the store's.

Conformance: crates/worth-home/tests/suite/spilled_disclosure.rs replays
  `disclosureVector` on twin homes reopened cold, the twin's blob damaged.

Rust witnesses:
  crates/worth-home/tests/suite/spilled_disclosure.rs::a_refused_long_field_is_never_opened_and_its_twin_reads_the_same
-/

namespace SpillDisclosureSeam

/-- What disclosure answers for one field of a row. -/
inductive DisclosureVerdict
  | visible | withheld | sealed
deriving Repr, DecidableEq

/-- A field as its row holds it: the value, or the blob that holds it. -/
inductive StoredValue
  | inline (content : Nat)
  | cold (blob : Nat)
deriving Repr, DecidableEq

abbrev StoredRow := List StoredValue

/-- What the store answers for a blob. A missing or damaged one is none. -/
abbrev Store := Nat → Option Nat

/-- What a reader is handed for one field. -/
inductive Disclosed
  | shown (content : Nat)
  | withheld
  | sealed
deriving Repr, DecidableEq

/-- Reading a field in full: its value, and the blobs opened to get it. -/
def materialize (store : Store) : StoredValue → Option Disclosed × List Nat
  | .inline content => (some (.shown content), [])
  | .cold blob => ((store blob).map .shown, [blob])

/-- One field of a read. The verdict comes first. -/
def readField (store : Store) (verdict : DisclosureVerdict) (field : StoredValue) :
    Option Disclosed × List Nat :=
  match verdict with
  | .visible => materialize store field
  | .withheld => (some .withheld, [])
  | .sealed => (some .sealed, [])

/-- A read's answer, none when a blob it needed would not open, and every
blob it opened. -/
structure Read where
  fields : Option (List Disclosed)
  reads : List Nat
deriving Repr, DecidableEq

def joined : Option Disclosed → Option (List Disclosed) → Option (List Disclosed)
  | some field, some rest => some (field :: rest)
  | _, _ => none

/-- `Selection::read` over a stored row, field by field. -/
def read (store : Store) : List DisclosureVerdict → StoredRow → Read
  | verdict :: verdicts, field :: row =>
    let one := readField store verdict field
    let rest := read store verdicts row
    ⟨joined one.1 rest.fields, one.2 ++ rest.reads⟩
  | _, _ => ⟨some [], []⟩

/-! ## A read opens only what it shows -/

theorem withheld_spill_never_reads_blob (store : Store) :
    ∀ (verdicts : List DisclosureVerdict) (row : StoredRow),
      ∀ blob ∈ (read store verdicts row).reads, (.visible, .cold blob) ∈ verdicts.zip row := by
  intro verdicts
  induction verdicts with
  | nil => intro row blob opened; simp [read] at opened
  | cons verdict verdicts ih =>
    intro row blob opened
    cases row with
    | nil => simp [read] at opened
    | cons field row =>
      simp only [read, List.mem_append] at opened
      rcases opened with here | later
      · cases verdict <;> cases field <;> simp [readField, materialize] at here
        subst here
        exact List.mem_cons_self
      · exact List.mem_cons_of_mem _ (ih row blob later)

/-- A row with no long field among those shown is read without the store. -/
theorem a_read_of_short_fields_opens_nothing (store : Store) (verdicts : List DisclosureVerdict)
    (row : StoredRow) (short : ∀ blob, (.visible, .cold blob) ∉ verdicts.zip row) :
    (read store verdicts row).reads = [] :=
  List.eq_nil_iff_forall_not_mem.mpr fun blob opened =>
    short blob (withheld_spill_never_reads_blob store verdicts row blob opened)

/-! ## Twin homes -/

/-- Two homes a reader cannot tell apart by right: they agree on every field
the reader may see and on the blob behind it, and hold anything at all, over
any store, where it may not. -/
inductive Twin (first second : Store) :
    List DisclosureVerdict → StoredRow → StoredRow → Prop
  | done : Twin first second [] [] []
  | visible {verdicts left right} (field : StoredValue) :
      (∀ blob, field = .cold blob → first blob = second blob) →
      Twin first second verdicts left right →
      Twin first second (.visible :: verdicts) (field :: left) (field :: right)
  | withheld {verdicts left right} (mine theirs : StoredValue) :
      Twin first second verdicts left right →
      Twin first second (.withheld :: verdicts) (mine :: left) (theirs :: right)
  | sealed {verdicts left right} (mine theirs : StoredValue) :
      Twin first second verdicts left right →
      Twin first second (.sealed :: verdicts) (mine :: left) (theirs :: right)

/-- The reader is handed the same fields and the store is asked for the same
blobs in both homes. -/
theorem s8_twin_world_spilled_noninterference {first second : Store}
    {verdicts : List DisclosureVerdict} {left right : StoredRow}
    (twin : Twin first second verdicts left right) :
    read first verdicts left = read second verdicts right := by
  induction twin with
  | done => rfl
  | visible field same _ ih =>
    cases field with
    | inline content => simp only [read, readField, materialize, ih]
    | cold blob => simp only [read, readField, materialize, same blob rfl, ih]
  | withheld mine theirs _ ih => simp only [read, readField, ih]
  | sealed mine theirs _ ih => simp only [read, readField, ih]

/-! ## Conformance -/

/-- Blob 3 is there to be read. Blob 5 is not. -/
def shelf : Store
  | 3 => some 30
  | _ => none

def verdicts : List DisclosureVerdict := [.visible, .withheld, .sealed, .visible]

/-- A home whose withheld field is short. The sealed field is a secret, which
a row always holds in place. -/
def short : StoredRow := [.inline 7, .inline 9, .inline 1, .cold 3]

/-- Its twin, whose withheld field is long and whose blob is gone. -/
def long : StoredRow := [.inline 7, .cold 5, .inline 1, .cold 3]

def code : Disclosed → Nat
  | .shown _ => 1
  | .withheld => 0
  | .sealed => 2

/-- What the reader is handed for each field, how many blobs each home's
read opens, and whether the two reads are the same. -/
def disclosureVector : List Nat := [1, 0, 2, 1, 1, 1, 1]

theorem disclosure_vector :
    (((read shelf verdicts long).fields.getD []).map code ++
      [(read shelf verdicts short).reads.length, (read shelf verdicts long).reads.length,
        if read shelf verdicts short = read shelf verdicts long then 1 else 0]) =
      disclosureVector := by decide

theorem the_twins_are_twins : Twin shelf shelf verdicts short long :=
  .visible _ (fun _ _ => rfl) (.withheld _ _ (.sealed _ _ (.visible _ (fun _ _ => rfl) .done)))

end SpillDisclosureSeam
