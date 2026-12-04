-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/feature_refresh.rs:33-98 sha256:310131458dbda8e8351b9bc1387565080e0864e1cc877a349a08caa59aa0f853
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_attempt/compare_and_commit/commit_receipt/committed_changes/feature_touches.rs:10-64 sha256:2757fbded21a8c1fa1c832eec8d32f2d6431f9d4ad5dfb362b7d74635906c0bc
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/feature_refresh.rs:240-302 sha256:8b3f77f7e47ce85149d0bd27948ffa43ba22424c8c588cdd0a59b527ce16d975
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/feature_refresh/touch_coverage.rs:22-101 sha256:5401edf82f4c6d0bcc59a10855411906b01182d60371ece19a0ca02cd22d1bbb
/-
The order an edit's downstream features settle in.

`WorthQueryFeatureRefreshSchedule` settles the smallest feature that waits for
none of its sources, until no such feature is left. A feature is refreshed iff
it is dirty when it settles: it was relinked, or a source of it changed.
-/
namespace DerivedReading.Schedule

/-- A consumer and one of its sources. -/
abbrev Link := Nat × Nat

structure Edit where
  links : List Link
  edited : List Nat
  relinked : List Nat
  /-- Whether refreshing a feature changes its output. -/
  moves : Nat → Bool

/-- One settled feature, and whether it was refreshed. -/
abbrev Visit := Nat × Bool

/-- Visits and changed features are kept latest first. -/
structure State where
  waiting : List Nat
  visits : List Visit
  changed : List Nat

def ready (e : Edit) (waiting : List Nat) (k : Nat) : Bool :=
  e.links.all fun l => l.1 != k || !waiting.contains l.2

def dirty (e : Edit) (changed : List Nat) (k : Nat) : Bool :=
  e.relinked.contains k || e.links.any fun l => l.1 == k && changed.contains l.2

def settle (e : Edit) (s : State) (k : Nat) : State :=
  let d := dirty e s.changed k
  { waiting := s.waiting.erase k
    visits := (k, d) :: s.visits
    changed := if e.edited.contains k || (d && e.moves k) then k :: s.changed else s.changed }

def run (e : Edit) : Nat → State → State
  | 0, s => s
  | n + 1, s =>
    match s.waiting.find? (ready e s.waiting) with
    | none => s
    | some k => run e n (settle e s k)

/-- `features` is ascending, so the first ready feature is the smallest. -/
def schedule (e : Edit) (features : List Nat) : State :=
  run e features.length ⟨features, [], []⟩

/-- The refreshed features, in the order they were refreshed. -/
def refreshed (s : State) : List Nat :=
  (s.visits.reverse.filter (·.2)).map (·.1)

theorem ready_iff {e : Edit} {w : List Nat} {k : Nat} :
    ready e w k = true ↔ ∀ s, (k, s) ∈ e.links → s ∉ w := by
  simp only [ready, List.all_eq_true, Bool.or_eq_true, bne_iff_ne, Bool.not_eq_true',
    List.contains_eq_mem, decide_eq_false_iff_not]
  constructor
  · intro h s hs
    rcases h (k, s) hs with h | h
    · exact absurd rfl h
    · exact h
  · intro h l hl
    by_cases hk : l.1 = k
    · right
      apply h
      rw [← hk]
      exact hl
    · left
      exact hk

