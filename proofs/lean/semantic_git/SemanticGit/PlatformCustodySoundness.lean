/-!
# What a branch's own custody admits of a merge, a pick and a revert (Inv 20)

proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:33-53 sha256:b99e7b6dbfb03852bb76a34e7cc50c015a6f323135a971c8344de5fe02bbefb7
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:55-72 sha256:6537394acb541dd8730f311fcd1750e070bb067434028930fd8465f4c1c65d42
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:74-92 sha256:a615365738967377121bf002eef76f9f8e43ecca8b3e3b16b02fae690a3cfa25
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/custody.rs:20-67 sha256:3d5558263b8413a7c21c2b0b210beefa597d74fd41fbbbf21687918f2ade1c3c
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/draft.rs:89-95 sha256:8ab891dc1975aa4f394e63bedfd867125ba03094c73a54ba75ba84c9ba951f8e
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:130-172 sha256:d7dd91f37f3bb1c9c649dddc582311ba24b80b521b5e83e9ea71dc29bf5f9c6a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/mod.rs:271-341 sha256:a4534583e2e7b71239930bd7cd8d0c470d0f776213e2ee13fef39b13b8ae5d96

Models the custody gates of `worth_merge_algebra::custody_gate` and how a merge
consults them (`custody.rs`, `draft.rs`, `regions.rs` and `decide` in `mod.rs`): the
program each side runs, ranked so two sides share a rank exactly when they run one
program at one revision; whether the source has an outbound dispatch or inbound
completion in flight, asked only of a caller shown the whole product; and whether a
reverted commit recorded an outbound effect it sent.

* `cross_program_merge_refused_without_transition`
  (`CrossProgramMergeRefusedWithoutTransition`): sides on different programs, or
  different revisions of one, are refused until the source adopts the target's; one
  program at one revision is admitted.
* `unsettled_dispatch_never_carries` (`UnsettledDispatchNeverCarries`): a source with
  an effect in flight lands nothing; settled, it is admitted.
* `external_effect_cannot_rewind`: a revert of a commit that sent an effect is
  refused, and a pick of it is not.
* `custody_refusal_reaches_no_scoped_caller`: the dispatch gate is asked only of a
  caller shown the whole product, so `DiffNonInterference` stands for every scope.
* `skipped_dispatch_gate_carries` (M17): a merge that skips the gate lands a source
  whose effect is in flight.
-/
namespace SemanticGit.PlatformCustodySoundness

/-- Rust `ProgramEpoch`. -/
structure ProgramEpoch where
  rostered : Bool
  rank : Nat
deriving DecidableEq, Repr

/-- Rust `CustodyVerdict`. -/
inductive Verdict where
  | admitted
  | programVersionMismatch
  | externalDispatchUnsettled
  | externalEffectCannotRewind
deriving DecidableEq, Repr

/-- Rust `check_program_epoch`. -/
def checkProgramEpoch (target source : ProgramEpoch) : Verdict :=
  if target.rostered != source.rostered || (target.rostered && target.rank != source.rank) then
    .programVersionMismatch
  else .admitted

/-- Rust `check_outbound_dispatch_settled`. -/
def checkOutboundDispatchSettled (inFlight : Bool) : Verdict :=
  if inFlight then .externalDispatchUnsettled else .admitted

/-- Rust `check_effect_rewind`. -/
def checkEffectRewind (reverting sent : Bool) : Verdict :=
  if reverting && sent then .externalEffectCannotRewind else .admitted

/-- Rust `admit_programs`: the selected program of each side, `none` where the Home
rosters none, ranked by whether the two are one. -/
def admitPrograms {Program : Type} [DecidableEq Program] (target source : Option Program) :
    Verdict :=
  checkProgramEpoch ⟨target.isSome, 0⟩ ⟨source.isSome, if target = source then 0 else 1⟩

/-- `CrossProgramMergeRefusedWithoutTransition`. -/
theorem cross_program_merge_refused_without_transition {Program : Type} [DecidableEq Program]
    (target source : Option Program) :
    admitPrograms target source = .admitted ↔ target = source := by
  unfold admitPrograms checkProgramEpoch
  cases target <;> cases source <;> simp

/-- What one merge of a source does, past the static gates. -/
inductive Landing where
  | refused (cause : Verdict)
  | carried
deriving DecidableEq, Repr

/-- Rust `decide`, as far as custody goes: the program gate, then, for a caller shown
the whole product, the dispatch gate. -/
def merge {Program : Type} [DecidableEq Program] (whole : Bool) (target source : Option Program)
    (inFlight : Bool) : Landing :=
  match admitPrograms target source with
  | .admitted =>
    match whole, checkOutboundDispatchSettled inFlight with
    | true, .admitted | false, _ => .carried
    | true, cause => .refused cause
  | cause => .refused cause

/-- `UnsettledDispatchNeverCarries`. -/
theorem unsettled_dispatch_never_carries {Program : Type} [DecidableEq Program]
    (program : Option Program) :
    merge true program program true = .refused .externalDispatchUnsettled ∧
      merge true program program false = .carried := by
  have same : admitPrograms program program = .admitted :=
    (cross_program_merge_refused_without_transition program program).mpr rfl
  simp [merge, same, checkOutboundDispatchSettled]

/-- A source on another program lands nothing, whatever it has in flight. -/
theorem cross_program_never_carries {Program : Type} [DecidableEq Program]
    {target source : Option Program} (differ : target ≠ source) (whole inFlight : Bool) :
    merge whole target source inFlight ≠ .carried := by
  have refused : admitPrograms target source ≠ .admitted :=
    fun h => differ ((cross_program_merge_refused_without_transition target source).mp h)
  unfold merge
  split
  · contradiction
  · simp

/-- The dispatch gate is asked only of a caller shown the whole product: a scoped
caller's answer is one whatever the source has in flight. -/
theorem custody_refusal_reaches_no_scoped_caller {Program : Type} [DecidableEq Program]
    (target source : Option Program) :
    merge false target source true = merge false target source false := by
  unfold merge
  split <;> rfl

/-- `ExternalEffectCannotRewind`: a revert of a commit that sent an effect is refused,
and a pick of it is not. -/
theorem external_effect_cannot_rewind :
    checkEffectRewind true true = .externalEffectCannotRewind ∧
      checkEffectRewind false true = .admitted ∧
      ∀ reverting, checkEffectRewind reverting false = .admitted := by
  refine ⟨rfl, rfl, fun reverting => ?_⟩
  cases reverting <;> rfl

/-- M17: a merge that skips the dispatch gate carries a source whose effect is in
flight. -/
def skippingGate {Program : Type} [DecidableEq Program] (target source : Option Program)
    (_inFlight : Bool) : Landing :=
  match admitPrograms target source with
  | .admitted => .carried
  | cause => .refused cause

theorem skipped_dispatch_gate_carries :
    skippingGate (some 0) (some 0) true = .carried ∧
      merge true (some 0) (some 0) true ≠ .carried := by
  decide

end SemanticGit.PlatformCustodySoundness
