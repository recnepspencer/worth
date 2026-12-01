import SemanticGit.MergeAlgebra.Field

/-!
# What a caller is not shown changes nothing it sees (`DiffNonInterference`)



proof-mirror: crates/worth-merge-algebra/src/disclosure.rs:15-32 sha256:90cc437a64d032ea41f3b5873486b68028f4d54d3f030f3b6c2717f9a23504f3
proof-mirror: crates/worth-merge-algebra/src/disclosure.rs:34-63 sha256:91a696a8f58dd9934616ccc384e08f55af406fa1310b51a8202695f269e80ed2
proof-mirror: crates/worth-merge-algebra/src/disclosure.rs:75-93 sha256:d2541f1378895f51498cf5a82642d39773e0769f76c7b8d2a72645bd81e6ed6e
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/disclosure.rs:137-172 sha256:cb8fc6f384cb129c95ee1ec56c06d2a2a1867f7046961277f0833b6f41264456
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/disclosure.rs:194-281 sha256:a6cf0fc9a06ed624ca2ebfff469410a32cc4978779f0458f9972aaee3fd913b2
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:118-134 sha256:d5d957bffdb8c576086feb610fd675f51fed4fc15beb635fe055acfabbe7888a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:136-160 sha256:69cffd970b5e2d94447eb71f6a889d8e6c033eccba095dc46972050c5d266d70
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:240-304 sha256:7a295dc0cace2c4fad3730a997df4cb2c6ff60654540b7a68968b562e1b69fd4
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/diff.rs:102-157 sha256:eb65ba0db4fecee7eef64c78b906194ba713b8ccb43164bdb3decabca0c1826f
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/diff.rs:65-76 sha256:655efa89ffc2582f3dcc356481cdd3ac832e9f98ef4058ef8fb46923f7e7e897
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/mod.rs:278-349 sha256:b228501947e6410c1ec03faff5cf76cd6cbb666c31b7681cd441b1c6ea22a235
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/mod.rs:353-392 sha256:5ea872db7cae71eaf5740256c6e7c89517c3163360da8bf1e55cdfc973b1019e
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/mod.rs:160-180 sha256:3f243a5f5b0a80319e143f93b62aaec6c9cfa2744bd12e45ca6ca115ad566ea1
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/entity_draft.rs:164-189 sha256:8571b32020e0705f1e6d68743e7531aeae35abcb37da16c5d285b132409a4b57
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/entity_draft.rs:191-258 sha256:0586b5fe363a0b7d1724fd5e34683ec8adf0d8aa8d09183d0ef014b0e625de5d
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/resolution.rs:71-122 sha256:15f8139fd57a6e27d23c81a851c2da247fb915710012ff5893eed76edfe0fc75
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/explained.rs:122-130 sha256:980ffc059b515734b1b13919dfdf94c66477c6cc6b7f73cd70de3d82d9df3b30

Models the predeclared scope gate and the visible classification
(`crates/worth-merge-algebra/src/disclosure.rs`), over records read through a
projection and commits whose touches are read through the same one
(`records.rs`, `regions.rs` and `disclosure.rs` of `branch_merge`). Records a
principal's reach withholds from the projection are `RebacMergeSoundness`'s. A workflow's
records are of no declared scope, so a scope is shown none of them. Both heads are
reconciled by the proved `reconcileField`, whatever each subject's policy.

* `diff_non_interference`, `preview_non_interference`: two worlds alike in every
  declared subject give one transcript: gate, every page, every cursor, and which
  answer is given.
* `equal_tip_is_hidden_only_edit`: a world whose tips are one commit and a world
  whose source has only hidden edits both answer that there is nothing to do.
* `reported_resolved_none`, `resolve_settles_only_both_modified`,
  `reported_resolved_alike`: a scope is shown no resolution, a chosen side decides
  only a field both heads changed, and a resolved whole preview still reads only
  the subjects it names.
* `gate_reads_no_world`: the refusal is a function of the two scopes.
* `static_refusal_reads_no_world`: what the schema, the programs and the declared
  policies refuse, they refuse of every world alike.
* `scoped_terms_alike`, `raw_terms_leak`: what a counter adds up from is read since the
  first of its bases, whose order is of every commit. A scope is shown none of it.
* `withheld_rows_leak`, `footprint_gate_leaks`, `raw_tips_leak`,
  `tips_before_refusals_leak`: M6a, M6b, raw tip comparison and a tip comparison
  made before the static refusals each tell apart two worlds that are alike in every
  shown subject.
-/
namespace SemanticGit.DiffNonInterference

