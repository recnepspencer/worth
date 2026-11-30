/-!
# The frontier a time answers (`AsOfPrefixClosed`)

proof-mirror: crates/worth-runtime-world/src/retention/frontier_index/kernel/mod.rs:18-58 sha256:2b18c6b41eb33a55808f2ed106467834db2fb9a17a91d18f5328955f30a26cf6
proof-mirror: crates/worth-runtime-world/src/retention/frontier_index/kernel/mod.rs:215-250 sha256:06ae8062bed19798f8b6bd57166e02ede2da51efeb5b30a5de8e5a29bae197bf
proof-mirror: crates/worth-runtime-world/src/retention/frontier_index/kernel/mod.rs:252-275 sha256:73336c4e05ebf6179af61043b841e370d41482cfdabcbf1ba4793ba9af76b12e
proof-mirror: crates/worth-runtime-world/src/retention/frontier_index/kernel/mod.rs:287-336 sha256:282a171fc945ac3551d45180fcbfb18ed19723fdbaaacebd147390b4822cedc6
proof-mirror: crates/worth-runtime-world/src/retention/frontier_index/kernel/publication.rs:92-182 sha256:f69d980843c299c63d50967a80fc88b04f54631537f0659fb7bb122417457f3e

Models `crates/worth-runtime-world/src/retention/frontier_index/kernel/`:
`FrontierIndex::publish` with its nondecreasing latch, and
`FrontierIndex::resolve_at_time`. A published entry is `(sequence, time)`; its
root is whatever the sequence names. An epoch's published entries are a list in
publication order. Rust finds the answer by binary search over a list the latch
keeps sorted; `asOf` is the scan that search must agree with.

* `publish_in_order`: publishing a newer sequence keeps an epoch in order,
  whatever the clock reports.
* `asOf_some_iff`: the answer is exactly the last entry at or before the time.
* `asOf_prefix_closed`: every entry at or before the time is at or before the
  answer, so among equal times it is the highest sequence.
* `asOf_monotone`: a later time never answers an earlier frontier.
* `resolve_refuses_pruned`, `resolve_ignores_other_retention`: pruning the
  answer refuses it, and pruning anything else changes nothing. No older
  surviving frontier is ever substituted.
* `resolve_total`: every time has one of the four dispositions.
* `asOf_append_later`: publishing a later frontier never changes the answer of
  an earlier time.
-/
namespace SemanticGit.AsOf

/-- Rust `FrontierEntry`, less its root. -/
structure Entry where
  sequence : Nat
  time : Nat
deriving DecidableEq, Repr

/-- Sequences strictly increase and effective times never decrease. -/
def InOrder (entries : List Entry) : Prop :=
  entries.Pairwise fun a b => a.sequence < b.sequence ∧ a.time ≤ b.time

/-- The latched time of a publication observed at `observed`. -/
def latched (entries : List Entry) (observed : Nat) : Nat :=
  match entries.getLast? with
  | some last => max last.time observed
  | none => observed

/-- Rust `FrontierIndex::publish` on one epoch. -/
def publish (entries : List Entry) (sequence observed : Nat) : List Entry :=
  entries ++ [⟨sequence, latched entries observed⟩]

/-- The last entry published at or before `time`. -/
def asOf : List Entry → Nat → Option Entry
  | [], _ => none
  | e :: rest, time =>
    match asOf rest time with
    | some later => some later
    | none => if e.time ≤ time then some e else none

/-- Rust `AsOfTimeDenial`, and the answer. -/
inductive Disposition where
  | frontier (sequence : Nat)
  | noFrontierBeforeTime
  | incomparableEpoch
  | historyUnavailable (sequence : Nat)
deriving DecidableEq, Repr

/-- Rust `FrontierIndex::resolve_at_time`: `none` is an epoch never published
under. Retention is asked about the answer, after the answer is fixed. -/
def resolve (published : Option (List Entry)) (time : Nat) (retained : Nat → Bool) :
    Disposition :=
  match published with
  | none => .incomparableEpoch
  | some entries =>
    match asOf entries time with
    | none => .noFrontierBeforeTime
    | some e => if retained e.sequence then .frontier e.sequence
                else .historyUnavailable e.sequence

/-! ## The latch keeps the order -/

