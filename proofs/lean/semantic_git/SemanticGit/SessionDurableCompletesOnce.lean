/-!
# `SessionDurableCompletesOnce` (Inv 14)

A durable merge session is the Home's custody ledger entry for its review.
Every resolution, seal, submission, cancellation and settlement start names
the session revision its handle saw (`CustodyLedger::at` through the verified
`admit_at`), and every folded record advances it by one (`advance_cas`): of two resumers at one revision, the
second is refused. Only an open session takes resolutions or a seal. A
proposed review can bind its candidate and replace its digest once. A
settlement lands only from `Settling` and must select the bound candidate
when present. Nothing moves a settled or cancelled session again. A
record whose reply was lost is recognized as folded already (`holds`), never
applied twice.

Each resolution, seal and submission also names the principal that made it,
refused as malformed when it does not fit, and folded into the review's
authors (`HomeReviewEntry.authors`, opened with its proposer). Dual control
reads that set: an approver must be none of them. The model abstracts
principal, candidate metadata, and frontier-pin validation, carrying the
candidate's commit identity for the binding and landing checks.

proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/review.rs:7-32 sha256:3cdfceec89f6fe0668d2618a48c864c326848fa6e0938530e3af0d66ac093f0d
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger.rs:158-213 sha256:c425dc4610377c6d6bb6146efbd1d805b6733229d7c38245d5e187fae3080ebc
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger.rs:214-229 sha256:8d2acb2eac00bd6c36b9730a1918e80bad0be2f28d4bd82aa0f6a7292be31236
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger.rs:230-232 sha256:24ae8d8f6a3d357d72dee981b806d37ae2aad19d5f1d70d1d3284d9d314488e2
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/review.rs:48-66 sha256:6d999b08f8668a9eb978a78094750bb904e435a82fae107d95d7b82d4b3ecd55
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger.rs:298-309 sha256:7296a8f4e87d7c88efd28fa3184a0428d9de26f336ccb7e0356798315a6873e6
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/session_state/mod.rs:66-125 sha256:ba1abc45fcbb905fcf4e089c8f266e5e90ae2fd556520948a69f85b4f3ac3d7d
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:43-111 sha256:d3e36f66fd2bec9a5eea1b47a0b126279f8c85e8c0585e8b6d9c291e40bfdf71
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:129-140 sha256:bcbcea569f6f9f73150a974549821dc718b4e1ec5986d63207af2a58559e243f
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:141-169 sha256:c6a9e80c76d23e1719c138bf4d3a65738e3324e85792d2dbb9f7883455518440
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:219-244 sha256:f6c2c97cd9baa4fec47326e833f1ca0b0299231452f712e8adb0def0a0c68e54
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:246-318 sha256:ee83f8ad3376e51c6ac9951213bbc5aadd92d01a72aea68e57058959d50377e0
-/

namespace SemanticGit.SessionDurableCompletesOnce

/-- `HomeReviewPhase`. -/
inductive Phase where
  | open_ | sealed | proposed | settling | settled | cancelled
  deriving DecidableEq, Repr

/-- One durable review, as `HomeReviewEntry` folds it. -/
structure Review where
  phase : Phase
  revision : Nat
  conflicts : Nat
  /-- Each resolved conflict and its choice, by conflict. -/
  resolutions : List (Nat × Nat)
  digest : Option Nat
  candidate : Option Nat
  /-- Whether a settlement has begun and not been voided. -/
  settling : Bool
  landed : Option (Nat × Nat)
  deriving DecidableEq, Repr

/-- `open_review`: a review with no conflicts is sealed as it opens. -/
def Review.opened (conflicts sealedDigest : Nat) : Review :=
  if conflicts = 0 then ⟨.proposed, 0, 0, [], some sealedDigest, none, false, none⟩
  else ⟨.open_, 0, conflicts, [], none, none, false, none⟩

