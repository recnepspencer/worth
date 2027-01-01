/- Assumptions & Code-Path Map
candidate_inspect_vote_land_identity models successful admission. Basis encodes
both heads and their movement generations, policies and issuer. A vote names
the complete canonical preimage (injective commitment assumed). Action is
the bound typed payload, distinct even when two actions settle to equal rows.
World::read and World::diff observe a projection of one settlement in
crates/worth-query-host/src/write/preview.rs. ProposedWorld::publish uses
CommitPreview::publish under Submission::decide (crates/worth-home/src/session.rs).
ConflictReview::land_with (crates/worth-query-host/src/session/signed.rs)
binds the choices and action in RefTransaction::plan_signed, and SignedPlan::prepare
checks the settlement and basis in crates/worth-home/src/signed.rs.
Mutants omit the action or permit a moved basis. The identity_cases vector
runs in crates/worth-query-open/tests/suite/approved_publication/signed_merge.rs.
Authorization, serialization and crash recovery are outside this identity law.
Reference guarantees: reference_carry, preview_equals_landing, import_preserves_binding,
reference_landing. Full addresses and generational lives are atomic naturals.
crates/worth-relational/src/commit/emissions/import.rs::Tx::import_slots checks
the inverse and common bases. crates/worth-relational/src/view/merge_question.rs::ReadView::same_merge_row
checks incarnations. Mutants skip inverse, key, disclosure or life. No WAL bytes.
Rust witnesses:
  crates/worth-query-open/tests/suite/merge_review_drafts/references.rs::independent_births_keep_the_target_lot
  crates/worth-query-open/tests/suite/merge_review_drafts/references.rs::competing_destinations_reopen_on_replacement
SignedPlan::prepare compares the complete settlement to the reviewed
  candidate after admission. Forced and divergent paths apply the same
  deterministic action to the semantic rows. Dropping the action breaks
  signed_candidate_matches_installed_rows. Up-to-date has no signed landing.
System guarantee: conditionalEquivalence and disclosedNoninterference.

Assumptions:
  The same heads, policy, choices and deterministic settlement supply each
  field's target, source and three-way answer to both operations. A natural
  number encodes the complete row coordinate and settled field value.
  The list is in query order. Visible fields include the viewer's derived
  values. Equal visible inputs require disclosure and derivation to respect
  that boundary. A missing three-way answer is a disputed field.

Directed replay: Home::review_revert checks disclosure before plan_replay
  and three_way_on. Choices.lookup abstracts canonical unique resolutions.
  Submission::decide checks movement, protection and custody. A competing
  writer invalidates the original generation. History projects this request's
  contribution, ignoring unrelated records. Installed and recovered prefixes
  assume intact storage. CommitRecord::replayed_from and reopened projections
  are exercised by reviewed_revert and counter_replays. Protected publication
  and delivered effects are negative witnesses. Mutants swap base and parent,
  copy an unrelated field, change the transition or drop custody.
Carry guarantees: carry_installs_approved_outcome and
  carry_noninterference_from_raw_states. Assume successful binding,
  admission, canonical unique keys and a successful manual landing.
  Entries are receiving prerequisites (including derived choices) or
  active disputes, disjoint as in a subsequent preview. Saved reviews
  expose disputes directly. Prior is the earlier decision index, with
  incomplete bundles absent. Reader abstracts current authority at a
  subject on both views. For a different source, readable abstracts current
  branch history authority and descends is the reflexive ancestry of the
  earlier source head in the receiving source. The verified graph walk is
  outside this model. Disclosure masks that relation when unreadable.
  All inputs to one decision form a disclosure
  unit; changes inside a visible bundle are not hidden edits.
  Naturals encode complete identifiers, cells and versions. Installation
  covers manual cell selection, excluding new stamps, producer evaluation,
  counter accounting, and structural expansion of a choice into writes.
  Mutants drop each guard, flip installation or receiver precedence,
  or emit withheld entries. carry_vectors exercises field repair, opposing
  prerequisite and prior sides, canonical endpoint choices after either
  input changes, revoked versus absent disputes, and forks
  before and after the reviewed head with readable or withheld history.
Refresh guarantee: refresh_lands_shown_choices covers each replay round.
  ConflictReview::refresh starts with empty prerequisites, then promotes
  only answers admitted by MergeState::carry on the same receiving heads.
  Prerequisites are the accumulated prefix of that replay, never unchecked
  answers from stale heads. The active entries come from Home::refresh_merge.
  The next pass repeats the same disclosure check (revoked-field twins)
  and checks heads again (price_review_with_moving_target). Changed cells
  must reopen even when their keys survive (refreshCases). The relation
  abstracts away the order of independent keys, not their versions or
  selected sides. RefTransaction::land checks the replayed choices against
  the submitted ones before publication. The writer checks both heads.