open SemanticGit.MergeAlgebra

/-- Rust `Disclosure`. -/
inductive Disclosure where
  | admitted
  | insufficient
deriving DecidableEq, Repr

/-- Rust `discloses`. -/
def discloses (declared : List Nat) (subject : Nat) : Bool := declared.contains subject

/-- Rust `check_predeclared`. -/
def checkPredeclared (declared granted : List Nat) : Disclosure :=
  if declared.all (discloses granted) then .admitted else .insufficient

/-- Rust `VisibleAnswer`. -/
inductive Answer where
  | alreadyCurrent
  | decided
deriving DecidableEq, Repr

/-- Rust `classify_visible`. -/
def classifyVisible (whole unchanged : Bool) (reported : Nat) : Answer :=
  if unchanged || (!whole && reported == 0) then .alreadyCurrent else .decided


/-- One product: what every subject is at a base and on two heads, as the sides a
merge of it has, which subjects the commits of each head touched, and whether the two
heads are one commit. -/
structure World where
  sides : Nat → Sides
  targetTouched : List Nat
  sourceTouched : List Nat
  oneTip : Bool

/-- Heads that are one commit hold one value of everything, and neither has commits
the other lacks. -/
def World.Sound (w : World) : Prop :=
  w.oneTip = true → w.targetTouched = [] ∧ w.sourceTouched = []

/-- Rust `Projection::shows_touch`: a touch of anything not shown is no touch. -/
def shownTouches (declared touched : List Nat) : List Nat :=
  touched.filter (discloses declared)

/-- A subject some commit of either head touched, as far as it is shown. -/
def isTouched (w : World) (declared : List Nat) (subject : Nat) : Bool :=
  (shownTouches declared w.targetTouched).contains subject ||
    (shownTouches declared w.sourceTouched).contains subject

/-- One reported change of one subject, in declaration order. -/
structure Change where
  subject : Nat
  before : Option (List Nat)
  after : Option (List Nat)
deriving DecidableEq, Repr

/-- Rust `DiffBasis::between`. -/
def diff (declared : List Nat) (w : World) : List Change :=
  declared.filterMap fun subject =>
    let sides := w.sides subject
    if isTouched w declared subject && sides.target != sides.source then
      some ⟨subject, sides.target, sides.source⟩
    else none

/-- Rust `WorthQuerySemanticDiff::page`: the changes and where the next starts. -/
def page (changes : List Change) (start limit : Nat) : List Change × Option Nat :=
  ((changes.drop start).take limit,
    if start + limit < changes.length then some (start + limit) else none)

/-- Everything a caller can read of a diff. -/
structure DiffTranscript where
  refused : Bool
  pages : List (List Change × Option Nat)
deriving DecidableEq, Repr

def diffTranscript (declared granted : List Nat) (asked : List (Nat × Nat)) (w : World) :
    DiffTranscript :=
  match checkPredeclared declared granted with
  | .insufficient => ⟨true, []⟩
  | .admitted => ⟨false, asked.map fun (start, limit) => page (diff declared w) start limit⟩

/-- What a preview reports of one subject. -/
structure Report where
  subject : Nat
  outcome : Outcome
deriving DecidableEq, Repr

/-- Whether an outcome is a change of the target, or a conflict, and not what it has. -/
def reports (sides : Sides) : Outcome → Bool
  | .target => false
  | .source => sides.source != sides.target
  | _ => true

def reported (policy : Nat → Policy) (declared : List Nat) (w : World) : List Report :=
  declared.filterMap fun subject =>
    let sides := w.sides subject
    let outcome := reconcileField sides (policy subject)
    if isTouched w declared subject && reports sides outcome then some ⟨subject, outcome⟩
    else none

/-- What the installed schema and programs refuse of every merge. -/
inductive StaticRefusal where
  | namingMergeNotYetAdmitted
  | programMismatch
  | policyNotInstalled
deriving DecidableEq, Repr

/-- Everything a caller can read of a preview. -/
inductive PreviewTranscript where
  | refused
  | refusedStatically (cause : StaticRefusal)
  | alreadyCurrent
  | preview (reports : List Report)
deriving DecidableEq, Repr

/-- Rust `decide` under a scope, past its static refusals: the equal-commit shortcut,
then the draft, then the classification by what is shown. -/
def preview (policy : Nat → Policy) (declared : List Nat) (w : World) : PreviewTranscript :=
  if w.oneTip then .alreadyCurrent
  else
    let shown := reported policy declared w
    let unchanged := (shownTouches declared w.sourceTouched).isEmpty
    match classifyVisible false unchanged shown.length with
    | .alreadyCurrent => .alreadyCurrent
    | .decided => .preview shown

