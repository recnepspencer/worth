/- Assumptions & Code-Path Map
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
Carry guarantees: carry_only_same_question and carry_reveals_no_hidden_conflict.
  Each Repair is one receiving question paired with the prior answer for
  its subject, if any. The reader and home are checked by MergeReview::carry.
  Naturals abstract exact keys, ordered branch IDs, frontier IDs, cells
  and stamps. Visibility is the result of the live ReadView checks.
  Mutants weaken subject, base or bundle matching, disclose a withheld
  question, or omit a family. carry_vectors and changed_question_reopens
  witness transfer, new and withheld questions and changed inputs.
Modeled Rust paths:
  - crates/worth-query-host/src/session/review/carry.rs (MergeReview::carry)
  - crates/worth-query-host/src/session/review.rs (visible, decision)
  - crates/worth-relational/src/view/merge_question.rs (ReadView::same_merge_row,
    ReadView::same_derived_inputs)
  - crates/worth-query-host/tests/suite/merge_review_drafts/decisions.rs::a_repair_reopens_one_of_three_and_each_save_replaces_the_review_and_choices
  - crates/worth-query-host/tests/suite/merge_review_rights.rs::a_revoked_field_and_an_absent_dispute_leave_the_same_open_questions
  - crates/worth-home/src/replay/plan.rs (Home::plan_replay)
  - crates/worth-home/src/merging.rs (Home::three_way_on)
  - crates/worth-home/src/session.rs (Submission::decide)
  - crates/worth-query-host/src/session/log.rs (CommitRecord::replayed_from)
  - crates/worth-query-host/tests/suite/reviewed_revert.rs
  - crates/worth-home/tests/suite/counter_replays.rs
  - crates/worth-home/src/merge_preview.rs (Home::reviewed)
  - crates/worth-home/src/blind.rs (Home::unseen_kept)
  - crates/worth-home/src/merging/landing.rs
  - crates/worth-query-host/src/session/review.rs (MergeReview::with_candidate)
Unmodeled Rust paths:
  Authorization, settlement internals, release races and persistence are
  premises or independent runtime checks. An actual landing can refuse for
  additional reasons. The Workshop court executes the vectors below.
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

structure Question where
  family : Family
  entity : Nat
  coordinate : Nat
  branches : Nat × Nat
  bases : List Nat
  target : List (Nat × Nat)
  source : List (Nat × Nat)
  deriving DecidableEq

structure Repair where
  current : Question
  earlier : Option (Question × Bool)
  visible : Bool

def sameQuestion (old now : Question) : Prop :=
  old.family = now.family ∧ old.entity = now.entity ∧ old.coordinate = now.coordinate ∧
  old.branches = now.branches ∧ old.bases = now.bases ∧
  old.target = now.target ∧ old.source = now.source

instance (old now : Question) : Decidable (sameQuestion old now) := by
  unfold sameQuestion
  infer_instance

def transfer (r : Repair) : Option Bool := do
  let (old, side) ← r.earlier
  if r.visible ∧ sameQuestion old r.current then some side else none

theorem carry_only_same_question (r : Repair) (side : Bool)
    (h : transfer r = some side) :
    r.visible = true ∧ r.earlier = some (r.current, side) := by
  rcases r with ⟨now, _ | ⟨old, answer⟩, seen⟩
  · contradiction
  · simp [transfer] at h
    obtain ⟨⟨visible, same⟩, rfl⟩ := h
    cases old
    cases now
    simp [sameQuestion] at same
    simp [visible, same]

structure Reopened where
  fields : List Question
  edges : List Question
  lifecycle : List Question
  derived : List Question
  deriving DecidableEq

def reopened (rs : List Repair) : Reopened :=
  let shown := rs.filter Repair.visible
  let pending := fun family => (shown.filter fun r =>
    decide (r.current.family = family) && (transfer r).isNone).map Repair.current
  ⟨pending .field, pending .edge, pending .lifecycle, pending .derived⟩

theorem carry_reveals_no_hidden_conflict (a b : List Repair)
    (twins : a.filter Repair.visible = b.filter Repair.visible) :
    reopened a = reopened b := by
  unfold reopened
  rw [twins]

def sample (f : Family) (key : Nat) : Question :=
  ⟨f, 1, key, (1, 2), [4], [(1, 7), (2, 7)], [(8, 9)]⟩

def changed (q : Question) : Repair :=
  ⟨{q with target := [(1, 7), (3, 8)]}, some (q, true), true⟩

def repairCases : List Repair :=
  let cost := sample .field 1
  let y := sample .field 2
  [⟨cost, some (cost, true), true⟩, ⟨y, some (y, false), true⟩, changed (sample .field 3)]

def hiddenCases : List Repair :=
  [⟨sample .field 1, some (sample .field 1, true), false⟩, ⟨sample .field 3, none, true⟩]

def counts (r : Reopened) := [r.fields.length, r.edges.length, r.lifecycle.length, r.derived.length]

-- The host replays these through public reviews. 0 = open, 1 = target, 2 = source.
def repairVector : List Nat := [2, 1, 0, 1]
def hiddenVector : List Nat := [1, 0, 0, 0]
def observedRepair := (repairCases.map fun r =>
  match transfer r with
  | none => 0
  | some false => 1
  | some true => 2) ++ [(reopened repairCases).fields.length]

theorem carry_vectors : observedRepair = repairVector ∧ counts (reopened hiddenCases) = hiddenVector ∧
    counts (reopened ([Family.field, .edge, .lifecycle, .derived].map fun f =>
      changed (sample f 1))) = [1, 1, 1, 1] := by decide

theorem changed_question_reopens :
    let q := sample .field 1
    let edit := fun now => transfer ⟨now, some (q, true), true⟩
    edit {q with entity := 2} = none ∧ edit {q with bases := [5]} = none ∧
    edit {q with branches := (2, 1)} = none ∧ edit {q with source := [(8, 10)]} = none ∧
    transfer (changed (sample .lifecycle 1)) = none := by decide

end MergeCandidate