Modeled Rust paths:
  - crates/worth-query-host/src/session/review/carry.rs (MergeState::carry)
  - crates/worth-query-host/src/session/review.rs (visible, decision)
  - crates/worth-relational/src/view/history.rs (ReadView::revision)
  - crates/worth-relational/src/view/branch_rights.rs (ReadView::allows_on_branch)
  - crates/worth-relational/src/view/merge_question.rs (ReadView::same_merge_row,
    ReadView::same_derived_inputs)
  - crates/worth-query-host/src/session/review.rs (ConflictReview::refresh)
  - crates/worth-query-host/src/session/landing.rs (LandingOutcome)
  - crates/worth-query-host/src/session/review/carry.rs (MergeState::refresh_on)
  - crates/worth-home/src/readiness.rs (Home::refresh_merge)
  - crates/worth-query-open/tests/suite/merge_review_drafts/decisions/fork_repairs.rs::refresh_replays_earlier_answers_before_reopening_a_changed_question
  - packages/worth-workshop/tests/suite/merge_candidates/authority.rs::price_review_with_moving_target
  - crates/worth-relational/src/git/decision.rs (MergeSides::resolve)
  - crates/worth-query-open/tests/suite/merge_review_drafts/decisions/fork_repairs.rs::only_a_disclosed_descendant_can_carry_identical_questions
  - crates/worth-query-open/tests/suite/merge_review_drafts/decisions.rs::carried_and_prerequisite_choices_install_the_approved_cells
  - crates/worth-query-open/tests/suite/derived_disputes/shared.rs::carry_reopens_only_changed_endpoint_inputs
  - crates/worth-query-open/tests/suite/derived_disputes/publication/review.rs::merge_review_keeps_the_receivers_derived_prerequisite
  - crates/worth-query-open/tests/suite/merge_review_rights.rs::a_revoked_field_and_an_absent_dispute_leave_the_same_open_questions
  - crates/worth-home/src/replay/plan.rs (Home::plan_replay)
  - crates/worth-home/src/merging.rs (Home::three_way_on)
  - crates/worth-home/src/session.rs (Submission::decide)
  - crates/worth-query-runtime/src/core/log.rs (CommitRecord::replayed_from)
  - crates/worth-query-open/tests/suite/reviewed_revert.rs
  - crates/worth-home/tests/suite/counter_replays.rs
  - crates/worth-home/src/merge_preview.rs (Home::reviewed)
  - crates/worth-home/src/blind.rs (Home::unseen_kept)
  - crates/worth-home/src/merging/landing.rs
  - crates/worth-query-host/src/session/review.rs (ConflictReview::with_candidate)
Unmodeled Rust paths:
  Authorization, settlement internals, release races and persistence are
  premises or independent runtime checks. An actual landing can refuse for
  additional reasons. The Workshop court executes the preview vectors.

Rust witnesses:
  crates/worth-query-open/tests/suite/reviewed_revert.rs::protection_admits_shared_and_delete_only_but_never_direct_closed
  crates/worth-query-open/tests/suite/reviewed_revert.rs::later_sibling_survives_reopen
  crates/worth-home/tests/suite/counter_replays.rs::equal_independent_increments_add_and_only_picked_deltas_are_shared
  crates/worth-query-open/tests/suite/approved_publication/signed_merge.rs::two_teams_release_once
  packages/worth-workshop/tests/suite/merge_candidates.rs::hidden_dispute_neither_blocks_inspection_nor_changes_disclosed_reads
  packages/worth-workshop/tests/suite/merge_candidates.rs::candidate_equals_landed_disclosure_on_all_three_paths
  crates/worth-home/tests/suite/reviewed_revert/trace.rs::both_media_match_every_review_transition
-/
namespace MergeCandidate

inductive Path where
  | fastForward | upToDate | divergent
structure Field where
  target : Nat
  source : Nat
  answer : Option Nat
  visible : Bool

def landing (p : Path) (f : Field) : Option Nat :=
  match p with
  | .fastForward => some f.source
  | .upToDate => some f.target
  | .divergent => f.answer

def preview (p : Path) (f : Field) : Option Nat :=
  match p with
  | .fastForward => some f.source
  | .upToDate => some f.target
  | .divergent => if f.visible then f.answer else some (f.answer.getD f.target)

def readRows (pick : Field → Option Nat) : List Field → Option (List Nat)
  | [] => some []
  | f :: fs => do
    let v ← pick f
    let rest ← readRows pick fs
    return if f.visible then v :: rest else rest

theorem conditionalEquivalence (p : Path) (fs : List Field) (out : List Nat)
    (ok : readRows (landing p) fs = some out) :
    readRows (preview p) fs = some out := by
  induction fs generalizing out with
  | nil => exact ok
  | cons f fs ih =>
    cases h : landing p f with
    | none => simp [readRows, h] at ok
    | some v =>
      have same : preview p f = some v := by
        cases p <;> simp [landing, preview] at h ⊢
        all_goals simp [h]
      cases tail : readRows (landing p) fs with
      | none => simp [readRows, h, tail] at ok
      | some vs =>
        rw [← ok]
        simp only [readRows, h, same, ih vs tail, tail]

theorem hiddenKeepsTarget (x y : Nat) :
    preview .divergent ⟨x, y, none, false⟩ = some x := rfl