theorem time_le_last {entries : List Entry} (ordered : InOrder entries)
    {e : Entry} (mem : e ∈ entries) {last : Entry} (h : entries.getLast? = some last) :
    e.time ≤ last.time := by
  obtain ⟨front, rfl⟩ := List.getLast?_eq_some_iff.mp h
  rcases List.mem_append.mp mem with inFront | isLast
  · exact ((List.pairwise_append.mp ordered).2.2 e inFront last (by simp)).2
  · simp at isLast; simp [isLast]

theorem time_le_latched {entries : List Entry} (ordered : InOrder entries) (observed : Nat)
    {e : Entry} (mem : e ∈ entries) : e.time ≤ latched entries observed := by
  unfold latched
  cases h : entries.getLast? with
  | none => simp [List.getLast?_eq_none_iff.mp h] at mem
  | some last => exact Nat.le_trans (time_le_last ordered mem h) (Nat.le_max_left _ _)

theorem publish_in_order {entries : List Entry} (ordered : InOrder entries)
    {sequence : Nat} (newer : ∀ e ∈ entries, e.sequence < sequence) (observed : Nat) :
    InOrder (publish entries sequence observed) := by
  refine List.pairwise_append.mpr ⟨ordered, by simp, ?_⟩
  intro e mem next isNext
  simp at isNext
  subst isNext
  exact ⟨newer e mem, time_le_latched ordered observed mem⟩

theorem observed_le_latched (entries : List Entry) (observed : Nat) :
    observed ≤ latched entries observed := by
  unfold latched
  split
  · exact Nat.le_max_right _ _
  · exact Nat.le_refl _

/-! ## The answer -/

theorem asOf_none_iff (entries : List Entry) (time : Nat) :
    asOf entries time = none ↔ ∀ e ∈ entries, time < e.time := by
  induction entries with
  | nil => simp [asOf]
  | cons e rest ih =>
    simp only [asOf]
    cases h : asOf rest time with
    | some later =>
      have : ¬ ∀ x ∈ rest, time < x.time := by
        intro all; simp [ih.mpr all] at h
      simp only [List.mem_cons, forall_eq_or_imp, reduceCtorEq, false_iff]
      exact fun all => this all.2
    | none =>
      have later := ih.mp h
      by_cases le : e.time ≤ time
      · simp [le]; intro lt; omega
      · simp only [le, ite_false, List.mem_cons, forall_eq_or_imp, true_iff]
        exact ⟨by omega, later⟩

theorem asOf_some_split {entries : List Entry} {time : Nat} {e : Entry}
    (h : asOf entries time = some e) :
    ∃ before after, entries = before ++ e :: after ∧ e.time ≤ time
      ∧ ∀ later ∈ after, time < later.time := by
  induction entries with
  | nil => simp [asOf] at h
  | cons first rest ih =>
    simp only [asOf] at h
    cases hr : asOf rest time with
    | some later =>
      rw [hr] at h
      cases h
      obtain ⟨before, after, split, le, gt⟩ := ih hr
      exact ⟨first :: before, after, by simp [split], le, gt⟩
    | none =>
      rw [hr] at h
      by_cases le : first.time ≤ time
      · simp [le] at h
        subst h
        exact ⟨[], rest, rfl, le, (asOf_none_iff rest time).mp hr⟩
      · simp [le] at h

theorem asOf_of_split {before after : List Entry} {time : Nat} {e : Entry}
    (le : e.time ≤ time) (gt : ∀ later ∈ after, time < later.time) :
    asOf (before ++ e :: after) time = some e := by
  induction before with
  | nil => simp [asOf, (asOf_none_iff after time).mpr gt, le]
  | cons first rest ih => simp [asOf, ih]

/-- The answer is exactly the last entry at or before the time. -/
theorem asOf_some_iff (entries : List Entry) (time : Nat) (e : Entry) :
    asOf entries time = some e ↔
      ∃ before after, entries = before ++ e :: after ∧ e.time ≤ time
        ∧ ∀ later ∈ after, time < later.time := by
  constructor
  · exact asOf_some_split
  · rintro ⟨before, after, rfl, le, gt⟩
    exact asOf_of_split le gt

theorem asOf_prefix_closed {entries : List Entry} (ordered : InOrder entries)
    {time : Nat} {e : Entry} (h : asOf entries time = some e)
    {other : Entry} (mem : other ∈ entries) (le : other.time ≤ time) :
    other.sequence ≤ e.sequence := by
  obtain ⟨before, after, rfl, _, gt⟩ := asOf_some_split h
  rcases List.mem_append.mp mem with inBefore | rest
  · exact Nat.le_of_lt
      ((List.pairwise_append.mp ordered).2.2 other inBefore e (by simp)).1
  · rcases List.mem_cons.mp rest with rfl | inAfter
    · exact Nat.le_refl _
    · exact absurd (gt other inAfter) (by omega)

