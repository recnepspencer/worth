/-!
# Counters merge by their events (`CounterDeltaConservation`)

proof-mirror: crates/worth-merge-algebra/src/reconciler/counter_events.rs:7-15 sha256:822618f466fc243936b7e723fe0fda5848d382a00f381c031d8f1a9bcfcbc22a
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:59-94 sha256:47f90ba736a9bfb60ee92837e3346f21b0a3a17625bc96cbaf410897957a8ca6
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:109-189 sha256:50b2f5bce549ce908d466fa54e699ab7b801fc6be81c8c7b9b22251b58285074
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:197-270 sha256:eb861fc5954be76ea4943dfbc06667fdee0365f971375612399559c6597b607c
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:272-311 sha256:36d915f68dc3f4c212dab286316a1fe8867622b370f2a20e5fe72b3ed0c7bd8d
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:313-328 sha256:b8df1cad1be56d9d4dfb8ceb9c5ae6001724831d6aa8c16665454bdfd9380f63
proof-mirror: crates/worth-merge-algebra/src/reconciler/counter.rs:330-344 sha256:db60fdafa3cf2c52e1b3775bca3ec6f400e46b2f8a83084f396c66dd70b8b562

Models `union_of`, `reconcile_counter`, `history_accounts_for` and
`counter_delta` (`crates/worth-merge-algebra/src/reconciler/counter.rs`). A
ledger is listed newest event first here, as `union_of` reads it. Weights are
the exact integers `SignedDelta` holds.

* `counter_delta_conservation`: a merged counter is the base plus every unit
  either side added, each shared event once; nothing else is added or lost.
* `merged_from_values`: where both histories account for their values, the
  merged value is decided by the three values and the shared events alone.
* `union_symmetric`: exchanging the sides changes nothing.
* `horizon_fold_conserves`: folding pruned events into the base keeps the value.
-/
namespace SemanticGit.MergeAlgebra

/-- Rust `CounterEvent`. -/
structure Event where
  event : Nat
  weight : Int
deriving DecidableEq, Repr

def total : List Event → Int
  | [] => 0
  | e :: rest => e.weight + total rest

/-- Rust `is_ledger`: newest first, so one event is listed once. -/
def Ledger : List Event → Prop
  | [] => True
  | [_] => True
  | a :: b :: rest => b.event < a.event ∧ Ledger (b :: rest)

instance decidableLedger : (events : List Event) → Decidable (Ledger events)
  | [] => .isTrue trivial
  | [_] => .isTrue trivial
  | a :: b :: rest =>
    @instDecidableAnd _ _ (inferInstanceAs (Decidable (b.event < a.event)))
      (decidableLedger (b :: rest))

/-- Rust `union_of`: each event of `t ∪ s` once, or `none` where one event is
listed with two weights. -/
def union : List Event → List Event → Option Int
  | [], s => some (total s)
  | t, [] => some (total t)
  | t :: ts, s :: ss =>
    if t.event = s.event then
      if t.weight = s.weight then (union ts ss).map (t.weight + ·) else none
    else if s.event < t.event then (union ts (s :: ss)).map (t.weight + ·)
    else (union (t :: ts) ss).map (s.weight + ·)
termination_by t s => t.length + s.length

/-- What `t` lists and `s` lists too. -/
def shared (t s : List Event) : Int :=
  total (t.filter fun e => s.any (·.event = e.event))

/-- Rust `CounterDenial`. -/
inductive CounterDenial where
  | outOfRange
  | foreignEvents
deriving DecidableEq, Repr

/-- Rust `reconcile_counter`. -/
def reconcileCounter (base : Int) (t s : List Event) (least greatest : Int) :
    Except CounterDenial Int :=
  if Ledger t ∧ Ledger s then
    match union t s with
    | none => .error .foreignEvents
    | some sum =>
      if least ≤ base + sum ∧ base + sum ≤ greatest then .ok (base + sum)
      else .error .outOfRange
  else .error .foreignEvents

/-- Rust `history_accounts_for`. -/
def accountsFor (base : Int) (events : List Event) (value : Int) : Bool :=
  base + total events = value

theorem ledger_tail {a : Event} {rest : List Event} (h : Ledger (a :: rest)) : Ledger rest := by
  cases rest with
  | nil => trivial
  | cons b rest => exact h.2

theorem ledger_below {a : Event} : ∀ {rest : List Event}, Ledger (a :: rest) →
    ∀ e ∈ rest, e.event < a.event
  | [], _, e, he => by cases he
  | b :: rest, h, e, he => by
    cases he with
    | head => exact h.1
    | tail _ he =>
      have := ledger_below h.2 e he
      have := h.1
      omega