/-- The gate, then what is refused of every world, then the world. -/
def previewTranscript (static : Option StaticRefusal) (policy : Nat → Policy)
    (declared granted : List Nat) (w : World) : PreviewTranscript :=
  match checkPredeclared declared granted, static with
  | .insufficient, _ => .refused
  | .admitted, some cause => .refusedStatically cause
  | .admitted, none => preview policy declared w

/-- Two worlds that differ only in what the scope does not name: every named subject
has the same values and was touched alike. -/
structure Paired (declared : List Nat) (a b : World) : Prop where
  sides : ∀ s ∈ declared, a.sides s = b.sides s
  target : ∀ s ∈ declared, (s ∈ a.targetTouched ↔ s ∈ b.targetTouched)
  source : ∀ s ∈ declared, (s ∈ a.sourceTouched ↔ s ∈ b.sourceTouched)

theorem mem_shown {declared touched : List Nat} {s : Nat} :
    s ∈ shownTouches declared touched ↔ s ∈ touched ∧ s ∈ declared := by
  simp [shownTouches, discloses, List.mem_filter]

theorem touched_alike {declared : List Nat} {a b : World} (pair : Paired declared a b)
    {s : Nat} (hs : s ∈ declared) : isTouched a declared s = isTouched b declared s := by
  have t := pair.target s hs
  have u := pair.source s hs
  simp only [isTouched, List.contains_eq_mem, mem_shown, hs, and_true, t, u]

theorem shown_empty_alike {declared x y : List Nat}
    (alike : ∀ s ∈ declared, (s ∈ x ↔ s ∈ y)) :
    (shownTouches declared x).isEmpty = (shownTouches declared y).isEmpty := by
  have empty : ∀ touched : List Nat,
      (shownTouches declared touched).isEmpty = true ↔ ∀ s ∈ declared, s ∉ touched := by
    intro touched
    rw [List.isEmpty_iff, List.eq_nil_iff_forall_not_mem]
    constructor
    · intro h s hs ht; exact h s (mem_shown.mpr ⟨ht, hs⟩)
    · intro h s hs; exact h s (mem_shown.mp hs).2 (mem_shown.mp hs).1
  rw [Bool.eq_iff_iff, empty, empty]
  constructor
  · intro h s hs hy; exact h s hs ((alike s hs).mpr hy)
  · intro h s hs hx; exact h s hs ((alike s hs).mp hx)

theorem filterMap_alike {β : Type} (f g : Nat → Option β) :
    ∀ (l : List Nat), (∀ s ∈ l, f s = g s) → l.filterMap f = l.filterMap g
  | [], _ => rfl
  | s :: rest, h => by
    have tail := filterMap_alike f g rest fun x hx => h x (List.mem_cons_of_mem _ hx)
    simp only [List.filterMap_cons, h s List.mem_cons_self, tail]

theorem diff_alike {declared : List Nat} {a b : World} (pair : Paired declared a b) :
    diff declared a = diff declared b := by
  refine filterMap_alike _ _ declared fun s hs => ?_
  simp only [pair.sides s hs, touched_alike pair hs]

/-- `DiffNonInterference` of a diff: the gate, every page of every size and every
cursor. -/
theorem diff_non_interference {declared : List Nat} (granted : List Nat)
    (asked : List (Nat × Nat)) {a b : World} (pair : Paired declared a b) :
    diffTranscript declared granted asked a = diffTranscript declared granted asked b := by
  unfold diffTranscript
  rw [diff_alike pair]

theorem reported_alike {policy : Nat → Policy} {declared : List Nat} {a b : World}
    (pair : Paired declared a b) : reported policy declared a = reported policy declared b := by
  refine filterMap_alike _ _ declared fun s hs => ?_
  simp only [pair.sides s hs, touched_alike pair hs]

theorem untouched_reports_nothing {policy : Nat → Policy} {declared : List Nat} {w : World}
    (target : ∀ s ∈ declared, s ∉ w.targetTouched)
    (source : ∀ s ∈ declared, s ∉ w.sourceTouched) : reported policy declared w = [] := by
  unfold reported
  rw [List.filterMap_eq_nil_iff]
  intro s hs
  have : isTouched w declared s = false := by
    simp [isTouched, mem_shown, target s hs, source s hs]
  simp [this]