theorem projected (p : Path) (fs : List Field) :
    readRows (preview p) fs = readRows (preview p) (fs.filter Field.visible) := by
  induction fs with
  | nil => rfl
  | cons f fs ih =>
    cases h : f.visible with
    | true => simp only [List.filter_cons, h, ↓reduceIte, readRows, ih]
    | false =>
      cases p <;> simp [h, readRows, preview] at ih ⊢ <;> exact ih

theorem disclosedNoninterference (p : Path) (a b : List Field)
    (twins : a.filter Field.visible = b.filter Field.visible) :
    readRows (preview p) a = readRows (preview p) b := by
  rw [projected p a, projected p b, twins]

-- Workshop quantity and settled total, in path order followed by both twins.
def vectors : List Nat := [7, 70, 4, 40, 7, 70, 7, 70, 7, 70]

def order : List Field := [⟨4, 7, some 7, true⟩, ⟨40, 70, some 70, true⟩]

theorem workshop :
    (do
      let fast ← readRows (preview .fastForward) order
      let current ← readRows (preview .upToDate) order
      let merged ← readRows (preview .divergent) order
      let clear ← readRows (preview .divergent) (order ++ [⟨10, 1, some 10, false⟩])
      let disputed ← readRows (preview .divergent) (order ++ [⟨20, 30, none, false⟩])
      pure (fast ++ current ++ merged ++ clear ++ disputed)) = some vectors := by decide

-- Home::plan_replay passes the selected image as base to three_way_on.
-- A subject is an authored field or an individual counter contribution.
-- Its value includes event identities even when totals cancel. The finite
-- touched list includes the dependency closure. Settlement is deterministic.
abbrev Cell := Nat × List Nat
abbrev Choices := List (Nat × Bool)
structure Selection where
  current : Nat → Cell
  selected : Nat → Cell
  before : Nat → Cell
  touched : List Nat
  settle : Nat → Cell → Cell

def reconcile (base target source : Cell) (choice : Option Bool) : Option Cell :=
  if target == base then some source
  else if source == base || target == source then some target
  else choice.map fun restore => if restore then source else target

def directed (r : Selection) (ds : Choices) (k : Nat) : Option Cell :=
  if k ∈ r.touched then
    (reconcile (r.selected k) (r.current k) (r.before k) (ds.lookup k)).map (r.settle k)
  else some (r.current k)

def projection (r : Selection) (ds : Choices) (keys : List Nat) :=
  keys.map fun k => (k, directed r ds k)

theorem revert_applies_only_selected_change (r : Selection) (ds : Choices)
    (keys : List Nat) (k : Nat) (v : Cell)
    (ok : (k, some v) ∈ projection r ds keys) :
    (k ∈ r.touched → some v =
      (reconcile (r.selected k) (r.current k) (r.before k) (ds.lookup k)).map (r.settle k)) ∧
    (k ∉ r.touched → v = r.current k) := by
  obtain ⟨j, _, eq⟩ := List.mem_map.mp ok
  simp only [Prod.mk.injEq] at eq
  obtain ⟨rfl, h⟩ := eq
  constructor
  · intro t
    simpa [directed, t] using h.symm
  · intro t
    simpa [directed, t] using h.symm

-- Submission::decide checks the live generation, protection and custody.
-- Frame is the durable prefix after append and before installation. Recovery
-- reads that prefix. No-effect replies retain the preceding history.
abbrev Image := List (Nat × Option Cell)
structure Record where
  parent : Nat
  origin : Nat
  image : Image
  revert : Bool
  deriving DecidableEq
structure Basis where
  input : Selection
  keys : List Nat
  target : Nat
  selected : Nat
  generation : Nat
  history : List Record

structure State where
  choices : Choices
  shown : Option Image
  gen : Nat
  sent : Bool
  locked : Bool
  frame : Option Record
  live : List Record
  deriving DecidableEq

def mayLand (r : Basis) (s : State) :=
  s.gen == r.generation && !s.sent && !s.locked

def frameFor (r : Basis) (image : Image) : Record :=
  ⟨r.target, r.selected, image, true⟩

def opening (r : Basis) : Image :=
  r.keys.map fun k => (k, some (r.input.current k))

def stage (r : Basis) (image : Image) :=
  if image = opening r then none else some (frameFor r image)

def recover (s : State) : State :=
  { s with live := s.frame.toList ++ s.live, frame := none }

inductive Reachable (r : Basis) : State → Prop
  | review : Reachable r ⟨[], none, r.generation, false, false, none, r.history⟩
  | choose {s} (h : Reachable r s) (openReview : s.shown = none) (k : Nat) (side : Bool)
      (fresh : s.choices.lookup k = none) (offered : directed r.input s.choices k = none) :
      Reachable r {s with choices := (k,side) :: s.choices}
  | settle {s} (h : Reachable r s) (openReview : s.shown = none)
      (complete : ∀ k ∈ r.keys, (directed r.input s.choices k).isSome) :
      Reachable r {s with shown := some (projection r.input s.choices r.keys)}
  | compete {s} (h : Reachable r s) (empty : s.frame = none) (prior : s.live = r.history)
      (steps : Nat) (sent locked : Bool) :
      Reachable r {s with gen := s.gen + steps, sent := s.sent || sent, locked := locked}
  | fence {s image} (h : Reachable r s) (seen : s.shown = some image)
      (empty : s.frame = none) (prior : s.live = r.history)
      (ok : mayLand r s = true) :
      Reachable r {s with frame := stage r image}
  | install {s} (h : Reachable r s) : Reachable r (recover s)
  | restart {s} (h : Reachable r s) : Reachable r (recover s)

