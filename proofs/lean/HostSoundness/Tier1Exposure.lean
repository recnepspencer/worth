/-!
# Tier-one produced outputs preserve the field-disclosure lattice

Models the registration of a required (tier-one) producer: the policy fold
and its refusal when the program is assembled
(`crates/worth-query-decl/src/program/storage/dependencies.rs`, `fed`), its admission in
`crates/worth-query-settle/src/produce/output.rs` (`SettlementBindings::output`) and
`crates/worth-query-settle/src/produce/admission.rs` (`SettlementBindings::admit`), and the reads it is confined to
(`crates/worth-query-settle/src/produce/reads.rs`, `Evaluation::layout`).
A produced output is an aspect of its subject row, disclosed with it under
the policy folded from every field the producer may read with `stricter`
(`FieldPolicy::fed` in `crates/worth-authz/src/disclosure/derived.rs`,
folding with the Verus kernel `strictest` over `stricter` in
`crates/worth-authz/src/kernel/policy_fold.rs`); a fold
reaching `Secret` refuses the program's declaration (so no home registers
it), and a read of a row not disclosed with the subject refuses the commit.

`tier1_exposure`: whoever observes a produced output observes every field
it was computed from, so a tier-one producer never discloses more than
`worth-authz`'s field disclosure (`FieldPolicy`) would. The counterexamples
`cross_row_read_leaks` and `secret_downgrade_leaks` show both refusals are
load-bearing.
-/

/- Assumptions & Code-Path Map
System guarantee: `tier1_exposure`, `output_observed_implies_inputs`.