/-- The shortcut answers what the classification would. -/
theorem preview_classifies {policy : Nat → Policy} {declared : List Nat} {w : World}
    (sound : w.Sound) :
    preview policy declared w =
      match classifyVisible false (shownTouches declared w.sourceTouched).isEmpty
        (reported policy declared w).length with
      | .alreadyCurrent => .alreadyCurrent
      | .decided => .preview (reported policy declared w) := by
  unfold preview
  split
  · rename_i tip
    obtain ⟨_, source⟩ := sound tip
    simp [source, shownTouches, classifyVisible]
  · rfl

/-- `DiffNonInterference` of a preview, its answer included. -/
theorem preview_non_interference {policy : Nat → Policy} {declared : List Nat}
    (static : Option StaticRefusal) (granted : List Nat) {a b : World}
    (pair : Paired declared a b) (soundA : a.Sound) (soundB : b.Sound) :
    previewTranscript static policy declared granted a =
      previewTranscript static policy declared granted b := by
  unfold previewTranscript
  rw [preview_classifies soundA, preview_classifies soundB, reported_alike pair,
    shown_empty_alike pair.source]

/-- Rust `WorthQueryResolvedSide`. -/
inductive Side where
  | target
  | source
deriving DecidableEq, Repr

/-- Rust `EntityDraft::fields` with `WorthQueryMergeResolutions`: a field both heads
changed is decided by the side chosen for it; every other outcome stands. -/
def resolve (chosen : Option Side) : Outcome → Outcome
  | .bothModified =>
    match chosen with
    | some .target => .target
    | some .source => .source
    | none => .bothModified
  | outcome => outcome

/-- What a whole preview reports once `chosen` decided its fields (Rust
`preview_resolved_merge`). -/
def reportedResolved (chosen : Nat → Option Side) (policy : Nat → Policy)
    (declared : List Nat) (w : World) : List Report :=
  declared.filterMap fun subject =>
    let sides := w.sides subject
    let outcome := resolve (chosen subject) (reconcileField sides (policy subject))
    if isTouched w declared subject && reports sides outcome then some ⟨subject, outcome⟩
    else none

theorem resolve_none (outcome : Outcome) : resolve none outcome = outcome := by
  cases outcome <;> rfl

/-- Rust `preview_branch_merge` and `preview_merge_within` pass
`WorthQueryMergeResolutions::NONE`: a scope is shown no resolution, so it answers
exactly what `reported` does, and `preview_non_interference` covers it. -/
theorem reported_resolved_none (policy : Nat → Policy) (declared : List Nat) (w : World) :
    reportedResolved (fun _ => none) policy declared w = reported policy declared w := by
  simp only [reportedResolved, reported, resolve_none]

/-- A chosen side settles only a field both heads changed: no refusal and no other
kind of conflict is ever decided by a resolution. -/
theorem resolve_settles_only_both_modified (chosen : Option Side) (outcome : Outcome)
    (other : outcome ≠ .bothModified) : resolve chosen outcome = outcome := by
  cases outcome <;> simp_all [resolve]

/-- A resolved preview is still a function of the subjects it reads. -/
theorem reported_resolved_alike {chosen : Nat → Option Side} {policy : Nat → Policy}
    {declared : List Nat} {a b : World} (pair : Paired declared a b) :
    reportedResolved chosen policy declared a = reportedResolved chosen policy declared b := by
  refine filterMap_alike _ _ declared fun s hs => ?_
  simp only [pair.sides s hs, touched_alike pair hs]

/-- One commit on both heads, and a source with only hidden edits: neither has
anything to do, and nothing tells them apart. -/
theorem equal_tip_is_hidden_only_edit {policy : Nat → Policy} {declared granted : List Nat}
    {equal edited : World} (tip : equal.oneTip = true) (sound : equal.Sound)
    (apart : edited.oneTip = false)
    (hidden : ∀ s ∈ declared, s ∉ edited.sourceTouched)
    (admitted : checkPredeclared declared granted = .admitted) :
    previewTranscript none policy declared granted equal = .alreadyCurrent ∧
      previewTranscript none policy declared granted edited = .alreadyCurrent := by
  constructor
  · have := (sound tip).2
    simp [previewTranscript, admitted, preview, tip]
  · have empty : shownTouches declared edited.sourceTouched = [] := by
      rw [List.eq_nil_iff_forall_not_mem]
      intro s hs
      exact hidden s (mem_shown.mp hs).2 (mem_shown.mp hs).1
    simp [previewTranscript, admitted, preview, apart, empty, classifyVisible]

