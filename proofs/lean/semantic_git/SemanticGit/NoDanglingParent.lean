/-!
# `NoDanglingParent` (Inv 12)

A fork shares its Home's World history, so promoting it merges the fork head
into the destination branch as the merge's second parent, in the
destination's own history catalog, before the promotion's landing is
recorded. The catalog admits a commit only over installed parents: its
mainline parent gains a descendant dependency and each commit it merges or
patches gains a keeper. Reclamation skips a protected commit, one with a
dependent, and a kept one; folding an interior commit into its sole child
skips a kept commit and never folds into a merge. So discarding the fork and
compacting history never removes a parent of an installed commit: the
promoted head stays locally reachable from the destination.

proof-mirror: crates/worth-runtime-world/src/history/catalog/admission.rs:175-180 sha256:8707b9440df42599ad818da9fe339acd8eaf17cc49bf2c501aa06a907792b53b
proof-mirror: crates/worth-runtime-world/src/history/catalog.rs:374-384 sha256:64f18a058b56b32235ab02db59dca0e9fb602ffabdb8c4736ada3dc0240a1e4c
proof-mirror: crates/worth-runtime-world/src/history/catalog/support.rs:183-194 sha256:d70c48c74046591dcb50294968f046af370e11ffec795ae9f56da64fffb107c7
proof-mirror: crates/worth-runtime-world/src/history/catalog/support.rs:219-231 sha256:687d10cf0f9618aa429de763481d62f38faa4b68fbc1c7d166d13030ff76e00a
proof-mirror: crates/worth-runtime-world/src/history/catalog/history_retirement/interior.rs:48-63 sha256:af583d463c6b559a0167014f610718211a242413846ff1bd13244c8911a46c3d
proof-mirror: crates/worth-runtime-world/src/history/catalog/history_retirement/durable.rs:93-103 sha256:c6584bc5745b6823043c55873a9a921fa28f810da6ff268abfd3f8b110d3295b
proof-mirror: crates/worth-runtime-world/src/history/catalog/reachability/record.rs:34-38 sha256:383476ba60d94d580e535740bcbdc6397c2a190e86604d9602f0c07cb96a6e20
proof-mirror: crates/worth-runtime-world/src/history/catalog/reachability/installed_children.rs:75-89 sha256:56e0ed9a932bb1064c09d8319ad4eae30cd179520df64e9efbd32b070d2acb46
proof-mirror: crates/worth-runtime-world/src/history/parentage/ancestry.rs:106-116 sha256:029b0886299dddcd164cf2532ccefd1ae3c94b6891ab3a8774f98aa58570baa5
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/promotion/import.rs:100-166 sha256:0f3d69c578d032292fa6f3f31edd698071369a4bb1621378e2472e26be44cfd7
-/

namespace SemanticGit.NoDanglingParent

/-- One history catalog: the installed commits, each commit's mainline parent
and the commit it merged, and the direct protections on each. -/
structure Catalog where
  installed : List Nat
  mainline : Nat → Option Nat
  merged : Nat → Option Nat
  protections : Nat → Nat

def put {α : Type} (map : Nat → α) (key : Nat) (value : α) : Nat → α :=
  fun at_ => if at_ = key then value else map at_

/-- Installed commits whose mainline parent is `commit`. -/
def Catalog.dependents (catalog : Catalog) (commit : Nat) : List Nat :=
  catalog.installed.filter fun child => catalog.mainline child = some commit

/-- `is_kept`: an installed commit merged `commit`. -/
def Catalog.kept (catalog : Catalog) (commit : Nat) : Bool :=
  catalog.installed.any fun keeper => catalog.merged keeper = some commit

def parentInstalled (parent : Option Nat) (installed : List Nat) : Bool :=
  match parent with
  | none => true
  | some commit => installed.contains commit

/-- Admission: a fresh commit over installed parents only. -/
def Catalog.install (catalog : Catalog) (commit : Nat) (mainline merged : Option Nat) : Catalog :=
  if !catalog.installed.contains commit && parentInstalled mainline catalog.installed &&
      parentInstalled merged catalog.installed then
    { catalog with
      installed := commit :: catalog.installed
      mainline := put catalog.mainline commit mainline
      merged := put catalog.merged commit merged }
  else catalog

def Catalog.protect (catalog : Catalog) (commit : Nat) : Catalog :=
  { catalog with protections := put catalog.protections commit (catalog.protections commit + 1) }