def Preserved (r : Basis) (s : State) : Prop :=
  let image := projection r.input s.choices r.keys
  let record : Record := ⟨r.target, r.selected, image, true⟩
  (s.shown = none ∨ s.shown = some image) ∧
    ((s.live = r.history ∧ s.frame = none) ∨
     (s.gen = r.generation ∧ s.sent = false ∧ s.locked = false ∧ s.shown = some image ∧
       ((s.frame = some record ∧ s.live = r.history) ∨
        (s.frame = none ∧ s.live = record :: r.history))))

private theorem installed (r : Basis) (s : State) (h : Preserved r s) :
    Preserved r (recover s) := by
  simp only [Preserved, recover] at *
  rcases h with ⟨seen, ⟨prior, empty⟩ | ⟨gen, custody, policy, shown, pending | landed⟩⟩
  · simp [empty, prior, seen]
  · simp [pending.1, pending.2, gen, custody, policy, shown]
  · simp [landed.1, landed.2, gen, custody, policy, shown]

theorem reviewed_revert_preserves_later_work (r : Basis) (s : State)
    (path : Reachable r s) : Preserved r s := by
  induction path with
  | review => simp [Preserved]
  | choose h openReview k side fresh offered ih =>
    simp [Preserved, openReview] at ih ⊢
    exact ih
  | settle h openReview complete ih =>
    simp [Preserved, openReview] at ih ⊢
    exact Or.inl ih
  | compete h empty prior steps sent locked ih =>
    exact ⟨ih.1, Or.inl ⟨prior, empty⟩⟩
  | @fence s image h seen empty prior ok ih =>
    have eq := ih.1
    simp [seen] at eq
    simp [mayLand] at ok
    by_cases unchanged : image = opening r
    · rw [show stage r image = none by simp [stage, unchanged]]
      exact ⟨ih.1, Or.inl ⟨prior, rfl⟩⟩
    · rw [show stage r image = some (frameFor r image) by simp [stage, unchanged]]
      simp [Preserved, frameFor, prior, seen, eq, ok]
  | install h ih | restart h ih => exact installed _ _ ih

theorem unchangedPrefix (r : Basis) (s : State) :
    (recover {s with frame := stage r (opening r)}).live = s.live := by
  simp [stage, recover]

-- A failed coverage or release check withholds all three views together,
-- before computing any conflict or decision status.
def disclosed (coverage : Bool) (r : Selection) (ks : List Nat) :=
  if coverage then some (ks.map fun k => (r.current k, r.selected k, r.before k)) else none

theorem revert_disclosed_noninterference (a b : Selection) (ks : List Nat) (read : Bool)
    (twins : read = true → ∀ k ∈ ks,
      a.current k = b.current k ∧ a.selected k = b.selected k ∧ a.before k = b.before k) :
    disclosed read a ks = disclosed read b ks := by
  cases read with
  | false => rfl
  | true =>
    simp only [disclosed, ↓reduceIte, Option.some.injEq]
    apply List.map_congr_left
    intro k hk
    obtain ⟨x,y,z⟩ := twins rfl k hk
    simp [x,y,z]

def exampleInput : Selection :=
  ⟨fun k => (if k == 0 then 4 else 9, []), fun _ => (3, []), fun _ => (2, []),
   [0], fun _ x => x⟩

-- A concrete reachable append uses the same coordinates as the Rust and ITF
-- witnesses. The head retains the sibling and recovers one Revert record.
def exampleBasis : Basis := ⟨exampleInput, [0,1], 3, 2, 2, []⟩
def restored : Image := [(0,some (2,[])), (1,some (9,[]))]

theorem reachableAppend : Reachable exampleBasis
    ⟨[(0,true)], some restored, 2, false, false, none, [⟨3,2,restored,true⟩]⟩ := by
  have first : Reachable exampleBasis _ := Reachable.review
  have choice := Reachable.choose first rfl 0 true (by decide) (by decide)
  have seen := Reachable.settle choice rfl (by
    intro k hk
    simp [exampleBasis] at hk
    rcases hk with rfl | rfl <;> decide)
  exact Reachable.restart (Reachable.fence (image := restored) seen rfl rfl rfl (by decide))

def revertVectors : List Nat := [4, 3, 2, 9, 2, 4, 0, 5, 0]
theorem directedVectors :
    let r := exampleInput
    let locked : State := ⟨[], none, 1, false, true, none, []⟩
    let counter := reconcile (0,[5,6]) (0,[5,6]) (0,[]) none
    [ (r.current 0).1, (r.selected 0).1, (r.before 0).1,
      ((directed r [] 1).getD (0,[])).1,
      ((directed r [(0,true)] 0).getD (0,[])).1,
      ((directed r [(0,false)] 0).getD (0,[])).1,
      (counter.getD (1,[])).1, if (counter.getD (0,[5])).2.contains 5 then 0 else 5,
      if mayLand ⟨r,[0,1],3,2,1,[]⟩ locked then 1 else 0 ] = revertVectors := by decide

