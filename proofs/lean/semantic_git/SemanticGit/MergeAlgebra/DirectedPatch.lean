import SemanticGit.MergeAlgebra.Field

/-!
# Picks and reverts of one directed edge (`CherryPickAndRevertSoundness`)



proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:19-41 sha256:2595c0f065a1532a6e7e541e19b9d449c0e63e391177fd597f97ad169df36189
proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:132-150 sha256:c8478243b497904a259e556d8eecba67f79dca1363f2b224d75ed167dd6d8f99
proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:152-200 sha256:cd50935804f5724a7aa559fd9227d41e8a9a8d65bbcb5c83b7ed26b2ff113de1
proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:202-234 sha256:639be35288d722c2f906af67473cb71a3555b2c4aabe6874f219ca022d8e3817
proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:270-292 sha256:63720ac74a2676f943e2737f79a61e7d07f42d32c10b63a317e318acfab8fc3d
proof-mirror: crates/worth-merge-algebra/src/reconciler/directed_patch.rs:294-321 sha256:81e03540a581f8011b510e1e3ef57379736195f74da5ae0220825bfcb4d677eb
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:18-34 sha256:369a679a4ebd57c15db172a7cc4f630d5c97469bc2ad1399df0923f6995b7233
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:150-212 sha256:0112a5b7ed2712c81433f77e6ffcc1099b10d8ee4a5f8c8baf55b87a620970d1
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:231-247 sha256:c6508c29ce82ec121dac33a141dc585c3a0874cab12273367dc2e5796c4f5f3c
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:249-302 sha256:ced35286a1f282ce4c0b28744c8b383c42ccbb4b996ba3a36d50c27c32278a46
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:311-336 sha256:efb0a25d4d458fb917454acc364b7453db22232fae4cf35c8dbd972f30e6130a
proof-mirror: crates/worth-merge-algebra/src/reconciler/compensation.rs:338-381 sha256:ca55c8f12aa5ae2ef32c3a0eacd97e46cc66c226b22cc6480cd7794148a6b3d5
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/patch_edge.rs:59-87 sha256:4c64ba0853604fa3bc8af0a098b651aceb78b03274dcde93f656e54bb859f715
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/patch_edge.rs:89-113 sha256:4121ea041cef320cf4ddaf46449b8742c999296714178ca5554f73627b9f3059
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/patch_edge.rs:127-155 sha256:ed5c4ec1333b7e8fb3d2e85c30c4ac6343c9d66f344abdb0c8a02415ed1abe65

Models `apply_directed_patch` (`crates/worth-merge-algebra/src/reconciler/directed_patch.rs`)
and `compensate_patch` (`crates/worth-merge-algebra/src/reconciler/compensation.rs`).
Event lists are newest first, as in `CounterLedger`.

1. Authored values: `value_round_trip`, `count_round_trip` and `member_round_trip`. A
   reversible patch, applied and then compensated, leaves every field the value it
   had. `record_round_trip` adds that edits of other fields between the two stay.
2. Provenance: `provenance_retained`. Compensating a history keeps every event it
   had, adds the exact opposite of each compensated one, and gives each addition an
   identity no event of the history has.
3. Policy: `union_only_revert_refused`. Compensating an add to a set that only grows
   is refused, whatever else the patch did.
-/
namespace SemanticGit.MergeAlgebra

/-- Rust `PatchedCount`. -/
structure PatchedCount where
  parent : Int
  commit : Int
  target : Int
  events : List Event
  held : List Nat
deriving DecidableEq, Repr

/-- Rust `PatchedTag`. -/
structure PatchedTag where
  tag : Nat
  parent : Bool
  commit : Bool
  target : Bool
  seen : Bool
deriving DecidableEq, Repr

def PatchedTag.added (p : PatchedTag) : Bool := p.commit && !p.parent
def PatchedTag.removed (p : PatchedTag) : Bool := p.parent && !p.commit

/-- Rust `patched_presence`, of one tag. -/
def PatchedTag.presence (p : PatchedTag) : Tag :=
  ⟨p.tag, p.parent && p.seen, p.target, p.commit && (p.seen || !p.parent)⟩

/-- Rust `unheld_events`. -/
def unheld (events : List Event) (held : List Nat) : List Event :=
  events.filter fun e => !held.contains e.event