theorem dirty_iff {e : Edit} {c : List Nat} {k : Nat} :
    dirty e c k = true ↔ k ∈ e.relinked ∨ ∃ s, (k, s) ∈ e.links ∧ s ∈ c := by
  simp only [dirty, Bool.or_eq_true, List.contains_eq_mem, decide_eq_true_eq, List.any_eq_true,
    Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro (h | ⟨l, hl, hk, hc⟩)
    · exact Or.inl h
    · refine Or.inr ⟨l.2, ?_, hc⟩
      rw [← hk]
      exact hl
  · rintro (h | ⟨s, hl, hc⟩)
    · exact Or.inl h
    · exact Or.inr ⟨(k, s), hl, rfl, hc⟩

structure Inv (e : Edit) (features : List Nat) (s : State) : Prop where
  waiting_nodup : s.waiting.Nodup
  visits_nodup : (s.visits.map (·.1)).Nodup
  apart : ∀ v ∈ s.visits, v.1 ∉ s.waiting
  complete : ∀ k, k ∈ features ↔ k ∈ s.waiting ∨ k ∈ s.visits.map (·.1)
  sources_settled : ∀ v ∈ s.visits, ∀ x, (v.1, x) ∈ e.links → x ∉ s.waiting
  ordered : s.visits.Pairwise fun later earlier => (earlier.1, later.1) ∉ e.links
  changed_settled : ∀ x ∈ s.changed, x ∈ s.visits.map (·.1)
  refreshed_iff : ∀ v ∈ s.visits,
    v.2 = true ↔ v.1 ∈ e.relinked ∨ ∃ x, (v.1, x) ∈ e.links ∧ x ∈ s.changed
  changed_iff : ∀ v ∈ s.visits,
    v.1 ∈ s.changed ↔ v.1 ∈ e.edited ∨ (v.2 = true ∧ e.moves v.1 = true)

theorem start (e : Edit) (features : List Nat) (h : features.Nodup) :
    Inv e features ⟨features, [], []⟩ := by
  constructor <;> simp [h]

theorem mem_settle_changed {e : Edit} {s : State} {k x : Nat} :
    x ∈ (settle e s k).changed ↔
      x ∈ s.changed ∨
        (x = k ∧ (k ∈ e.edited ∨ (dirty e s.changed k = true ∧ e.moves k = true))) := by
  simp only [settle]
  split
  · rename_i h
    simp only [Bool.or_eq_true, List.contains_eq_mem, decide_eq_true_eq, Bool.and_eq_true] at h
    simp only [List.mem_cons]
    constructor
    · rintro (rfl | hx)
      · exact Or.inr ⟨rfl, h⟩
      · exact Or.inl hx
    · rintro (hx | ⟨rfl, _⟩)
      · exact Or.inr hx
      · exact Or.inl rfl
  · rename_i h
    simp only [Bool.or_eq_true, List.contains_eq_mem, decide_eq_true_eq, Bool.and_eq_true] at h
    constructor
    · exact Or.inl
    · rintro (hx | ⟨_, hk⟩)
      · exact hx
      · exact absurd hk h

theorem settle_inv {e : Edit} {features : List Nat} {s : State} {k : Nat}
    (h : Inv e features s) (hk : k ∈ s.waiting) (hr : ready e s.waiting k = true) :
    Inv e features (settle e s k) := by
  have hready := ready_iff.mp hr
  have fresh : k ∉ s.visits.map (·.1) := by
    intro hm
    obtain ⟨v, hv, rfl⟩ := List.mem_map.mp hm
    exact h.apart v hv hk
  have later : ∀ v ∈ s.visits, (v.1, k) ∉ e.links := fun v hv hl =>
    h.sources_settled v hv k hl hk
  have gone : ∀ x, x ∈ s.waiting.erase k → x ∈ s.waiting := fun x hx => List.mem_of_mem_erase hx
  constructor
  · exact h.waiting_nodup.erase k
  · simpa [settle] using ⟨by simpa using fresh, h.visits_nodup⟩
  · intro v hv
    rcases List.mem_cons.mp hv with rfl | hv
    · exact fun hx => (h.waiting_nodup.mem_erase_iff.mp hx).1 rfl
    · exact fun hx => h.apart v hv (gone _ hx)
  · intro x
    rw [h.complete x]
    simp only [settle, List.map_cons, List.mem_cons]
    by_cases hx : x = k
    · subst hx
      simp [hk]
    · rw [List.mem_erase_of_ne hx]
      simp [hx]
  · intro v hv x hl hx
    rcases List.mem_cons.mp hv with rfl | hv
    · exact hready x hl (gone _ hx)
    · exact h.sources_settled v hv x hl (gone _ hx)
  · simp only [settle]
    exact List.pairwise_cons.mpr ⟨fun v hv => later v hv, h.ordered⟩
  · intro x hx
    simp only [settle, List.map_cons, List.mem_cons]
    rcases mem_settle_changed.mp hx with hx | ⟨rfl, _⟩
    · exact Or.inr (h.changed_settled x hx)
    · exact Or.inl rfl
  · intro v hv
    have old : ∀ x, (v.1, x) ∈ e.links → (x ∈ (settle e s k).changed ↔ x ∈ s.changed) := by
      intro x hl
      rw [mem_settle_changed]
      constructor
      · rintro (hx | ⟨rfl, _⟩)
        · exact hx
        · rcases List.mem_cons.mp hv with rfl | hv
          · exact absurd hk (hready _ hl)
          · exact absurd hl (later v hv)
      · exact Or.inl
    have same : (∃ x, (v.1, x) ∈ e.links ∧ x ∈ (settle e s k).changed) ↔
        ∃ x, (v.1, x) ∈ e.links ∧ x ∈ s.changed :=
      ⟨fun ⟨x, hl, hx⟩ => ⟨x, hl, (old x hl).mp hx⟩, fun ⟨x, hl, hx⟩ => ⟨x, hl, (old x hl).mpr hx⟩⟩
    rw [same]
    rcases List.mem_cons.mp hv with rfl | hv
    · exact dirty_iff
    · exact h.refreshed_iff v hv
  · intro v hv
    rw [mem_settle_changed]
    rcases List.mem_cons.mp hv with rfl | hv
    · constructor
      · rintro (hx | ⟨_, hx⟩)
        · exact absurd (h.changed_settled _ hx) fresh
        · exact hx
      · exact fun hx => Or.inr ⟨rfl, hx⟩
    · rw [← h.changed_iff v hv]
      constructor
      · rintro (hx | ⟨hx, _⟩)
        · exact hx
        · exact absurd (hx ▸ List.mem_map.mpr ⟨v, hv, rfl⟩) fresh
      · exact Or.inl

theorem run_inv {e : Edit} {features : List Nat} :
    ∀ (n : Nat) (s : State), Inv e features s → Inv e features (run e n s)
  | 0, _, h => h
  | n + 1, s, h => by
    simp only [run]
    split
    · exact h
    · rename_i k hf
      exact run_inv n _ (settle_inv h (List.mem_of_find?_eq_some hf) (List.find?_some hf))

theorem schedule_inv (e : Edit) {features : List Nat} (h : features.Nodup) :
    Inv e features (schedule e features) :=
  run_inv _ _ (start e features h)

/-- A run with enough fuel stops only when nothing left is ready. -/
theorem run_stuck {e : Edit} :
    ∀ (n : Nat) (s : State), s.waiting.length ≤ n →
      ∀ k ∈ (run e n s).waiting, ready e (run e n s).waiting k = false
  | 0, s, hn, k, hk => by
    have : s.waiting = [] := List.length_eq_zero_iff.mp (Nat.le_zero.mp hn)
    simp [run, this] at hk
  | n + 1, s, hn, k, hk => by
    simp only [run] at hk ⊢
    split at hk
    · rename_i hf
      simpa using List.find?_eq_none.mp hf k hk
    · rename_i j hf
      refine run_stuck n _ ?_ k hk
      simp only [settle, List.length_erase_of_mem (List.mem_of_find?_eq_some hf)]
      omega

/-- No feature is refreshed twice, however many paths reach it. -/
theorem refreshed_once (e : Edit) {features : List Nat} (h : features.Nodup) :
    (refreshed (schedule e features)).Nodup := by
  have all := (schedule_inv e h).visits_nodup
  have sub : (refreshed (schedule e features)).Sublist
      ((schedule e features).visits.reverse.map (·.1)) :=
    List.Sublist.map _ List.filter_sublist
  refine List.Nodup.sublist sub ?_
  rw [List.map_reverse]
  exact (List.reverse_perm _).nodup_iff.mpr all

/-- No feature is refreshed before one of its sources is. -/
theorem refreshed_after_sources (e : Edit) {features : List Nat} (h : features.Nodup) :
    (refreshed (schedule e features)).Pairwise fun earlier later => (earlier, later) ∉ e.links := by
  have all := (schedule_inv e h).ordered
  have back := List.pairwise_reverse.mpr all
  exact List.pairwise_map.mpr (back.sublist List.filter_sublist)

/-- A settled feature is refreshed iff it was relinked or a source of it
changed, judged against what every source finally did. -/
theorem refreshed_iff_source_changed (e : Edit) {features : List Nat} (h : features.Nodup)
    {v : Visit} (hv : v ∈ (schedule e features).visits) :
    v.2 = true ↔ v.1 ∈ e.relinked ∨
      ∃ x, (v.1, x) ∈ e.links ∧ x ∈ (schedule e features).changed :=
  (schedule_inv e h).refreshed_iff v hv

/-- A settled feature changed iff the edit changed it or its refresh did. -/
theorem changed_iff_moved (e : Edit) {features : List Nat} (h : features.Nodup)
    {v : Visit} (hv : v ∈ (schedule e features).visits) :
    v.1 ∈ (schedule e features).changed ↔
      v.1 ∈ e.edited ∨ (v.2 = true ∧ e.moves v.1 = true) :=
  (schedule_inv e h).changed_iff v hv

/-- Links with no cycle, shown by a rank, leave no feature unsettled. -/
theorem acyclic_settles (e : Edit) {features : List Nat} (rank : Nat → Nat)
    (acyclic : ∀ l ∈ e.links, rank l.2 < rank l.1) :
    (schedule e features).waiting = [] := by
  have stuck := run_stuck (e := e) features.length ⟨features, [], []⟩ (Nat.le_refl _)
  have none_at : ∀ n k, rank k = n → k ∉ (schedule e features).waiting := by
    intro n
    induction n using Nat.strongRecOn with
    | ind n ih =>
      intro k hk hw
      have hr : ready e (schedule e features).waiting k = true :=
        ready_iff.mpr fun s hs hm => ih (rank s) (hk ▸ acyclic (k, s) hs) s rfl hm
      have hs := stuck k hw
      rw [show run e features.length ⟨features, [], []⟩ = schedule e features from rfl, hr] at hs
      cases hs
  exact List.eq_nil_iff_forall_not_mem.mpr fun k => none_at _ k rfl

/-- Under such links every feature settles. -/
theorem acyclic_visits_all (e : Edit) {features : List Nat} (h : features.Nodup)
    (rank : Nat → Nat) (acyclic : ∀ l ∈ e.links, rank l.2 < rank l.1) {k : Nat}
    (hk : k ∈ features) : ∃ d, (k, d) ∈ (schedule e features).visits := by
  rcases ((schedule_inv e h).complete k).mp hk with hw | hv
  · rw [acyclic_settles e rank acyclic] at hw
    simp at hw
  · obtain ⟨v, hm, rfl⟩ := List.mem_map.mp hv
    exact ⟨v.2, hm⟩

/-- Exact feature touches supply the only candidates for edited-output change.
    The relinked consumers come from the old and new dependency edges. -/
def touchEdit (links : List Link) (touched relinked : List Nat)
    (editMoves refreshMoves : Nat → Bool) : Edit :=
  ⟨links, touched.filter editMoves, relinked, refreshMoves⟩

/-- An exact touched source cannot be lost to omitted caller hints: every node
    of the admitted DAG settles, refreshes exactly on a relink or changed
    source, and carries every touched-and-changed output into that judgment. -/
theorem touch_derived_completeness (links : List Link) (touched relinked features : List Nat)
    (editMoves refreshMoves : Nat → Bool) (distinct : features.Nodup)
    (rank : Nat → Nat) (acyclic : ∀ l ∈ links, rank l.2 < rank l.1)
    {k : Nat} (present : k ∈ features) :
    let e := touchEdit links touched relinked editMoves refreshMoves
    let final := schedule e features
    (∃ d, (k, d) ∈ final.visits) ∧
    ((k, true) ∈ final.visits ↔ k ∈ relinked ∨
      ∃ x, (k, x) ∈ links ∧ x ∈ final.changed) ∧
    (k ∈ final.changed ↔
      (k ∈ touched ∧ editMoves k = true) ∨ ((k, true) ∈ final.visits ∧ refreshMoves k = true)) := by
  let e := touchEdit links touched relinked editMoves refreshMoves
  let final := schedule e features
  obtain ⟨d, visit⟩ := acyclic_visits_all e distinct rank acyclic present
  change (∃ d, (k, d) ∈ final.visits) ∧
    ((k, true) ∈ final.visits ↔ _) ∧ (k ∈ final.changed ↔ _)
  refine ⟨⟨d, visit⟩, ?_, ?_⟩
  · constructor
    · intro refreshed
      exact (refreshed_iff_source_changed e distinct refreshed).mp rfl
    · intro dirty
      have : d = true := (refreshed_iff_source_changed e distinct visit).mpr dirty
      subst d
      exact visit
  · constructor
    · intro changed
      rcases (changed_iff_moved e distinct visit).mp changed with input | ⟨rd, moved⟩
      · exact Or.inl (List.mem_filter.mp input)
      · change d = true at rd
        subst d
        exact Or.inr ⟨visit, moved⟩
    · rintro (input | ⟨refreshed, moved⟩)
      · exact (changed_iff_moved e distinct visit).mpr (Or.inl (List.mem_filter.mpr input))
      · exact (changed_iff_moved e distinct refreshed).mpr (Or.inr ⟨rfl, moved⟩)

/-- One pre-edit output read per actually refreshed node. An edit that refused
    never enters the schedule. The initial edited-output comparisons are
    outside this count. -/
def downstreamReads (edit : Option Edit) (features : List Nat) : Nat :=
  match edit with
  | none => 0
  | some e => (refreshed (schedule e features)).length

theorem run_keeps_outputs_unchanged {e : Edit} (noEdits : e.edited = [])
    (noLinks : e.relinked = []) :
    ∀ fuel s, s.changed = [] → (run e fuel s).changed = []
  | 0, _, current => current
  | n + 1, s, current => by
    simp only [run]
    split
    · exact current
    · apply run_keeps_outputs_unchanged noEdits noLinks n
      simp [settle, dirty, noEdits, noLinks, current]

/-- A refusal or an edit with equal outputs and unchanged dependency edges
    performs exactly zero downstream before-image output reads. -/
theorem lazy_cone_work_bound (edit : Option Edit) {features : List Nat}
    (distinct : features.Nodup)
    (unchanged : ∀ e, edit = some e → e.edited = [] ∧ e.relinked = []) :
    downstreamReads edit features = 0 := by
  cases edit with
  | none => rfl
  | some e =>
    obtain ⟨noEdits, noLinks⟩ := unchanged e rfl
    have noChanges : (schedule e features).changed = [] :=
      run_keeps_outputs_unchanged noEdits noLinks _ _ rfl
    have noRefresh : ∀ v ∈ (schedule e features).visits.reverse, ¬ v.2 = true := by
      intro v member dirty
      have reason := (refreshed_iff_source_changed e distinct (List.mem_reverse.mp member)).mp dirty
      simp [noLinks, noChanges] at reason
    have filtered : (schedule e features).visits.reverse.filter (·.2) = [] :=
      List.filter_eq_nil_iff.mpr noRefresh
    simp [downstreamReads, refreshed, filtered]

end DerivedReading.Schedule