/-- A protection released: a branch head let go, or a fork discarded. -/
def Catalog.release (catalog : Catalog) (commit : Nat) : Catalog :=
  { catalog with protections := put catalog.protections commit (catalog.protections commit - 1) }

/-- `reclaim_batch` for one candidate. -/
def Catalog.reclaim (catalog : Catalog) (commit : Nat) : Catalog :=
  if catalog.protections commit = 0 && catalog.dependents commit = [] && !catalog.kept commit then
    { catalog with installed := catalog.installed.filter (· ≠ commit) }
  else catalog

/-- Interior retirement: fold an unprotected, unkept commit into its sole
child, unless either is a merge. -/
def Catalog.fold (catalog : Catalog) (commit : Nat) : Catalog :=
  match catalog.dependents commit with
  | [child] =>
    if catalog.protections commit = 0 && !catalog.kept commit &&
        catalog.merged commit = none && catalog.merged child = none then
      { catalog with
        installed := catalog.installed.filter (· ≠ commit)
        mainline := put catalog.mainline child (catalog.mainline commit) }
    else catalog
  | _ => catalog

inductive Op where
  | install (commit : Nat) (mainline merged : Option Nat)
  | protect (commit : Nat)
  | release (commit : Nat)
  | reclaim (commit : Nat)
  | fold (commit : Nat)

def Catalog.step (catalog : Catalog) : Op → Catalog
  | .install commit mainline merged => catalog.install commit mainline merged
  | .protect commit => catalog.protect commit
  | .release commit => catalog.release commit
  | .reclaim commit => catalog.reclaim commit
  | .fold commit => catalog.fold commit

/-- Every parent of every installed commit is installed. -/
def Closed (catalog : Catalog) : Prop :=
  ∀ commit ∈ catalog.installed,
    (∀ parent, catalog.mainline commit = some parent → parent ∈ catalog.installed) ∧
      (∀ parent, catalog.merged commit = some parent → parent ∈ catalog.installed)

theorem installedIn_mem (parent : Option Nat) (installed : List Nat) (commit : Nat)
    (within : parentInstalled parent installed = true) (named : parent = some commit) :
    commit ∈ installed := by
  subst named; simpa [parentInstalled] using within

theorem install_closed (catalog : Catalog) (commit : Nat) (mainline merged : Option Nat)
    (closed : Closed catalog) : Closed (catalog.install commit mainline merged) := by
  unfold Catalog.install
  split
  · rename_i admitted
    simp only [Bool.and_eq_true] at admitted
    obtain ⟨⟨_, m⟩, s⟩ := admitted
    intro x mem
    simp only [List.mem_cons] at mem ⊢
    by_cases same : x = commit
    · subst same
      simp only [put, ite_true]
      exact ⟨fun p h => .inr (installedIn_mem _ _ _ m h),
        fun p h => .inr (installedIn_mem _ _ _ s h)⟩
    · rcases mem with rfl | inner
      · exact absurd rfl same
      · simp only [put, same, ite_false]
        exact ⟨fun p h => .inr ((closed x inner).1 p h), fun p h => .inr ((closed x inner).2 p h)⟩
  · exact closed