/-- The review records of `CustodyRecord`. -/
inductive Step where
  | resolve (revision conflict choice : Nat)
  | sealDraft (revision digest : Nat)
  | submit (revision : Nat)
  | materialize (revision candidate digest : Nat)
  | cancel (revision : Nat)
  | begin (revision : Nat)
  | land (revision commit : Nat)
  | void
  deriving DecidableEq, Repr

inductive Denial where
  | revisionMoved (current : Nat)
  | phase (phase : Phase)
  | conflictUnknown
  | conflictsRemain
  | malformed
  deriving DecidableEq, Repr

/-- `BTreeMap::insert` on the resolutions, kept in key order. -/
def insertResolution : List (Nat × Nat) → Nat → Nat → List (Nat × Nat)
  | [], conflict, choice => [(conflict, choice)]
  | (held, kept) :: rest, conflict, choice =>
    if conflict = held then (conflict, choice) :: rest
    else if conflict < held then (conflict, choice) :: (held, kept) :: rest
    else (held, kept) :: insertResolution rest conflict choice

/-- `CustodyLedger::at` through `admit_at`: the revision first, then no
settled or cancelled review, then the phase. -/
def Review.at (review : Review) (revision : Nat) (phases : List Phase) : Except Denial Unit :=
  if review.revision ≠ revision then .error (.revisionMoved review.revision)
  else if review.phase = .settled ∨ review.phase = .cancelled then .error (.phase review.phase)
  else if phases.contains review.phase then .ok ()
  else .error (.phase review.phase)

/-- `CustodyLedger::check` for the review records. -/
def Review.check (review : Review) : Step → Except Denial Unit
  | .resolve revision conflict _ =>
    match review.at revision [.open_] with
    | .error denial => .error denial
    | .ok () => if conflict < review.conflicts then .ok () else .error .conflictUnknown
  | .sealDraft revision _ =>
    match review.at revision [.open_] with
    | .error denial => .error denial
    | .ok () =>
      if review.resolutions.length = review.conflicts then .ok () else .error .conflictsRemain
  | .submit revision => review.at revision [.sealed]
  | .materialize revision _ _ =>
    match review.at revision [.proposed] with
    | .error denial => .error denial
    | .ok () => if review.candidate = none then .ok () else .error .malformed
  | .cancel revision => review.at revision [.open_, .sealed, .proposed]
  | .begin revision => review.at revision [.proposed]
  | .land _ commit =>
    if review.phase = .settling ∧ (review.candidate = none ∨ review.candidate = some commit)
    then .ok () else .error .malformed
  | .void => if review.phase = .settling then .ok () else .error .malformed

theorem at_admits (review : Review) (revision : Nat) (phases : List Phase)
    (admitted : review.at revision phases = .ok ()) :
    review.revision = revision ∧ review.phase ∈ phases := by
  unfold Review.at at admitted
  by_cases r : review.revision = revision <;> simp [r] at admitted
  by_cases t : review.phase = .settled ∨ review.phase = .cancelled
  · simp [t] at admitted
  · by_cases p : review.phase ∈ phases <;> simp_all

private theorem materialization_admits (review : Review) (r candidate digest : Nat)
    (checked : review.check (.materialize r candidate digest) = .ok ()) :
    review.phase = .proposed ∧ review.candidate = none := by
  simp only [Review.check] at checked
  split at checked
  · contradiction
  · rename_i atRevision
    have proposed : review.phase = .proposed := by simpa using (at_admits _ _ _ atRevision).2
    split at checked <;> simp_all

/-- Landing a materialized review requires its bound candidate commit. -/
theorem bound_landing_matches (review : Review) (revision commit candidate : Nat)
    (bound : review.candidate = some candidate)
    (checked : review.check (.land revision commit) = .ok ()) : commit = candidate := by
  by_cases same : candidate = commit
  · exact same.symm
  · simp [Review.check, bound, same] at checked