#print axioms revert_applies_only_selected_change
#print axioms reviewed_revert_preserves_later_work
#print axioms revert_disclosed_noninterference
#print axioms directedVectors
#print axioms unchangedPrefix
#print axioms reachableAppend
def signedPreview (p : Path) (fs : List Field) (action : List Nat → List Nat) :=
  match p with
  | .upToDate => none
  | _ => (readRows (preview p) fs).map action

def signedInstall (p : Path) (fs : List Field) (action : List Nat → List Nat) :=
  match p with
  | .upToDate => none
  | _ => (readRows (landing p) fs).map action

theorem signed_candidate_matches_installed_rows (p : Path) (fs : List Field)
    (action : List Nat → List Nat) (out : List Nat)
    (h : signedInstall p fs action = some out) : signedPreview p fs action = some out := by
  cases p <;> simp only [signedInstall, signedPreview, Option.map_eq_some_iff] at h ⊢
  all_goals first | contradiction | obtain ⟨vs, landed, eq⟩ := h
  all_goals exact ⟨vs, conditionalEquivalence _ _ _ landed, eq⟩

def signedRows : List Nat := [1, 1, 3]
theorem signedExample :
    let rows := [Field.mk 0 1 (some 1) true, Field.mk 1 1 (some 1) true]
    let sign := fun xs : List Nat => xs ++ [3]
    signedInstall .fastForward rows sign = some signedRows ∧
    signedPreview .divergent rows sign = some signedRows := by decide

#print axioms signed_candidate_matches_installed_rows
#print axioms signedExample

-- A version contains the value and the incarnation stamp. The ordered
-- lists contain one aspect for a field, the structural record for an edge,
-- the entire authored bundle for lifecycle, and both inputs for derived.
inductive Family where
  | field | edge | lifecycle | derived
  deriving DecidableEq

abbrev Rows := List (Nat × Nat)
structure Question where
  branches : Nat × Nat
  bases : List Nat
  identity : Family × Nat
  target : Rows
  source : Rows
  deriving DecidableEq

-- Key indexes the subject. Identity additionally includes the conflict
-- descriptor (kind, endpoint order and basis, bundle membership).
-- True selects source for rows and the reverse direction for derived pairs.
abbrev Prior := List (Nat × Question × Bool)
structure Entry where
  key : Nat
  question : Question
  prerequisite : Option Bool
  deriving DecidableEq

structure Reviews where
  prior : Prior
  receiving : List Entry
  readable : Bool
  descends : Bool
  deriving DecidableEq

-- Current read authority on both views for each complete decision unit.
abbrev Reader := Nat → Bool

def disclose (a : Reader) (s : Reviews) : Reviews :=
  ⟨s.prior.filter (fun p => a p.1), s.receiving.filter (fun e => a e.key),
    s.readable, s.readable && s.descends⟩

def transfer (readable descends : Bool) (old now : Question) (side : Bool) : Option Bool :=
  if old.branches.1 = now.branches.1 ∧ old.bases = now.bases ∧
     (old.branches.2 = now.branches.2 ∨ (readable = true ∧ descends = true)) ∧
     old.identity = now.identity ∧ old.target = now.target ∧ old.source = now.source
  then some side else none

def resolve (readable descends : Bool) (prior : Prior) (e : Entry) : Option Bool :=
  match e.prerequisite with
  | some own => some own
  | none => (prior.lookup e.key).bind fun (old, side) => transfer readable descends old e.question side

-- A tagged stream in receiving order. None is a reopened handle, some
-- is a receiving choice. Withheld questions emit neither.
abbrev Answer := Nat × Family × Option Bool

def carry (a : Reader) (s : Reviews) : List Answer :=
  s.receiving.filterMap fun e =>
    if a e.key then some (e.key, e.question.identity.1, resolve s.readable s.descends s.prior e) else none

-- A target decision keeps the existing cells. A source decision writes
-- the incoming cells. New commit stamps are not part of the semantic row.
def install (q : Question) (side : Bool) : List Nat :=
  if side then q.source.map Prod.fst else q.target.map Prod.fst

def approved (q : Question) (side : Bool) : List Nat :=
  (if side then q.source else q.target).map Prod.fst