/-- The gate admits exactly a scope the grant covers. -/
theorem gate_admits_iff (declared granted : List Nat) :
    checkPredeclared declared granted = .admitted ↔ ∀ s ∈ declared, s ∈ granted := by
  simp [checkPredeclared, discloses, List.all_eq_true]

/-- A scope beyond the grant is refused in every world alike. -/
theorem gate_reads_no_world {static : Option StaticRefusal} {policy : Nat → Policy}
    {declared granted : List Nat} (asked : List (Nat × Nat)) (beyond : checkPredeclared declared granted = .insufficient)
    (a b : World) :
    diffTranscript declared granted asked a = diffTranscript declared granted asked b ∧
      previewTranscript static policy declared granted a = .refused ∧
      previewTranscript static policy declared granted b = .refused := by
  simp [diffTranscript, previewTranscript, beyond]

/-- A static refusal is of every world alike, one tip or two. -/
theorem static_refusal_reads_no_world {cause : StaticRefusal} {policy : Nat → Policy}
    {declared granted : List Nat} (admitted : checkPredeclared declared granted = .admitted)
    (a b : World) :
    previewTranscript (some cause) policy declared granted a = .refusedStatically cause ∧
      previewTranscript (some cause) policy declared granted b = .refusedStatically cause := by
  simp [previewTranscript, admitted]

/-- Rust `EntityDraft::decision`: what a counter adds up from, where the whole product
is shown. `ordered` is what each base adds up from, in the order of the bases. -/
def counterTerms (whole : Bool) (ordered : List (List Nat)) : Option (List Nat) :=
  if whole then ordered.head? else none

/-- Two worlds that order their bases apart show one preview of a counter. -/
theorem scoped_terms_alike (a b : List (List Nat)) :
    counterTerms false a = counterTerms false b := rfl

/-! ## What each shortcut would tell -/

theorem raw_terms_leak :
    counterTerms true [[3], [5]] ≠ counterTerms true [[5], [3]] := by decide

/-- A field both heads hold alike, or the source alone changed. -/
def field (target source : Nat) : Sides :=
  ⟨some [0], some [target], some [source], 0, [], [], 0, 0, [], .conflict, .conflict⟩

/-- The source changed the shown subject 0. Subject 1 is hidden. -/
def alike : World := ⟨fun s => if s = 0 then field 0 5 else field 0 0, [], [0], false⟩
/-- And in this world a hidden subject too. -/
def hidden : World := ⟨fun s => if s = 0 then field 0 5 else field 0 7, [], [1, 0], false⟩
/-- One commit on both heads. -/
def still : World := ⟨fun _ => field 0 0, [], [], true⟩
/-- Only a hidden edit on the source. -/
def moved : World := ⟨fun s => if s = 1 then field 0 7 else field 0 0, [], [1], false⟩

theorem alike_paired : Paired [0] alike hidden ∧ Paired [0] still moved := by
  constructor <;> constructor <;> simp [alike, hidden, still, moved]

/-- M6a: one row per changed hidden subject. -/
def withheldRows (declared : List Nat) (w : World) : List Change × Nat :=
  (diff declared w, (w.sourceTouched.filter fun s => !discloses declared s).length)

theorem withheld_rows_leak : withheldRows [0] alike ≠ withheldRows [0] hidden := by
  decide

/-- M6b: a gate on what the commits touched instead of on what was declared. -/
def footprintGate (granted : List Nat) (w : World) : Disclosure :=
  checkPredeclared w.sourceTouched granted

theorem footprint_gate_leaks : footprintGate [0] alike ≠ footprintGate [0] hidden := by
  decide

/-- Nothing to do only where the two heads are one commit. -/
def rawTips (policy : Nat → Policy) (declared : List Nat) (w : World) : PreviewTranscript :=
  if w.oneTip then .alreadyCurrent else .preview (reported policy declared w)

theorem raw_tips_leak :
    rawTips (fun _ => .failOnConflict) [0] still ≠ rawTips (fun _ => .failOnConflict) [0] moved ∧
      previewTranscript none (fun _ => .failOnConflict) [0] [0] still =
        previewTranscript none (fun _ => .failOnConflict) [0] [0] moved := by
  decide

/-- The tips compared first: a world whose tips are one commit is never refused. -/
def tipsBeforeRefusals (cause : StaticRefusal) (w : World) : PreviewTranscript :=
  if w.oneTip then .alreadyCurrent else .refusedStatically cause

theorem tips_before_refusals_leak :
    tipsBeforeRefusals .namingMergeNotYetAdmitted still ≠
      tipsBeforeRefusals .namingMergeNotYetAdmitted moved := by
  decide

end SemanticGit.DiffNonInterference