/-- Only an open session takes a resolution or a seal. -/
theorem drafting_needs_an_open_session (review : Review) (step : Step)
    (drafting : (∃ r c x, step = .resolve r c x) ∨ (∃ r d, step = .sealDraft r d))
    (checked : review.check step = .ok ()) : review.phase = .open_ := by
  rcases drafting with ⟨r, c, x, rfl⟩ | ⟨r, d, rfl⟩ <;> simp only [Review.check] at checked <;>
    split at checked <;> simp_all
  all_goals (rename_i h; exact (by simpa using (at_admits _ _ _ h).2))

/-- `CustodyLedger::apply` after its check: `advance` moves the revision on. -/
def Review.fold (review : Review) : Step → Review
  | .resolve _ conflict choice =>
    { review with revision := review.revision + 1,
                  resolutions := insertResolution review.resolutions conflict choice }
  | .sealDraft _ digest =>
    { review with revision := review.revision + 1, phase := .sealed, digest := some digest }
  | .submit _ => { review with revision := review.revision + 1, phase := .proposed }
  | .materialize _ candidate digest =>
    { review with revision := review.revision + 1, candidate := some candidate, digest := some digest }
  | .cancel _ => { review with revision := review.revision + 1, phase := .cancelled }
  | .begin _ => { review with revision := review.revision + 1, phase := .settling, settling := true }
  | .land revision commit =>
    { review with revision := review.revision + 1, phase := .settled,
                  landed := some (revision, commit) }
  | .void => { review with revision := review.revision + 1, phase := .proposed, settling := false }

def Review.accept (review : Review) (step : Step) : Except Denial Review :=
  match review.check step with
  | .ok () => .ok (review.fold step)
  | .error denial => .error denial

/-- `CustodyLedger::holds`: whether a retried record is folded already. -/
def Review.holds (review : Review) : Step → Bool
  | .cancel revision => review.phase = .cancelled && revision + 1 = review.revision
  | .land revision commit => review.phase = .settled && review.landed = some (revision, commit)
  | .void => review.phase = .proposed && !review.settling
  | _ => false

/-- The revision a record compares and swaps, if any. -/
def casRevision : Step → Option Nat
  | .resolve revision .. | .sealDraft revision _ | .submit revision | .cancel revision
  | .materialize revision .. | .begin revision => some revision
  | .land .. | .void => none

theorem admitted_advances_by_one (review next : Review) (step : Step)
    (admitted : review.accept step = .ok next) : next.revision = review.revision + 1 := by
  unfold Review.accept at admitted
  split at admitted
  · cases admitted; cases step <;> rfl
  · cases admitted

theorem cas_needs_current_revision (review : Review) (step : Step) (revision : Nat)
    (named : casRevision step = some revision) (stale : revision ≠ review.revision) :
    review.check step = .error (.revisionMoved review.revision) := by
  have moved : ∀ phases, review.at revision phases = .error (.revisionMoved review.revision) := by
    intro phases
    simp [Review.at, Ne.symm stale]
  cases step <;> simp [casRevision] at named <;> subst named <;> simp [Review.check, moved]

/-- Of two resumers at one session revision, the first transition stands and
the second is refused: no resolver overwrites another's draft. -/
theorem SessionDurableCompletesOnce (review first : Review) (winner loser : Step)
    (won : review.accept winner = .ok first) (sameRevision : casRevision loser = some review.revision) :
    first.accept loser = .error (.revisionMoved (review.revision + 1)) := by
  have advanced := admitted_advances_by_one review first winner won
  have refused := cas_needs_current_revision first loser review.revision sameRevision
    (by omega)
  simp [Review.accept, refused, advanced]

/-- Only the first binding can change the digest of a sealed review. -/
def Review.extendsBinding (review next : Review) : Prop :=
  (next.candidate = review.candidate ∧ next.digest = review.digest) ∨
    (review.candidate = none ∧ next.candidate ≠ none)