-- Preserve the scope and both versioned alternatives of the approval,
-- as well as the actual installed value (even for equal-valued choices).
theorem carry_installs_approved_outcome (a : Reader) (s : Reviews)
    (k : Nat) (f : Family) (side : Bool) (h : (k, f, some side) ∈ carry a s) :
    ∃ e ∈ s.receiving, e.key = k ∧ e.question.identity.1 = f ∧ a k = true ∧
      match e.prerequisite with
      | some own => side = own ∧ install e.question side = approved e.question own
      | none => ∃ old, s.prior.lookup k = some (old, side) ∧
          old.branches.1 = e.question.branches.1 ∧ old.bases = e.question.bases ∧
          (old.branches.2 = e.question.branches.2 ∨ (s.readable = true ∧ s.descends = true)) ∧
          old.identity = e.question.identity ∧ old.target = e.question.target ∧
          old.source = e.question.source ∧ install e.question side = approved old side := by
  obtain ⟨e, mem, hit⟩ := List.mem_filterMap.mp h
  split at hit
  · rename_i seen
    simp only [Option.some.injEq, Prod.mk.injEq] at hit
    obtain ⟨rfl, rfl, decision⟩ := hit
    refine ⟨e, mem, rfl, rfl, seen, ?_⟩
    cases own : e.prerequisite with
    | some b =>
      simp [resolve, own] at decision
      subst side
      cases b <;> simp [install, approved]
    | none =>
      cases prior : s.prior.lookup e.key with
      | none => simp [resolve, own, prior] at decision
      | some pair =>
        obtain ⟨old, b⟩ := pair
        simp [resolve, own, prior, transfer] at decision
        refine ⟨old, ?_⟩
        cases b <;> cases side <;> simp [install, approved] at decision ⊢ <;> grind
  · contradiction

theorem unchanged_fork_transfers (old : Question) (source : Nat) (side : Bool) :
    transfer true true old {old with branches := (old.branches.1, source)} side = some side := by
  simp [transfer]

theorem receiver_keeps_prerequisite (a : Reader) (s : Reviews) (e : Entry) (side : Bool)
    (mem : e ∈ s.receiving) (seen : a e.key = true) (own : e.prerequisite = some side) :
    (e.key, e.question.identity.1, some side) ∈ carry a s := by
  exact List.mem_filterMap.mpr ⟨e, mem, by simp [seen, resolve, own]⟩

-- Rebuild each round from its two disjoint parts. The prefix can have
-- arbitrary length. Active questions consult the original review again.
def refresh (a : Reader) (s : Reviews) : List Answer :=
  let earlier := s.receiving.filter fun e => e.prerequisite.isSome
  let active := s.receiving.filter fun e => e.prerequisite.isNone
  carry a {s with receiving := earlier} ++ carry a {s with receiving := active}

theorem refresh_lands_shown_choices (a : Reader) (s : Reviews) :
    (∀ e ∈ s.receiving, ∀ side, a e.key = true → e.prerequisite = some side →
        (e.key, e.question.identity.1, some side) ∈ refresh a s) ∧
    (∀ k f side, (k, f, some side) ∈ refresh a s →
    ∃ e ∈ s.receiving, e.key = k ∧ e.question.identity.1 = f ∧ a k = true ∧
      match e.prerequisite with
      | some own => side = own ∧ install e.question side = approved e.question own
      | none => ∃ old, s.prior.lookup k = some (old, side) ∧
          old.branches.1 = e.question.branches.1 ∧ old.bases = e.question.bases ∧
          (old.branches.2 = e.question.branches.2 ∨ (s.readable = true ∧ s.descends = true)) ∧
          old.identity = e.question.identity ∧ old.target = e.question.target ∧
          old.source = e.question.source ∧ install e.question side = approved old side) := by
  constructor
  · intro e mem side seen own
    apply List.mem_append_left
    exact receiver_keeps_prerequisite a _ e side
      (List.mem_filter.mpr ⟨mem, by simp [own]⟩) seen own
  · intro k f side submitted
    apply carry_installs_approved_outcome a s k f side
    rcases List.mem_append.mp submitted with h | h <;>
      obtain ⟨e, mem, hit⟩ := List.mem_filterMap.mp h <;>
      exact List.mem_filterMap.mpr ⟨e, (List.mem_filter.mp mem).1, hit⟩

#print axioms refresh_lands_shown_choices

private theorem visible_lookup (a : Reader) (p : Prior) (k : Nat) (seen : a k = true) :
    (p.filter (fun x => a x.1)).lookup k = p.lookup k := by
  induction p with
  | nil => rfl
  | cons x xs ih =>
    obtain ⟨j, v⟩ := x
    by_cases eq : k = j
    · subst j
      simp [seen]
    · cases hj : a j <;> simp [hj, List.lookup, beq_eq_false_iff_ne.mpr eq, ih]

private theorem carry_projection (a : Reader) (s : Reviews) :
    carry a s = (disclose a s).receiving.map fun e =>
      (e.key, e.question.identity.1, resolve (disclose a s).readable (disclose a s).descends (disclose a s).prior e) := by
  rcases s with ⟨p, entries, readable, descends⟩
  simp only [carry, disclose]
  induction entries with
  | nil => rfl
  | cons e es ih =>
    cases seen : a e.key with
    | false => simp [seen, ih]
    | true =>
      simp [seen, ih]
      cases readable <;> simp [resolve, transfer, visible_lookup a p e.key seen]

theorem carry_noninterference_from_raw_states (a : Reader) (s t : Reviews)
    (twins : disclose a s = disclose a t) : carry a s = carry a t := by
  rw [carry_projection a s, carry_projection a t, twins]