theorem asOf_monotone {entries : List Entry} (ordered : InOrder entries)
    {earlier later : Nat} (le : earlier ≤ later) {e f : Entry}
    (h : asOf entries earlier = some e) (g : asOf entries later = some f) :
    e.sequence ≤ f.sequence := by
  obtain ⟨before, after, split, eLe, _⟩ := asOf_some_split h
  exact asOf_prefix_closed ordered g (by simp [split]) (Nat.le_trans eLe le)

theorem asOf_append_later {entries : List Entry} {time : Nat} {next : Entry}
    (after : time < next.time) : asOf (entries ++ [next]) time = asOf entries time := by
  induction entries with
  | nil => simp [asOf]; omega
  | cons e rest ih => simp [asOf, ih]

/-! ## Retention never moves the answer -/

theorem resolve_refuses_pruned {entries : List Entry} {time : Nat} {e : Entry}
    (h : asOf entries time = some e) (retained : Nat → Bool)
    (pruned : retained e.sequence = false) :
    resolve (some entries) time retained = .historyUnavailable e.sequence := by
  simp [resolve, h, pruned]

theorem resolve_ignores_other_retention (published : Option (List Entry)) (time : Nat)
    (r s : Nat → Bool)
    (same : ∀ entries e, published = some entries → asOf entries time = some e →
      r e.sequence = s e.sequence) :
    resolve published time r = resolve published time s := by
  cases published with
  | none => rfl
  | some entries =>
    simp only [resolve]
    cases h : asOf entries time with
    | none => rfl
    | some e => simp [same entries e rfl h]

/-- Whatever survives pruning, a frontier is answered only when it is the last
at or before the time: no older survivor is ever substituted. -/
theorem resolve_frontier_is_asOf {published : Option (List Entry)} {time : Nat}
    {retained : Nat → Bool} {sequence : Nat}
    (h : resolve published time retained = .frontier sequence) :
    ∃ entries e, published = some entries ∧ asOf entries time = some e
      ∧ e.sequence = sequence ∧ retained sequence = true := by
  cases published with
  | none => simp [resolve] at h
  | some entries =>
    simp only [resolve] at h
    cases ha : asOf entries time with
    | none => simp [ha] at h
    | some e =>
      rw [ha] at h
      by_cases keep : retained e.sequence = true
      · simp [keep] at h
        exact ⟨entries, e, rfl, ha, h, by rw [← h]; exact keep⟩
      · simp [keep] at h

theorem resolve_total (published : Option (List Entry)) (time : Nat) (retained : Nat → Bool) :
    (published = none ∧ resolve published time retained = .incomparableEpoch)
    ∨ (∃ entries, published = some entries ∧ (∀ e ∈ entries, time < e.time)
        ∧ resolve published time retained = .noFrontierBeforeTime)
    ∨ (∃ entries e, published = some entries ∧ asOf entries time = some e
        ∧ (resolve published time retained = .frontier e.sequence
          ∨ resolve published time retained = .historyUnavailable e.sequence)) := by
  cases published with
  | none => exact Or.inl ⟨rfl, rfl⟩
  | some entries =>
    cases h : asOf entries time with
    | none =>
      exact Or.inr (Or.inl ⟨entries, rfl, (asOf_none_iff entries time).mp h, by simp [resolve, h]⟩)
    | some e =>
      refine Or.inr (Or.inr ⟨entries, e, rfl, h, ?_⟩)
      by_cases keep : retained e.sequence = true <;> simp [resolve, h, keep]

/-- A pruned answer with an older survivor is reachable, so the laws above are
not vacuous. -/
theorem pruned_with_survivor_reachable :
    ∃ (entries : List Entry) (time : Nat) (retained : Nat → Bool),
      InOrder entries ∧ retained 1 = true
        ∧ resolve (some entries) time retained = .historyUnavailable 2 :=
  ⟨[⟨1, 10⟩, ⟨2, 20⟩], 25, fun s => s == 1, by simp [InOrder], rfl, rfl⟩

end SemanticGit.AsOf