private theorem extendsBinding_trans {review middle next : Review}
    (first : review.extendsBinding middle) (second : middle.extendsBinding next) :
    review.extendsBinding next := by
  rcases first with ⟨candidate, digest⟩ | ⟨unbound, bound⟩
  · rcases second with ⟨candidate', digest'⟩ | ⟨unbound', bound'⟩
    · exact .inl ⟨candidate'.trans candidate, digest'.trans digest⟩
    · exact .inr ⟨candidate.symm.trans unbound', bound'⟩
  · rcases second with ⟨candidate', _⟩ | ⟨unbound', _⟩
    · exact .inr ⟨unbound, fun empty => bound (candidate'.symm.trans empty)⟩
    · exact absurd unbound' bound

/-- Once sealed, a draft keeps its resolutions and can bind a candidate once. -/
theorem sealed_draft_is_immutable (review next : Review) (step : Step)
    (sealed : review.phase ≠ .open_) (admitted : review.accept step = .ok next) :
    review.extendsBinding next ∧ next.resolutions = review.resolutions ∧ next.phase ≠ .open_ := by
  unfold Review.accept at admitted
  split at admitted
  · rename_i checked
    cases admitted
    cases step with
    | resolve r c x =>
      exact absurd (drafting_needs_an_open_session review _ (.inl ⟨r, c, x, rfl⟩) checked) sealed
    | sealDraft r d =>
      exact absurd (drafting_needs_an_open_session review _ (.inr ⟨r, d, rfl⟩) checked) sealed
    | materialize r candidate digest =>
      exact ⟨.inr ⟨(materialization_admits _ _ _ _ checked).2, by simp [Review.fold]⟩, rfl, sealed⟩
    | _ => simp [Review.extendsBinding, Review.fold]
  · cases admitted

/-- A refused record leaves the session as it was. -/
def Review.step (review : Review) (step : Step) : Review :=
  match review.accept step with
  | .ok next => next
  | .error _ => review

theorem sealed_draft_survives_every_history (review : Review) (steps : List Step)
    (sealed : review.phase ≠ .open_) :
    review.extendsBinding (steps.foldl Review.step review) ∧
      (steps.foldl Review.step review).resolutions = review.resolutions := by
  induction steps generalizing review with
  | nil => simp [Review.extendsBinding]
  | cons step rest ih =>
    simp only [List.foldl_cons]
    have kept : review.extendsBinding (review.step step) ∧
        (review.step step).resolutions = review.resolutions ∧
        (review.step step).phase ≠ .open_ := by
      unfold Review.step
      split
      · rename_i next admitted
        exact sealed_draft_is_immutable review next step sealed admitted
      · exact ⟨.inl ⟨rfl, rfl⟩, rfl, sealed⟩
    have rest := ih (review.step step) kept.2.2
    exact ⟨extendsBinding_trans kept.1 rest.1, rest.2.trans kept.2.1⟩

/-- A record is admitted only by a session still in progress. -/
theorem check_needs_live_session (review : Review) (step : Step)
    (checked : review.check step = .ok ()) :
    review.phase = .open_ ∨ review.phase = .sealed ∨ review.phase = .proposed ∨
      review.phase = .settling := by
  cases step with
  | resolve r c x =>
    exact .inl (drafting_needs_an_open_session review _ (.inl ⟨r, c, x, rfl⟩) checked)
  | sealDraft r d =>
    exact .inl (drafting_needs_an_open_session review _ (.inr ⟨r, d, rfl⟩) checked)
  | submit r => have := (at_admits _ _ _ checked).2; simp_all
  | materialize r candidate digest =>
    exact .inr (.inr (.inl (materialization_admits _ _ _ _ checked).1))
  | cancel r =>
    have := (at_admits _ _ _ checked).2
    simp at this
    rcases this with h | h | h <;> simp [h]
  | begin r => have := (at_admits _ _ _ checked).2; simp_all
  | land r c => simp only [Review.check] at checked; split at checked <;> simp_all
  | void => simp only [Review.check] at checked; split at checked <;> simp_all

/-- A settled or cancelled session admits no record. -/
theorem ended_session_is_final (review : Review) (step : Step)
    (ended : review.phase = .settled ∨ review.phase = .cancelled) :
    ∃ denial, review.accept step = .error denial := by
  cases checked : review.check step with
  | error denial => exact ⟨denial, by simp [Review.accept, checked]⟩
  | ok u =>
    have live := check_needs_live_session review step checked
    rcases ended with e | e <;> rw [e] at live <;> simp at live

def Step.isLand : Step → Bool
  | .land .. => true
  | _ => false

/-- Whether `step` lands a settlement on `review`. -/
def Review.lands (review : Review) (step : Step) : Bool :=
  step.isLand && (review.accept step).isOk

def landings (review : Review) : List Step → Nat
  | [] => 0
  | step :: rest => (if review.lands step then 1 else 0) + landings (review.step step) rest

theorem landing_settles (review : Review) (step : Step) (lands : review.lands step = true) :
    (review.step step).phase = .settled := by
  cases step <;> simp [Review.lands, Step.isLand] at lands
  rename_i revision commit
  unfold Review.step
  split
  · rename_i next admitted
    simp only [Review.accept] at admitted
    split at admitted
    · cases admitted; rfl
    · cases admitted
  · rename_i denial refused
    simp [refused, Except.isOk, Except.toBool] at lands

/-- A session settles at most once, over any history after it opened. -/
theorem session_settles_at_most_once (review : Review) (steps : List Step) :
    landings review steps ≤ (if review.phase = .settled then 0 else 1) := by
  induction steps generalizing review with
  | nil => simp [landings]
  | cons step rest ih =>
    simp only [landings]
    by_cases settled : review.phase = .settled
    · obtain ⟨denial, refused⟩ := ended_session_is_final review step (.inl settled)
      have same : review.step step = review := by simp [Review.step, refused]
      have none : review.lands step = false := by
        simp [Review.lands, refused, Except.isOk, Except.toBool]
      have := ih review
      simp only [settled, same, none, Bool.false_eq_true, ite_false, ite_true] at this ⊢
      simpa using this
    · by_cases lands : review.lands step = true
      · have := ih (review.step step)
        simp [landing_settles review step lands] at this
        simp [lands, settled]
        omega
      · have := ih (review.step step)
        simp only [Bool.not_eq_true] at lands
        simp only [lands, settled]
        split at this <;> simp <;> omega

/-- A landing whose reply was lost is recognized on retry and not applied twice. -/
theorem lost_landing_reply_is_held (review next : Review) (revision commit : Nat)
    (admitted : review.accept (.land revision commit) = .ok next) :
    next.holds (.land revision commit) = true ∧
      next.accept (.land revision commit) = .error .malformed := by
  simp only [Review.accept] at admitted
  split at admitted
  · cases admitted
    simp [Review.holds, Review.fold, Review.accept, Review.check]
  · cases admitted

/-- Two resumers of one session at revision 1: the first seal stands. -/
def twoConflicts : Review := Review.opened 2 9

/-- The refusal an admission carries, if any. -/
def refusal : Except Denial Review → Option Denial
  | .error denial => some denial
  | .ok _ => none

theorem competing_resumers_are_reachable :
    refusal (twoConflicts.accept (.resolve 0 0 1)) = none ∧
      refusal ((twoConflicts.fold (.resolve 0 0 1)).accept (.resolve 0 0 0)) =
        some (.revisionMoved 1) := by
  decide

/-- The whole session: resolve, seal, submit, materialize, settle. -/
theorem settled_session_is_reachable :
    ([Step.resolve 0 0 1, .resolve 1 1 0, .sealDraft 2 3, .submit 3,
      .materialize 4 70 7, .begin 5, .land 6 70].foldl Review.step twoConflicts) =
      ⟨.settled, 7, 2, [(0, 1), (1, 0)], some 7, some 70, true, some (6, 70)⟩ := by
  decide

end SemanticGit.SessionDurableCompletesOnce