theorem unlisted_above {x : Event} {l : List Event} (h : ∀ e ∈ l, e.event < x.event) :
    l.any (fun e => decide (e.event = x.event)) = false := by
  rw [List.any_eq_false]
  intro e he
  have := h e he
  simp; omega

/-- Events all below `x` are listed by `x :: l` exactly when `l` lists them. -/
theorem shared_cons_right {x : Event} {t l : List Event} (h : ∀ e ∈ t, e.event < x.event) :
    shared t (x :: l) = shared t l := by
  unfold shared
  congr 1
  apply List.filter_congr
  intro e he
  have := h e he
  simp only [List.any_cons]
  have : decide (x.event = e.event) = false := by simp; omega
  simp [this]

theorem shared_cons_left {x : Event} {t s : List Event} :
    shared (x :: t) s =
      (if s.any (fun e => decide (e.event = x.event)) then x.weight else 0) + shared t s := by
  unfold shared
  rw [List.filter_cons]
  split <;> simp [total, *]

theorem shared_nil_right (t : List Event) : shared t [] = 0 := by
  unfold shared
  have : t.filter (fun e => ([] : List Event).any (fun x => decide (x.event = e.event))) = [] := by
    simp
  rw [this]; rfl

/-- The union and what is shared are together what both sides list. -/
theorem union_conserves : ∀ (t s : List Event) (sum : Int), Ledger t → Ledger s →
    union t s = some sum → sum + shared t s = total t + total s
  | [], s, sum, _, _, h => by
    simp only [union, Option.some.injEq] at h
    simp [shared, total, ← h]
  | t :: ts, [], sum, _, _, h => by
    simp only [union, Option.some.injEq] at h
    rw [shared_nil_right]; simp [total, ← h]
  | t :: ts, s :: ss, sum, ht, hs, h => by
    rw [union] at h
    have tl := ledger_tail ht
    have sl := ledger_tail hs
    have tb := ledger_below ht
    have sb := ledger_below hs
    split at h
    · rename_i same
      split at h
      · rename_i weights
        rw [Option.map_eq_some_iff] at h
        obtain ⟨rest, hr, rfl⟩ := h
        have ih := union_conserves ts ss rest tl sl hr
        rw [shared_cons_left, shared_cons_right (fun e he => same ▸ tb e he)]
        have : (s :: ss).any (fun e => decide (e.event = t.event)) = true := by
          simp [same]
        rw [ite_eq_left this]
        simp only [total]; omega
      · cases h
    · rename_i apart
      split at h
      · rename_i above
        rw [Option.map_eq_some_iff] at h
        obtain ⟨rest, hr, rfl⟩ := h
        have ih := union_conserves ts (s :: ss) rest tl hs hr
        have below : ∀ e ∈ s :: ss, e.event < t.event := by
          intro e he
          cases he with
          | head => exact above
          | tail _ he => have := sb e he; omega
        rw [shared_cons_left, unlisted_above below]
        simp only [total] at ih ⊢; simp; omega
      · rename_i notAbove
        rw [Option.map_eq_some_iff] at h
        obtain ⟨rest, hr, rfl⟩ := h
        have ih := union_conserves (t :: ts) ss rest ht sl hr
        have below : ∀ e ∈ t :: ts, e.event < s.event := by
          intro e he
          cases he with
          | head => omega
          | tail _ he => have := tb e he; omega
        rw [shared_cons_right below]
        simp only [total] at ih ⊢; omega
termination_by t s => t.length + s.length

/-- `CounterDeltaConservation`. -/
theorem counter_delta_conservation {base least greatest merged : Int} {t s : List Event}
    (h : reconcileCounter base t s least greatest = .ok merged) :
    merged + shared t s = base + total t + total s ∧ least ≤ merged ∧ merged ≤ greatest := by
  unfold reconcileCounter at h
  split at h
  · rename_i ledgers
    split at h
    · cases h
    · rename_i sum hu
      split at h
      · rename_i fits
        cases h
        have := union_conserves t s sum ledgers.1 ledgers.2 hu
        exact ⟨by omega, fits⟩
      · cases h
  · cases h

/-- Both sides' values, less what they share and the base they both hold. -/
theorem merged_from_values {base least greatest merged tv sv : Int} {t s : List Event}
    (ht : accountsFor base t tv = true) (hs : accountsFor base s sv = true)
    (h : reconcileCounter base t s least greatest = .ok merged) :
    merged = tv + sv - base - shared t s := by
  have := (counter_delta_conservation h).1
  simp only [accountsFor, decide_eq_true_eq] at ht hs
  omega