/-- Rust `apply_count`. -/
def applyCount (c : PatchedCount) (least greatest : Int) : Outcome :=
  if Ledger c.events ∧ accountsFor c.parent c.events c.commit = true then
    match reconcileCounter c.target [] (unheld c.events c.held) least greatest with
    | .ok value => .count value
    | .error .outOfRange => .counterOutOfRange
    | .error .foreignEvents => .historyUnavailable
  else .historyUnavailable

/-- Rust `apply_directed_patch`. -/
def applyPatch (f : Sides) (c : PatchedCount) : Policy → Outcome
  | .monotonicCounter => applyCount c f.minimum f.maximum
  | .unionOnlySet => reconcileField f .unionOnlySet
  | .tombstonedSet rule => reconcileField f (.tombstonedSet rule)
  | .failOnConflict => if f.base = f.source then .target else reconcileField f .failOnConflict
  | .custom laws => if f.base = f.source then .target else reconcileField f (.custom laws)

/-- Rust `Compensation`. -/
inductive Compensation where
  | state (outcome : Outcome)
  | count (value : Int) (events : List Event)
  | members (kept fresh : List Nat)
  | counterOutOfRange
  | historyUnavailable
  | revertDisallowedByPolicy
deriving DecidableEq, Repr

/-- The greatest rank Rust has. -/
def lastRank : Nat := 18446744073709551615

/-- Rust `compensating_events`: oldest from `fresh` up. -/
def compensating (fresh : Nat) : List Event → List Event
  | [] => []
  | e :: rest => ⟨fresh + rest.length, -e.weight⟩ :: compensating fresh rest

/-- Rust `compensate_count`. -/
def compensateCount (f : Sides) (c : PatchedCount) (fresh : Nat) : Compensation :=
  if (Ledger c.events ∧ accountsFor c.parent c.events c.commit = true) ∧
      ((∀ e ∈ c.events, e.event < fresh) ∧ c.events.length ≤ lastRank - fresh) then
    match reconcileCounter c.target [] (compensating fresh c.events) f.minimum f.maximum with
    | .ok value => .count value (compensating fresh c.events)
    | .error .outOfRange => .counterOutOfRange
    | .error .foreignEvents => .historyUnavailable
  else .historyUnavailable

/-- Rust `compensate_member`. -/
def compensateMember (tags : List PatchedTag) (fresh : Nat) : Compensation :=
  if (∀ p ∈ tags, p.tag < fresh) ∧ (tags.filter (·.removed)).length ≤ lastRank - fresh then
    .members ((tags.filter fun p => p.target && !p.added).map (·.tag))
      ((List.range (tags.filter (·.removed)).length).map (fresh + ·))
  else .historyUnavailable

/-- Rust `compensate_patch`. -/
def compensatePatch (f : Sides) (c : PatchedCount) (tags : List PatchedTag) (fresh : Nat) :
    Policy → Compensation
  | .monotonicCounter => compensateCount f c fresh
  | .unionOnlySet =>
    if tags.any (·.added) then .revertDisallowedByPolicy else compensateMember tags fresh
  | .tombstonedSet _ => compensateMember tags fresh
  | .failOnConflict => .state (applyPatch f c .failOnConflict)
  | .custom laws => .state (applyPatch f c (.custom laws))

/-! ## Authored values -/

/-- What a field holds once an outcome is made, or `none` where it conflicts. -/
def settledValue (f : Sides) : Outcome → Option (Option (List Nat))
  | .target => some f.target
  | .source => some f.source
  | _ => none

/-- The edge the other way round, on what the patch left. -/
def Sides.reversed (f : Sides) (value : Option (List Nat)) : Sides :=
  { f with base := f.source, target := value, source := f.base }

/-- The patch changes the field from the value the target has, or not at all. A
target that had the patched value by itself has nothing of the patch to give back. -/
def Reversible (f : Sides) : Prop := f.target = f.base ∨ f.base = f.source