-- Host fixture: cost (key 0) and x (key 1). A changed cell gets a new
-- stamp. Side codes 0/1/2 mean open/target/source respectively.
def fieldInput (key left right : Nat) : Question :=
  ⟨(1,2), [0], (.field,key), [(left, if left = 1 then 1 else 2)],
    [(right, if right = 2 then 1 else 2)]⟩

def code : Option Bool → Nat
  | none => 0
  | some false => 1
  | some true => 2

-- Current x alternatives, receiver cost choice, returned cost and x
-- decisions, reopened count and landed cost and x (finish open x at source).
abbrev CarryCase := Nat × Nat × Nat × Nat × Nat × Nat × Nat × Nat
-- Price was admitted in the previous round. Finish reopened x at source.
abbrev RefreshCase := Nat × Nat × Nat × Nat
def refreshCases : List RefreshCase := [(1, 2, 0, 1), (9, 2, 1, 2), (1, 8, 1, 8)]

def replayRefresh (v : RefreshCase) : Bool :=
  let (left, right, pending, landed) := v
  let cost := fieldInput 0 1 42
  let x := fieldInput 1 left right
  let s : Reviews := ⟨[(0,cost,true), (1,fieldInput 1 1 2,false)],
    [⟨0,cost,some true⟩, ⟨1,x,none⟩], true, false⟩
  match refresh (fun _ => true) s with
  | [(0,.field,some b), (1,.field,d)] =>
    decide (install cost b = [42] ∧ (if d.isNone then 1 else 0) = pending ∧
      install x (d.getD true) = [landed])
  | _ => false

def carryCases : List CarryCase := [
  (1, 2, 0, 2, 1, 0, 42, 1),
  (9, 2, 0, 2, 0, 1, 42, 2),
  (1, 8, 0, 2, 0, 1, 42, 8),
  (1, 2, 1, 1, 1, 0, 1, 1)]

def replayCarry (v : CarryCase) : Bool :=
  let (l, r, own, c, x, pending, costValue, xValue) := v
  let cost := fieldInput 0 1 42
  let now := fieldInput 1 l r
  let state : Reviews := ⟨[(0,cost,true), (1,fieldInput 1 1 2,false)],
    [⟨0,cost,if own = 1 then some false else none⟩, ⟨1,now,none⟩], true, false⟩
  match carry (fun _ => true) state with
  | [(0,.field,some b), (1,.field,d)] =>
    decide (code (some b) = c ∧ code d = x ∧ (if d.isNone then 1 else 0) = pending ∧
      install cost b = [costValue] ∧ install now (d.getD true) = [xValue])
  | _ => false

-- Source cost, prerequisite flag, reopened x count, emitted choices.
abbrev TwinCase := Nat × Nat × Nat × Nat
def twinCases : List TwinCase := [
  (42, 0, 1, 0),
  (42, 1, 1, 0),
  (1, 0, 1, 0)]

def twin (cost own : Nat) : Reviews :=
  let q := fieldInput 0 1 cost
  let openX : Entry := ⟨1,fieldInput 1 1 2,none⟩
  if cost = 1 then ⟨[], [openX], true, false⟩ else
    ⟨[(0,q,true)], [⟨0,q,if own = 1 then some true else none⟩, openX], true, false⟩

def replayTwin (v : TwinCase) : Bool :=
  let (cost, own, pending, choices) := v
  let a : Reader := fun k => k == 1
  let s := twin cost own
  let out := carry a s
  decide (disclose a s = disclose a (twin 1 0) ∧ out = [(1,.field,none)] ∧
    (out.filter fun x => x.2.2.isNone).length = pending ∧
    (out.filter fun x => x.2.2.isSome).length = choices)

-- Earlier side, receiver prerequisite, winning policy (1 allow, 2 deny).
abbrev DerivedCase := Nat × Nat × Nat
def derivedCases : List DerivedCase := [
  (1, 2, 2),
  (2, 1, 1)]

def replayDerived (v : DerivedCase) : Bool :=
  let (prior, own, expected) := v
  let q : Question := ⟨(1,2), [0], (.derived,0), [(1,1)], [(2,1)]⟩
  let s : Reviews := ⟨[(0,q,prior == 2)], [⟨0,q,some (own == 2)⟩], true, false⟩
  match carry (fun _ => true) s with
  | [(0,.derived,some b)] => decide (install q b = [expected])
  | _ => false

-- Shared rules A and B start at 0 and 10. Only the combined movements
-- put them within one unit. Codes 1 and 2 select ascending and descending
-- endpoint IDs. A change to either input reopens the still-present pair.
abbrev EndpointCase := Nat × Nat × Nat × Nat
def endpointCases : List EndpointCase := [
  (5, 6, 1, 1),
  (5, 6, 2, 2),
  (6, 6, 1, 0),
  (5, 5, 2, 0)]

def replayEndpoint (v : EndpointCase) : Bool :=
  let (a, b, prior, expected) := v
  let question := fun x y => Question.mk (1,2) [0] (.derived,1) [(x,1),(10,1)] [(0,1),(y,1)]
  let s : Reviews := ⟨[(0,question 5 6,prior == 2)], [⟨0,question a b,none⟩], true, false⟩
  match carry (fun _ => true) s with
  | [(0,.derived,answer)] => decide (code answer = expected)
  | _ => false

