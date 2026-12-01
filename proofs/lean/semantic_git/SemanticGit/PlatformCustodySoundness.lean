/-!
# What a branch's own custody admits of a merge, a pick and a revert (Inv 20)

proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:33-53 sha256:b99e7b6dbfb03852bb76a34e7cc50c015a6f323135a971c8344de5fe02bbefb7
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:55-72 sha256:f82bbf8a1e271d7aba4939a699a027f265f52ac92ea8b8d16b7d5828856e07ca
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:74-92 sha256:a615365738967377121bf002eef76f9f8e43ecca8b3e3b16b02fae690a3cfa25
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/custody.rs:20-68 sha256:ee5380a40f9e8259b14a05ba70404b73bc0dc269fa1d6dd94125f28139210533
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/draft.rs:92-98 sha256:8ab891dc1975aa4f394e63bedfd867125ba03094c73a54ba75ba84c9ba951f8e
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:133-169 sha256:53ef07a2a0b00d24138b26521aa297a49489f9a1aed9bdc57f959323a1aece9c
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/mod.rs:273-344 sha256:0512dccd47a2a486c35767b6603752e8b0a1e294c7647216553eda4841fbbde8

Models the custody gates of `worth_merge_algebra::custody_gate` and how a merge
consults them (`custody.rs`, `draft.rs`, `regions.rs` and `decide` in `mod.rs`): the
program each side runs, ranked so two sides share a rank exactly when they run one
program at one revision; whether the source has an inbound-capable dispatch
awaiting its completion, asked only of a caller shown the whole product; and whether a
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
  | obligationUnsettled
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

/-- Rust `check_obligation_participant`. -/
def checkObligationParticipant (targetOpen sourceOpen : Bool) : Verdict :=
  if targetOpen || sourceOpen then .obligationUnsettled else .admitted

theorem ObligationNeverSilentlyDropped (targetOpen sourceOpen : Bool) :
    checkObligationParticipant targetOpen sourceOpen = .admitted ↔
      targetOpen = false ∧ sourceOpen = false := by
  cases targetOpen <;> cases sourceOpen <;> decide

def previewAdmitted (whole targetOpen sourceOpen : Bool) : Verdict :=
  if whole then checkObligationParticipant targetOpen sourceOpen else .admitted

theorem scoped_obligation_noninterference (target source otherTarget otherSource : Bool) :
    previewAdmitted false target source = previewAdmitted false otherTarget otherSource :=
  rfl

end SemanticGit.PlatformCustodySoundness