/-- Theorem 1 for values. The policy is one a value has no other way round to
decide: the default, or a comparator whose law keeps one-sided edits. -/
theorem value_round_trip (f : Sides) (c c' : PatchedCount) (reversible : Reversible f)
    (policy : Policy) (state : policy = .failOnConflict ∨ policy = .custom .symmetric) :
    ∃ value, settledValue f (applyPatch f c policy) = some value ∧
      ∃ outcome, compensatePatch (f.reversed value) c' [] 0 policy = .state outcome ∧
        settledValue (f.reversed value) outcome = some f.target := by
  by_cases same : f.base = f.source
  · refine ⟨f.target, ?_, .target, ?_, rfl⟩ <;>
      rcases state with rfl | rfl <;>
        simp [applyPatch, compensatePatch, Sides.reversed, same, settledValue]
  · have still : f.target = f.base := reversible.resolve_right same
    have other : ¬ f.source = f.base := fun h => same h.symm
    refine ⟨f.source, ?_, .source, ?_, by simp [settledValue, Sides.reversed, still]⟩ <;>
      rcases state with rfl | rfl <;>
        simp [applyPatch, compensatePatch, Sides.reversed, same, other, settledValue,
          reconcileField, reconcileState, reconcileCustom, still]

theorem compensating_total (fresh : Nat) (events : List Event) :
    total (compensating fresh events) = -total events := by
  induction events with
  | nil => rfl
  | cons e rest ih => simp only [compensating, total, ih]; omega

theorem compensating_length (fresh : Nat) (events : List Event) :
    (compensating fresh events).length = events.length := by
  induction events with
  | nil => rfl
  | cons e rest ih => simp [compensating, ih]

theorem compensating_below (fresh : Nat) (events : List Event) :
    ∀ e ∈ compensating fresh events, e.event < fresh + events.length := by
  induction events with
  | nil => simp [compensating]
  | cons e rest ih =>
    intro x hx
    simp only [compensating, List.mem_cons] at hx
    simp only [List.length_cons]
    rcases hx with rfl | hx
    · simp
    · have := ih x hx; omega

theorem compensating_fresh (fresh : Nat) (events : List Event) :
    ∀ e ∈ compensating fresh events, fresh ≤ e.event := by
  induction events with
  | nil => simp [compensating]
  | cons e rest ih =>
    intro x hx
    simp only [compensating, List.mem_cons] at hx
    rcases hx with rfl | hx
    · simp
    · exact ih x hx

theorem compensating_ledger (fresh : Nat) : ∀ events : List Event,
    Ledger (compensating fresh events)
  | [] => trivial
  | [_] => trivial
  | _ :: b :: rest => by
    refine ⟨?_, compensating_ledger fresh (b :: rest)⟩
    simp only [List.length_cons]; omega

theorem ledger_filter (keep : Event → Bool) : ∀ {events : List Event},
    Ledger events → Ledger (events.filter keep)
  | [], _ => trivial
  | e :: rest, h => by
    have below := ledger_below h
    have tail := ledger_filter keep (ledger_tail h)
    rw [List.filter_cons]
    split
    · cases hf : rest.filter keep with
      | nil => trivial
      | cons b bs =>
        refine ⟨below b ?_, hf ▸ tail⟩
        have : b ∈ rest.filter keep := by rw [hf]; exact List.mem_cons_self
        exact (List.mem_filter.mp this).1
    · exact tail

/-- What one side alone adds is the target's count and all of it. -/
theorem one_sided_count {target least greatest value : Int} {events : List Event}
    (h : reconcileCounter target [] events least greatest = .ok value) :
    value = target + total events := by
  have := (counter_delta_conservation h).1
  simp [shared, total] at this
  omega

/-- What an admitted pick leaves in a counter. -/
theorem picked_count {f : Sides} {c : PatchedCount} {value : Int}
    (h : applyPatch f c .monotonicCounter = .count value) :
    value = c.target + total (unheld c.events c.held) := by
  simp only [applyPatch, applyCount] at h
  split at h
  · split at h
    · cases h; rename_i ok; exact one_sided_count ok
    · cases h
    · cases h
  · cases h

/-- What an admitted revert leaves in a counter. -/
theorem compensated_count {f : Sides} {c : PatchedCount} {tags : List PatchedTag} {fresh : Nat}
    {value : Int} {events : List Event}
    (h : compensatePatch f c tags fresh .monotonicCounter = .count value events) :
    value = c.target - total c.events ∧ events = compensating fresh c.events := by
  simp only [compensatePatch, compensateCount] at h
  split at h
  · split at h
    · cases h
      rename_i ok
      have := one_sided_count ok
      rw [compensating_total] at this
      exact ⟨by omega, rfl⟩
    · cases h
    · cases h
  · cases h

/-- Theorem 1 for counters. A pick adds the events its target lacks, and the revert
of that pick compensates exactly those. Whatever else the count gained between the
two, by any events of its own, stays. -/
theorem count_round_trip {f f' : Sides} {pick revert : PatchedCount} {tags : List PatchedTag}
    {fresh : Nat} {picked restored between : Int} {events : List Event}
    (applied : applyPatch f pick .monotonicCounter = .count picked)
    (added : revert.events = unheld pick.events pick.held)
    (since : revert.target = picked + between)
    (undone : compensatePatch f' revert tags fresh .monotonicCounter = .count restored events) :
    restored = pick.target + between := by
  have := picked_count applied
  have := (compensated_count undone).1
  rw [added] at this
  omega

/-- An event the target holds is not applied again, whichever way it came. -/
theorem held_events_add_nothing {f : Sides} {c : PatchedCount} {value : Int}
    (held : ∀ e ∈ c.events, e.event ∈ c.held)
    (h : applyPatch f c .monotonicCounter = .count value) : value = c.target := by
  have none : unheld c.events c.held = [] := by
    unfold unheld
    rw [List.filter_eq_nil_iff]
    intro e he
    simpa using held e he
  have := picked_count h
  rw [none] at this
  simpa [total] using this

/-- The adds a target holds once a patch is applied without a race. -/
def appliedTo (p : PatchedTag) : Bool := (p.target && !p.removed) || p.added

/-- The same add, as the revert of that pick sees it. -/
def PatchedTag.after (p : PatchedTag) : PatchedTag :=
  { p with parent := p.target, commit := appliedTo p, target := appliedTo p }

/-- The patch adds only what the target lacks. -/
def AddsAreNew (tags : List PatchedTag) : Prop := ∀ p ∈ tags, p.added = true → p.target = false

/-- Theorem 1 for set members. Reverting a pick keeps every add it did not make, and
makes each add it removed again. The member has as many adds as it had, so it is
visible exactly if it was. -/
theorem member_round_trip {tags : List PatchedTag} {fresh : Nat} {kept added : List Nat}
    (new : AddsAreNew tags)
    (undone : compensateMember (tags.map PatchedTag.after) fresh = .members kept added) :
    kept = (tags.filter fun p => p.target && !p.removed).map (·.tag) ∧
      kept.length + added.length = (tags.filter (·.target)).length := by
  unfold compensateMember at undone
  split at undone
  · injection undone with hk ha
    have keeps : kept = (tags.filter fun p => p.target && !p.removed).map (·.tag) := by
      rw [← hk]
      clear hk ha
      induction tags with
      | nil => rfl
      | cons p rest ih =>
        have ih := ih (fun q hq => new q (List.mem_cons_of_mem _ hq)) (by
          rename_i fits
          refine ⟨fun q hq => fits.1 q ?_, ?_⟩
          · simp only [List.map_cons, List.mem_cons]; exact Or.inr hq
          · have := fits.2
            simp only [List.map_cons, List.filter_cons] at this
            split at this <;> (try simp only [List.length_cons] at this) <;> omega)
        have newp := new p List.mem_cons_self
        simp only [List.map_cons, List.filter_cons]
        have same : (p.after.target && !p.after.added) = (p.target && !p.removed) := by
          rcases p with ⟨tag, parent, commit, target, seen⟩
          simp only [PatchedTag.added] at newp
          cases parent <;> cases commit <;> cases target <;>
            simp_all [PatchedTag.after, PatchedTag.added, PatchedTag.removed, appliedTo]
        rw [same]
        split
        · simp only [List.map_cons, ih]; rfl
        · exact ih
    refine ⟨keeps, ?_⟩
    rw [keeps, ← ha]
    simp only [List.length_map, List.length_range]
    clear keeps hk ha
    induction tags with
    | nil => rfl
    | cons p rest ih =>
      have ih := ih (fun q hq => new q (List.mem_cons_of_mem _ hq)) (by
        rename_i fits
        refine ⟨fun q hq => fits.1 q ?_, ?_⟩
        · simp only [List.map_cons, List.mem_cons]; exact Or.inr hq
        · have := fits.2
          simp only [List.map_cons, List.filter_cons] at this
          split at this <;> (try simp only [List.length_cons] at this) <;> omega)
      have newp := new p List.mem_cons_self
      simp only [List.map_cons, List.filter_cons]
      rcases p with ⟨tag, parent, commit, target, seen⟩
      simp only [PatchedTag.added] at newp
      cases parent <;> cases commit <;> cases target <;>
        simp_all [PatchedTag.after, PatchedTag.added, PatchedTag.removed, appliedTo] <;> omega
  · cases undone

/-- A revert of one add of a member leaves an independent add of it. -/
theorem independent_add_stays {tags : List PatchedTag} {fresh : Nat} {kept added : List Nat}
    (undone : compensateMember tags fresh = .members kept added) {p : PatchedTag}
    (here : p ∈ tags) (live : p.target = true) (independent : p.added = false) :
    p.tag ∈ kept := by
  unfold compensateMember at undone
  split at undone
  · injection undone with hk _
    rw [← hk]
    exact List.mem_map.mpr ⟨p, List.mem_filter.mpr ⟨here, by simp [live, independent]⟩, rfl⟩
  · cases undone

/-- A record is a value for each column. -/
abbrev Record := Nat → Option (List Nat)

/-- The columns an edit writes, and what it writes there. -/
abbrev Edits := Nat → Option (Option (List Nat))

def Record.edited (r : Record) (edits : Edits) : Record := fun n => (edits n).getD (r n)

/-- One column of a patch from `parent` to `commit`, on the record `target`. -/
def columnSides (parent commit target : Record) (n : Nat) : Sides :=
  ⟨parent n, target n, commit n, 0, [], [], 0, 0, [], .conflict, .conflict⟩

def noCount : PatchedCount := ⟨0, 0, 0, [], []⟩

/-- The record a patch leaves, or `none` in a column it conflicts in. -/
def pickedColumn (parent commit target : Record) (n : Nat) : Option (Option (List Nat)) :=
  settledValue (columnSides parent commit target n)
    (applyPatch (columnSides parent commit target n) noCount .failOnConflict)

/-- The record the opposite of a patch leaves. -/
def revertedColumn (parent commit target : Record) (n : Nat) : Option (Option (List Nat)) :=
  match compensatePatch (columnSides commit parent target n) noCount [] 0 .failOnConflict with
  | .state outcome => settledValue (columnSides commit parent target n) outcome
  | _ => none

/-- Theorem 1 for records. Where the target has the parent's value in every column
the patch changes, picking it, editing any other columns, and reverting it leaves
the record those edits alone would have left. -/
theorem record_round_trip (parent commit target picked : Record) (edits : Edits)
    (reversible : ∀ n, parent n ≠ commit n → target n = parent n)
    (applied : ∀ n, pickedColumn parent commit target n = some (picked n))
    (disjoint : ∀ n, parent n ≠ commit n → edits n = none) :
    ∀ n, revertedColumn parent commit (picked.edited edits) n
      = some (target.edited edits n) := by
  intro n
  have applied := applied n
  by_cases same : parent n = commit n
  · have unchanged : picked n = target n := by
      simp [pickedColumn, applyPatch, columnSides, same, settledValue] at applied
      exact applied.symm
    simp [revertedColumn, compensatePatch, applyPatch, columnSides, same, settledValue,
      Record.edited, unchanged]
  · have other : ¬ commit n = parent n := fun h => same h.symm
    have still := reversible n same
    have taken : picked n = commit n := by
      simp [pickedColumn, applyPatch, columnSides, same, still, settledValue, reconcileField,
        reconcileState] at applied
      exact applied.symm
    simp [revertedColumn, compensatePatch, applyPatch, columnSides, other, settledValue,
      reconcileField, reconcileState, Record.edited, disjoint n same, taken, still]

/-! ## Provenance -/

theorem ledger_append {above below : List Event} (ha : Ledger above) (hb : Ledger below)
    (apart : ∀ a ∈ above, ∀ b ∈ below, b.event < a.event) : Ledger (above ++ below) := by
  induction above with
  | nil => exact hb
  | cons e rest ih =>
    have tail := ih (ledger_tail ha) (fun a h b hb => apart a (List.mem_cons_of_mem _ h) b hb)
    cases hr : rest ++ below with
    | nil => rw [List.cons_append, hr]; trivial
    | cons x xs =>
      rw [List.cons_append, hr]
      refine ⟨?_, hr ▸ tail⟩
      cases rest with
      | nil =>
        have : x ∈ below := by rw [List.nil_append] at hr; rw [hr]; exact List.mem_cons_self
        exact apart e List.mem_cons_self x this
      | cons y ys =>
        injection hr with hx _
        exact hx ▸ ha.1

/-- Theorem 2. A revert of events a history holds keeps the history whole, and adds
for each of them its exact opposite. No added event has an identity the history has,
so both stay apart for every later merge, and the added ones cancel the reverted
ones exactly. -/
theorem provenance_retained {history events : List Event} {fresh : Nat}
    (ledgers : Ledger history) (held : ∀ e ∈ events, e ∈ history)
    (unused : ∀ e ∈ history, e.event < fresh) :
    (∀ e ∈ history, e ∈ compensating fresh events ++ history) ∧
      (∀ e ∈ events, e ∈ compensating fresh events ++ history) ∧
      (∀ e ∈ compensating fresh events, ∀ x ∈ history, e.event ≠ x.event) ∧
      (compensating fresh events).length = events.length ∧
      Ledger (compensating fresh events ++ history) ∧
      total (compensating fresh events ++ history) + total events = total history := by
  refine ⟨fun e h => List.mem_append.mpr (.inr h),
    fun e h => List.mem_append.mpr (.inr (held e h)), ?_, compensating_length fresh events,
    ledger_append (compensating_ledger fresh events) ledgers ?_, ?_⟩
  · intro e he x hx
    have := compensating_fresh fresh events e he
    have := unused x hx
    omega
  · intro a ha b hb
    have := compensating_fresh fresh events a ha
    have := unused b hb
    omega
  · rw [total_append, compensating_total]; omega

/-- Compensating a compensation gives back what it took, under identities of its
own. -/
theorem revert_of_revert (fresh again : Nat) (events : List Event) :
    total (compensating again (compensating fresh events)) = total events := by
  rw [compensating_total, compensating_total]; omega

/-! ## Policy -/

/-- Theorem 3. -/
theorem union_only_revert_refused (f : Sides) (c : PatchedCount) (tags : List PatchedTag)
    (fresh : Nat) (added : ∃ p ∈ tags, p.added = true) :
    compensatePatch f c tags fresh .unionOnlySet = .revertDisallowedByPolicy := by
  have : tags.any (·.added) = true := List.any_eq_true.mpr added
  simp [compensatePatch, this]

/-- And nothing else of such a set is refused for its policy. -/
theorem union_only_refuses_only_adds (f : Sides) (c : PatchedCount) (tags : List PatchedTag)
    (fresh : Nat) (h : compensatePatch f c tags fresh .unionOnlySet = .revertDisallowedByPolicy) :
    ∃ p ∈ tags, p.added = true := by
  simp only [compensatePatch] at h
  split at h
  · rename_i any; exact List.any_eq_true.mp any
  · unfold compensateMember at h; split at h <;> cases h

/-! ## Named cases -/

/-- M13. `0 -> +1 -> 0`, and the inverse triple `(1, 1, 0)` that leaves 1. The least
`i128` reverts to 0 by a weight no `i128` holds. -/
theorem a_counter_has_no_inverse_triple :
    reconcileCounter 1 [] [] (-1000) 1000 = .ok 1 ∧
    compensateCount ⟨none, none, none, 0, [], [], -1000, 1000, [], .conflict, .conflict⟩
      ⟨0, 1, 1, [⟨0, 1⟩], []⟩ 1 = .count 0 [⟨1, -1⟩] ∧
    compensateCount ⟨none, none, none, 0, [], [], -(2 ^ 127), 2 ^ 127 - 1, [], .conflict,
        .conflict⟩
      ⟨0, -(2 ^ 127), -(2 ^ 127), [⟨0, -(2 ^ 127)⟩], []⟩ 1 = .count 0 [⟨1, 2 ^ 127⟩] := by
  refine ⟨by simp [reconcileCounter, Ledger, union, total], ?_, ?_⟩ <;>
    simp [compensateCount, accountsFor, compensating, reconcileCounter, Ledger, union, total,
      lastRank]

end SemanticGit.MergeAlgebra