Assumptions:
  A1 The output's policy is the `stricter` fold of every field the
     producer's read set may read, from `Open` (`fed`,
     crates/worth-query-decl/src/program/storage.rs, read back by
     `SettlementBindings::output` through `ProgramDecl::produced_policy`;
     `FieldPolicy::fed`, crates/worth-authz/src/disclosure/derived.rs; `strictest`
     and `stricter`, crates/worth-authz/src/kernel/policy_fold.rs). Mutant: the
     fold starts from the strictest-but-one policy it meets (keeps `left`).
  A2 A fold reaching `Secret` refuses the registration: the program's
     declaration refuses (`fed`, crates/worth-query-decl/src/program/storage.rs).
     Mutant: the refusal is dropped (`secret_downgrade_leaks` shows the leak).
  A3 A producer reads only its subject row and rows disclosed with the same
     owner (`Evaluation::layout`,
     crates/worth-query-settle/src/produce/reads.rs, refusing "a row other than its
     subject"). Every viewer of the subject sees those rows too, so the model's
     one subject row stands for its whole co-disclosure class. Mutant: the
     confinement is dropped (`cross_row_read_leaks`).
  A4 Field disclosure is worth-authz's: an open field shows with `Read`, a
     sensitive one also needs `ReadSensitive`, a secret's plaintext needs
     `Reveal` (`FieldPolicy`, crates/worth-authz/src/kernel/field.rs;
     modelled in FieldDisclosureNonInterference.lean of proofs/lean/authz).
  Reachability: `exposure_vector` decides three registrations concretely.

Modeled Rust paths:
  crates/worth-query-decl/src/program/storage.rs: check_storage
  crates/worth-query-decl/src/program/storage/dependencies.rs: fed
  crates/worth-query-settle/src/produce/output.rs: SettlementBindings::output
  crates/worth-query-settle/src/produce/admission.rs: SettlementBindings::admit
  crates/worth-query-settle/src/produce/reads.rs: Evaluation::layout
  crates/worth-authz/src/disclosure/derived.rs: FieldPolicy::fed, FieldPolicy::strictest
  crates/worth-authz/src/kernel/policy_fold.rs: stricter, strictest, feed

Unmodeled Rust paths: tier-two memoized producers (CacheRefinement.lean),
  coupled producer settlement, the spine's derived-read tracking
  (crates/worth-relational/src/derived/), and how a row's visibility is
  decided (PostureSoundness.lean).

Conformance: `crates/worth-query-open/tests/suite/tier_one_producers/disclosure.rs` runs
the three registrations of `exposure_vector` through production
(`a_produced_output_is_disclosed_like_the_fields_it_reads`,
`a_producer_reading_beyond_its_subject_row_never_discloses_what_it_read`,
`a_producer_reading_a_secret_field_never_registers`), and
`crates/worth-query-open/tests/suite/lean_vectors.rs` reads `exposureCases` and
`exposure_vector` from this file and replays each case through those registrations.

Rust witnesses:
  crates/worth-query-open/tests/suite/tier_one_producers/disclosure.rs::a_produced_output_is_disclosed_like_the_fields_it_reads
  crates/worth-query-open/tests/suite/tier_one_producers/disclosure.rs::a_producer_reading_beyond_its_subject_row_never_discloses_what_it_read
  crates/worth-query-open/tests/suite/tier_one_producers/disclosure.rs::a_producer_reading_a_secret_field_never_registers
  crates/worth-query-open/tests/suite/lean_vectors.rs::every_exposure_case_registers_as_exposure_vector_decides
-/

namespace Tier1Exposure

inductive Policy where
  | open
  | sensitive
  | secret
  deriving DecidableEq, Repr

def rank : Policy → Nat
  | .open => 0
  | .sensitive => 1
  | .secret => 2

/-- `stricter` (crates/worth-authz/src/kernel/policy_fold.rs). -/
def stricter (left right : Policy) : Policy :=
  if rank right > rank left then right else left

def outputPolicy (fields : List Policy) : Policy := fields.foldl stricter .open

structure Rights where
  read : Bool
  readSensitive : Bool
  reveal : Bool
  deriving DecidableEq, Repr

/-- Whether a viewer with `r` on a visible row observes a field's value. -/
def observes (r : Rights) : Policy → Bool
  | .open => r.read
  | .sensitive => r.read && r.readSensitive
  | .secret => r.read && r.reveal

/-- One read of a producer: a row and the policy of the field read. -/
structure Read where
  row : Nat
  field : Policy
  deriving DecidableEq, Repr

/-- A registration the host admits: the fold stops short of `Secret`, and
every read is of the subject row. -/
def admitted (subject : Nat) (reads : List Read) : Bool :=
  outputPolicy (reads.map Read.field) != .secret && reads.all (fun rd => rd.row == subject)

/-- What viewer `v` sees: each row's visibility and its rights there. -/
structure Viewer where
  visible : Nat → Bool
  rights : Nat → Rights

/-- Whether `v` observes the output produced on `subject` from `reads`. -/
def observesOutput (v : Viewer) (subject : Nat) (reads : List Read) : Bool :=
  v.visible subject && observes (v.rights subject) (outputPolicy (reads.map Read.field))

theorem rank_stricter (a b : Policy) : rank (stricter a b) = max (rank a) (rank b) := by
  cases a <;> cases b <;> decide

theorem rank_fold (fs : List Policy) (p : Policy) :
    rank (fs.foldl stricter p) = fs.foldl (fun m f => max m (rank f)) (rank p) := by
  induction fs generalizing p with
  | nil => rfl
  | cons f fs ih => simp only [List.foldl_cons, ih, rank_stricter]

theorem foldl_max_ge (fs : List Policy) (m : Nat) :
    m ≤ fs.foldl (fun m f => max m (rank f)) m ∧
    ∀ f ∈ fs, rank f ≤ fs.foldl (fun m f => max m (rank f)) m := by
  induction fs generalizing m with
  | nil => exact ⟨Nat.le_refl _, fun _ h => by cases h⟩
  | cons g fs ih =>
    obtain ⟨le, all⟩ := ih (max m (rank g))
    refine ⟨Nat.le_trans (Nat.le_max_left _ _) le, fun f hf => ?_⟩
    cases hf with
    | head => exact Nat.le_trans (Nat.le_max_right _ _) le
    | tail _ hf => exact all f hf

/-- Every field read ranks no higher than the output's policy. -/
theorem field_below_output (fs : List Policy) : ∀ f ∈ fs, rank f ≤ rank (outputPolicy fs) := by
  intro f hf
  rw [outputPolicy, rank_fold]
  exact (foldl_max_ge fs _).2 f hf

/-- Below `Secret`, observing a policy observes every weaker one. -/
theorem observes_mono (r : Rights) {p q : Policy} (le : rank p ≤ rank q) (ns : q ≠ .secret)
    (h : observes r q = true) : observes r p = true := by
  cases p <;> cases q <;> simp_all [observes, rank]

theorem output_observed_implies_inputs (r : Rights) (fs : List Policy)
    (ns : outputPolicy fs ≠ .secret) (h : observes r (outputPolicy fs) = true) :
    ∀ f ∈ fs, observes r f = true :=
  fun f hf => observes_mono r (field_below_output fs f hf) ns h

/-- **Tier-one exposure.** Whoever observes an admitted producer's output
observes every row and field it read. -/
theorem tier1_exposure (v : Viewer) (subject : Nat) (reads : List Read)
    (adm : admitted subject reads = true) (sees : observesOutput v subject reads = true) :
    ∀ rd ∈ reads, v.visible rd.row = true ∧ observes (v.rights rd.row) rd.field = true := by
  simp only [admitted, Bool.and_eq_true, bne_iff_ne, ne_eq, List.all_eq_true, beq_iff_eq] at adm
  simp only [observesOutput, Bool.and_eq_true] at sees
  intro rd hrd
  have row := adm.2 rd hrd
  rw [row]
  exact ⟨sees.1, output_observed_implies_inputs _ _ adm.1 sees.2 rd.field
    (List.mem_map_of_mem hrd)⟩

/-! ## Counterexamples: both refusals are load-bearing -/

/-- A viewer who sees row 1 with every right, and not row 2. -/
def oneRow : Viewer := ⟨fun r => r == 1, fun _ => ⟨true, true, true⟩⟩

/-- Without the subject-row confinement, a producer on row 1 reading row 2
hands its viewer what row 2 hides. -/
theorem cross_row_read_leaks :
    outputPolicy (([⟨2, .open⟩] : List Read).map Read.field) ≠ Policy.secret ∧
    admitted 1 [⟨2, .open⟩] = false ∧
    observesOutput oneRow 1 [⟨2, .open⟩] = true ∧ oneRow.visible 2 = false := by
  decide

def sensitiveReader : Rights := ⟨true, true, false⟩

/-- Downgrading a `Secret` read to `Sensitive` (dropping the refusal)
discloses to a reader without `Reveal` an output computed from the secret. -/
theorem secret_downgrade_leaks :
    admitted 1 [⟨1, .secret⟩] = false ∧
    observes sensitiveReader .sensitive = true ∧ observes sensitiveReader .secret = false := by
  decide

/-- The three registrations
`crates/worth-query-open/tests/suite/tier_one_producers/disclosure.rs` runs: reading a
sensitive field of the subject (admitted, output sensitive), reading another row
(refused), reading a secret field (refused). Each entry is `(admitted, rank of the
output policy)`. -/
def exposureCases : List (Nat × List Read) :=
  [(1, [⟨1, .open⟩, ⟨1, .sensitive⟩]), (1, [⟨1, .open⟩, ⟨2, .open⟩]), (1, [⟨1, .open⟩, ⟨1, .secret⟩])]

def decideExposure (c : Nat × List Read) : Bool × Nat :=
  (admitted c.1 c.2, rank (outputPolicy (c.2.map Read.field)))

theorem exposure_vector :
    exposureCases.map decideExposure = [(true, 1), (false, 0), (false, 2)] := by decide

end Tier1Exposure