-- Fork point relative to the reviewed head, branch history authority,
-- and decision code. Both forks share the same conflict and base.
abbrev ForkCase := Nat × Nat × Nat
def forkCases : List ForkCase := [
  (1, 1, 2),
  (0, 1, 0),
  (1, 0, 0),
  (0, 0, 0)]

def replayFork (v : ForkCase) : Bool :=
  let (afterHead, access, expected) := v
  let old := fieldInput 1 1 2
  let now := {old with branches := (1,3)}
  let s : Reviews := ⟨[(1,old,true)], [⟨1,now,none⟩], access == 1, afterHead == 1⟩
  let a : Reader := fun _ => true
  match carry a s with
  | [(1,.field,d)] => decide (code d = expected ∧
      (access = 0 → disclose a s = disclose a {s with descends := !s.descends}))
  | _ => false

theorem carry_vectors : refreshCases.all replayRefresh = true ∧
    forkCases.all replayFork = true ∧
    carryCases.all replayCarry = true ∧ twinCases.all replayTwin = true ∧
    derivedCases.all replayDerived = true ∧ endpointCases.all replayEndpoint = true := by
  decide


structure ReferenceInput where
  origin : Nat
  life : Nat
  prerequisites : List Nat
  deriving DecidableEq

def carryReference (a b : ReferenceInput) (left right : Bool) :=
  left && right && decide (a.origin = b.origin ∧ a.life = b.life ∧ a.prerequisites = b.prerequisites)

theorem reference_carry (a b : ReferenceInput) (left right : Bool) :
    carryReference a b left right = true ↔ left = true ∧ right = true ∧ a = b := by
  cases a; cases b; simp [carryReference, and_assoc]

structure Import where
  requested : Nat
  address : Nat
  source : Nat
  target : Nat
  inverse : Option Nat
  fresh : Bool
  deriving DecidableEq

def transport (i : Import) : Option Nat :=
  if i.requested = i.address ∧ (i.source = i.target ∨
     (i.fresh = true ∧ i.inverse = some i.source)) then some i.target else none

theorem import_preserves_binding (i : Import) (v : Nat) (h : transport i = some v) :
    i.requested = i.address ∧ v = i.target ∧
      (i.source = v ∨ (i.fresh = true ∧ i.inverse = some i.source)) := by
  unfold transport at h
  split at h <;> grind

def previewReferences (rows : List Import) := rows.mapM transport
def landReferences (rows : List Import) :=
  if rows.all (fun i => (transport i).isSome) then some (rows.map Import.target) else none

theorem preview_equals_landing (rows : List Import) :
    previewReferences rows = landReferences rows := by
  induction rows with
  | nil => rfl
  | cons i tail ih =>
    unfold previewReferences at *
    rw [List.mapM_cons, ih]
    cases h : transport i with
    | none => simp [landReferences,h]
    | some v =>
      have hv := (import_preserves_binding i v h).2.1
      simp [landReferences,h,hv]
      split <;> rfl

theorem reference_landing (rows : List Import) (ids : List Nat)
    (ok : landReferences rows = some ids) :
    ids = rows.map Import.target ∧ ∀ i ∈ rows, i.requested = i.address := by
  unfold landReferences at ok
  split at ok
  · rename_i admitted
    refine ⟨(Option.some.inj ok).symm, ?_⟩
    intro i mem
    obtain ⟨v,h⟩ := Option.isSome_iff_exists.mp (List.all_eq_true.mp admitted i mem)
    exact (import_preserves_binding i v h).1
  · contradiction

def referenceVector : List Nat := [1,0,0]
def imported : Import := ⟨7,7,2,1,some 2,true⟩
theorem reference_cases : [imported,{imported with address := 8},{imported with fresh := false}].map
    (fun i => (transport i).getD 0) = referenceVector := by decide

structure Candidate where
  basis : Nat × Nat
  choices : List Nat
  action : Nat
  rows : List Nat
deriving DecidableEq

def sealCandidate (c : Candidate) := (c.basis, c.choices, c.action, c.rows)

def publishCandidate (vote staged : Candidate) (current : Nat × Nat) :=
  if sealCandidate staged = sealCandidate vote ∧ current = staged.basis then
    some staged
  else none

theorem candidate_inspect_vote_land_identity (seen staged : Candidate) (current : Nat × Nat) :
    publishCandidate seen staged current =
      if staged = seen ∧ current = seen.basis then some seen else none := by
  cases seen
  cases staged
  simp only [publishCandidate, sealCandidate, Prod.mk.injEq, Candidate.mk.injEq]
  split <;> split <;> grind

def sampleCandidate : Candidate := ⟨(1, 1), [0, 1], 3, [1, 1, 3]⟩
def identityCases : List Nat := [1, 0, 0, 0]
theorem identity_cases :
    let c := sampleCandidate
    [publishCandidate c c (1, 1), publishCandidate c {c with action := 4} (1, 1),
     publishCandidate c c (2, 1), publishCandidate c c (1, 2)].map
      (fun result => if result.isSome then 1 else 0) = identityCases := by decide

end MergeCandidate