theorem reclaim_closed (catalog : Catalog) (commit : Nat) (closed : Closed catalog) :
    Closed (catalog.reclaim commit) := by
  unfold Catalog.reclaim
  split
  · rename_i free
    simp only [Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true'] at free
    obtain ⟨⟨_, noDependent⟩, unkept⟩ := free
    intro x mem
    simp only [List.mem_filter, decide_eq_true_eq] at mem ⊢
    obtain ⟨inside, other⟩ := mem
    refine ⟨fun p h => ⟨(closed x inside).1 p h, ?_⟩, fun p h => ⟨(closed x inside).2 p h, ?_⟩⟩
    · rintro rfl
      have : x ∈ catalog.dependents p := by simp [Catalog.dependents, inside, h]
      rw [noDependent] at this
      cases this
    · rintro rfl
      have : catalog.kept p = true := by
        simp only [Catalog.kept, List.any_eq_true]
        exact ⟨x, inside, by simp [h]⟩
      rw [unkept] at this
      cases this
  · exact closed

theorem fold_closed (catalog : Catalog) (commit : Nat) (closed : Closed catalog) :
    Closed (catalog.fold commit) := by
  unfold Catalog.fold
  split
  · rename_i child sole
    split
    · rename_i free
      simp only [Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true'] at free
      obtain ⟨⟨⟨_, unkept⟩, _⟩, _⟩ := free
      have childMem : child ∈ catalog.dependents commit := by simp [sole]
      simp only [Catalog.dependents, List.mem_filter, decide_eq_true_eq] at childMem
      have commitMem : commit ∈ catalog.installed :=
        (closed child childMem.1).1 commit childMem.2
      have onlyChild : ∀ x ∈ catalog.installed, catalog.mainline x = some commit → x = child := by
        intro x mem h
        have : x ∈ catalog.dependents commit := by simp [Catalog.dependents, mem, h]
        rw [sole] at this
        simpa using this
      intro x mem
      simp only [List.mem_filter, decide_eq_true_eq] at mem ⊢
      obtain ⟨inside, other⟩ := mem
      constructor
      · intro p h
        by_cases isChild : x = child
        · rw [isChild] at h
          simp only [put, ite_true] at h
          refine ⟨(closed commit commitMem).1 p h, fun same => ?_⟩
          rw [same] at h
          exact other (isChild.trans (onlyChild commit commitMem h).symm)
        · simp only [put, isChild, ite_false] at h
          refine ⟨(closed x inside).1 p h, fun same => ?_⟩
          rw [same] at h
          exact isChild (onlyChild x inside h)
      · intro p h
        refine ⟨(closed x inside).2 p h, fun same => ?_⟩
        rw [same] at h
        have : catalog.kept commit = true := by
          simp only [Catalog.kept, List.any_eq_true]
          exact ⟨x, inside, by simp [h]⟩
        rw [unkept] at this
        cases this
    · exact closed
  · exact closed

theorem step_closed (catalog : Catalog) (op : Op) (closed : Closed catalog) :
    Closed (catalog.step op) := by
  cases op with
  | install commit mainline merged => exact install_closed catalog commit mainline merged closed
  | protect commit => exact closed
  | release commit => exact closed
  | reclaim commit => exact reclaim_closed catalog commit closed
  | fold commit => exact fold_closed catalog commit closed

/-- Over any history of admissions, protections, releases, reclamations and
folds, no installed commit loses a parent. -/
theorem NoDanglingParent (catalog : Catalog) (ops : List Op) (closed : Closed catalog) :
    Closed (ops.foldl Catalog.step catalog) := by
  induction ops generalizing catalog with
  | nil => exact closed
  | cons op rest ih => exact ih _ (step_closed catalog op closed)

def Catalog.empty : Catalog := ⟨[], fun _ => none, fun _ => none, fun _ => 0⟩

theorem empty_closed : Closed Catalog.empty := by
  intro commit mem
  simp [Catalog.empty] at mem

/-- Promotion: the merge naming the fork head is installed, the landing is
recorded, the fork is discarded and history compacted. As long as the merge
is installed, so is the promoted head. -/
theorem promoted_parent_survives_discard (ops : List Op) (merge head : Nat)
    (merging : (ops.foldl Catalog.step Catalog.empty).merged merge = some head)
    (installed : merge ∈ (ops.foldl Catalog.step Catalog.empty).installed) :
    head ∈ (ops.foldl Catalog.step Catalog.empty).installed :=
  (NoDanglingParent Catalog.empty ops empty_closed merge installed).2 head merging

/-- The fork `1 → 2` merged into `0 → 3` as merge `4`; then the fork's head is
released and every fork commit offered to compaction. The head is kept, the
interior folded away, and without the merge the head itself is reclaimed. -/
def promotion : List Op :=
  [.install 0 none none, .protect 0, .install 1 (some 0) none, .install 2 (some 1) none,
    .protect 2, .install 3 (some 0) none, .install 4 (some 3) (some 2), .protect 4]

def compaction : List Op := [.release 2, .fold 1, .reclaim 1, .reclaim 2, .fold 2]

theorem kept_head_survives_and_unkept_head_does_not :
    ((promotion ++ compaction).foldl Catalog.step Catalog.empty).installed.contains 2 = true ∧
      ((promotion ++ compaction).foldl Catalog.step Catalog.empty).installed.contains 1 = false ∧
      (((promotion.take 6) ++ compaction).foldl Catalog.step Catalog.empty).installed.contains 2 =
        false := by
  decide +kernel

end SemanticGit.NoDanglingParent