/-- Distinct events all count, whatever their weights. -/
theorem independent_events_all_count {base least greatest merged : Int} {t s : List Event}
    (apart : ∀ a ∈ t, ∀ b ∈ s, a.event ≠ b.event)
    (h : reconcileCounter base t s least greatest = .ok merged) :
    merged = base + total t + total s := by
  have none : shared t s = 0 := by
    unfold shared
    have : t.filter (fun e => s.any (fun x => decide (x.event = e.event))) = [] := by
      rw [List.filter_eq_nil_iff]
      intro a ha
      simp only [List.any_eq_true, decide_eq_true_eq, not_exists, not_and]
      intro b hb hab
      exact apart a ha b hb hab.symm
    rw [this]; rfl
  have := (counter_delta_conservation h).1
  omega

theorem union_symmetric : ∀ t s : List Event, union t s = union s t
  | [], [] => by simp [union]
  | [], s :: ss => by simp [union]
  | t :: ts, [] => by simp [union]
  | t :: ts, s :: ss => by
    rw [union, union]
    by_cases same : t.event = s.event
    · simp only [same, ↓reduceIte]
      by_cases weights : t.weight = s.weight
      · simp [weights, union_symmetric ts ss]
      · have : ¬ s.weight = t.weight := fun h => weights h.symm
        simp [weights, this]
    · have back : ¬ s.event = t.event := fun h => same h.symm
      simp only [same, back, ↓reduceIte]
      by_cases above : s.event < t.event
      · have : ¬ t.event < s.event := by omega
        simp [above, this, union_symmetric ts (s :: ss)]
      · have : t.event < s.event := by omega
        simp [above, this, union_symmetric (t :: ts) ss]
termination_by t s => t.length + s.length

theorem counter_symmetric (base : Int) (t s : List Event) (least greatest : Int) :
    reconcileCounter base t s least greatest = reconcileCounter base s t least greatest := by
  unfold reconcileCounter
  rw [union_symmetric s t]
  by_cases h : Ledger t ∧ Ledger s
  · rw [ite_eq_left h, ite_eq_left ⟨h.2, h.1⟩]
  · rw [ite_eq_right h, ite_eq_right fun k => h ⟨k.2, k.1⟩]

/-- A side that added nothing leaves the other side's value. -/
theorem counter_one_sided {base least greatest merged value : Int} {s : List Event}
    (accounted : accountsFor base s value = true)
    (h : reconcileCounter base [] s least greatest = .ok merged) : merged = value := by
  have := merged_from_values (tv := base) (by simp [accountsFor, total]) accounted h
  simp [shared, total] at this
  omega

theorem total_append (a b : List Event) : total (a ++ b) = total a + total b := by
  induction a with
  | nil => simp [total]
  | cons e rest ih => simp only [List.cons_append, total, ih]; omega

/-- Horizon compaction: the folded events are in the base instead. -/
theorem horizon_fold_conserves (base value : Int) (kept pruned : List Event) :
    accountsFor base (kept ++ pruned) value = accountsFor (base + total pruned) kept value := by
  simp only [accountsFor, total_append]
  rw [show base + (total kept + total pruned) = base + total pruned + total kept by omega]

/-- M1. Two branches each ship twenty from a hundred, and sixty are left. Eighty
each is twenty short, and is the exact sum the rules then judge. -/
theorem equal_values_do_not_coalesce :
    reconcileCounter 100 [⟨1, -20⟩] [⟨2, -20⟩] (-1000) 1000 = .ok 60 ∧
    reconcileCounter 100 [⟨1, -20⟩] [⟨1, -20⟩] (-1000) 1000 = .ok 80 ∧
    reconcileCounter 100 [⟨1, -80⟩] [⟨2, -80⟩] (-1000) 1000 = .ok (-60) ∧
    reconcileCounter 100 [⟨1, -80⟩] [⟨2, -80⟩] 0 1000 = .error .outOfRange ∧
    reconcileCounter 100 [⟨1, -80⟩] [⟨1, -20⟩] 0 1000 = .error .foreignEvents ∧
    reconcileCounter 0 [⟨3, 1⟩, ⟨2, -1⟩, ⟨1, 170141183460469231731687303715884105727⟩] [] (-1) 1 =
      .error .outOfRange := by
  simp [reconcileCounter, Ledger, union, total]

end SemanticGit.MergeAlgebra
