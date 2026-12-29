import FieldMerge

/-
Why the Lamport merge clock lets a merge treat "the base's atom and a
side's atom carry one stamp" as "that side did not change the key", an
O(1) skip, and why the target and the source must still be compared by
value.

Every commit of a `worth_relational` home has a logical clock and stamps
each atom it writes with it. A commit on a branch takes the branch clock
plus one; a fork copies head and clock; a merge whose source head is
already an ancestor-or-equal of the target head is a no-op, one whose
target head is an ancestor of the source head fast-forwards (head moves,
clock becomes the larger of the two), and any other merge is a merge
commit whose clock is one past the target's, the source's and the merge
base's clocks. The merge commit writes its merged keys at that clock and
keeps the target's atom, unwritten, where `FieldMerge.keepTarget` allows.
This file proves, for every state reachable from the initial home by any
sequence of commits, forks and merges, with any per-key merge law:

* `lamport_sound`: along ancestry, one stamp at one key means one cell:
  if `c1` is an ancestor-or-equal of `c2` and both hold an atom for `k`
  with one stamp, the cells agree. So "base stamp = side stamp" proves the
  side kept the base's cell.
* `stamps_rise_along_ancestry`: along ancestry a key's stamp never falls.
* `ancestor_clock_below`: every commit's clock exceeds every proper
  ancestor's, and `branch_clock_covers_head`: a branch's clock is at least
  its head commit's.
* `concurrent_commits_share_stamps`: two concurrent commits can write one
  key at one stamp with different cells, so stamps never decide between
  the target and the source.
* `naive_keep_breaks_lamport`: keeping the target's atom unwritten whenever
  the merged cell is the target's (equal concurrent edits, a conflict
  resolved to the target) breaks `lamport_sound`, so the keep rule's extra
  condition is load-bearing.

Conformance: `clockVector` lists commits, forks and merges on branches 0
(main), 1 and 2 with each target branch's clock after the step.
`crates/worth-home/tests/suite/field_merge_vectors.rs` replays the
steps through real commits, forks and merges and requires the listed
clocks.
-/

/- Assumptions & Code-Path Map
System guarantee: `lamport_sound` (the base-versus-side stamp skip is
sound), built on `ancestor_clock_below`, `branch_clock_covers_head` and
`stamps_rise_along_ancestry`.

Assumptions:
  A1 A merge commit's clock is one past the target branch's, the source
     branch's and the merge base's clocks (the Lamport merge clock):
     `DbRoot::next_clock` (crates/worth-relational/src/commit/root.rs).
     Production takes the source commit's clock and leaves the base out: with
     no undo in this model a branch's clock is its head's, and the base, an
     ancestor of both heads, is never above them. Killed by the mutant that
     reverts it to the target's clock plus one.
  A2 A fast-forward raises the target branch's clock to at least the
     source's (`Move::FastForward` in
     crates/worth-relational/src/commit/stage.rs takes the maximum). Killed by
     the mutant that keeps the target's own clock.
  A3 A merge commit writes every merged key at its own clock except where
     `FieldMerge.keepTarget` keeps the target's atom: the merged cell is the
     target's and the source holds the same atom or kept the base's stamp.
     crates/worth-relational/src/git/decision.rs (`keeps_target`) follows
     that rule; `naive_keep_breaks_lamport` shows the naive rule (keep
     whenever the merged cell is the target's) breaks the guarantee, and
     the mutants that restore it, compare the target's and the source's
     stamps, or count two absent atoms as unchanged are killed.
  A4 The stamp skip is taken only between a base and a side it descends
     from (`kept` in crates/worth-relational/src/git/laws.rs); target and
     source are compared by value, because concurrent commits share stamps
     (`concurrent_commits_share_stamps`).
  A5 The merge base is a common ancestor of both heads. The model takes
     the highest-numbered common ancestor, which is always a merge base;
     the proof needs only that it is a common ancestor.
  A6 The merged cell of a key is an arbitrary function of the base, target
     and source cells (`Op.merge` carries the law), so nothing depends on
     the merged cell equalling a side's.
  Reachability: `clock_vector_conforms` evaluates the model by `decide` on
  merges where the Lamport maximum matters, fast-forwards, up-to-date
  merges and a merge back; the two witnesses above are reachable runs.

Modeled Rust paths: crates/worth-relational/src/commit/root.rs (`next_clock`:
  commit and merge commit clock), crates/worth-relational/src/commit/stage.rs
  (fast-forward clock, rows stamped with the commit's),
  crates/worth-relational/src/git/decision.rs (`keeps_target`: which merged keys
  are written), crates/worth-relational/src/git/laws.rs (`kept`),
  crates/worth-relational/src/rows/bundle.rs (atoms carry their stamp).

Unmodeled Rust paths: phases within a commit (one commit is one stamp
  here), counter and CRDT kernels (Verus-proved in worth-merge; here any
  law), disclosure, undo and redo, branch deletion and refs. CrissCross.lean
  models several merge bases and derived outputs.

Rust witnesses:
  crates/worth-home/tests/suite/field_merge_vectors.rs::every_commit_fork_and_merge_takes_the_lean_models_clock
-/

namespace FieldMergeClock

open FieldMerge

structure Commit where
  parents : List Nat
  clock : Nat
  rows : Nat → Option Atom

structure Branch where
  head : Nat
  clock : Nat

structure State where
  commits : Nat → Option Commit
  next : Nat
  branches : Nat → Option Branch

def upd {α : Type} (f : Nat → α) (i : Nat) (v : α) : Nat → α := fun j => if j = i then v else f j

/-- Commit `0` is the root; branch `0` (main) heads it at clock `0`. -/
def init : State where
  commits := fun c => if c = 0 then some ⟨[], 0, fun _ => none⟩ else none
  next := 1
  branches := fun br => if br = 0 then some ⟨0, 0⟩ else none

def atomAt (cs : Nat → Option Commit) (c k : Nat) : Option Atom := (cs c).bind (·.rows k)

/-- `x` is an ancestor-or-equal of `c`. -/
inductive Anc (cs : Nat → Option Commit) : Nat → Nat → Prop
  | refl (c : Nat) : Anc cs c c
  | parent {x p c : Nat} {cm : Commit} : Anc cs x p → cs c = some cm → p ∈ cm.parents → Anc cs x c

/-- The ancestry check, by fuel. -/
def reach (cs : Nat → Option Commit) : Nat → Nat → Nat → Bool
  | 0, _, _ => false
  | fuel + 1, x, c => decide (x = c) ||
    match cs c with
    | some cm => cm.parents.any (fun p => reach cs fuel x p)
    | none => false

def isAnc (cs : Nat → Option Commit) (x c : Nat) : Bool := reach cs (c + 1) x c

/-- The highest-numbered common ancestor of `x` and `y`. -/
def mergeBase (s : State) (x y : Nat) : Option Nat :=
  (List.range s.next).reverse.find? (fun c => isAnc s.commits c x && isAnc s.commits c y)

def baseClock (s : State) (base : Option Nat) : Nat :=
  match base.bind s.commits with
  | some cm => cm.clock
  | none => 0

def baseAtom (s : State) (base : Option Nat) (k : Nat) : Option Atom :=
  base.bind (fun b => atomAt s.commits b k)

def addCommit (s : State) (cm : Commit) (a : Nat) : State where
  commits := upd s.commits s.next (some cm)
  next := s.next + 1
  branches := upd s.branches a (some ⟨s.next, cm.clock⟩)

def written (ws : List (Nat × Cell)) (k : Nat) : Option Cell := (ws.find? (·.1 == k)).map (·.2)

def commitRows (head : Nat → Option Atom) (ws : List (Nat × Cell)) (σ : Nat) : Nat → Option Atom :=
  fun k => match written ws k with
    | some c => store c σ
    | none => head k

inductive Op where
  | commit (a : Nat) (ws : List (Nat × Cell))
  | fork (a b : Nat)
  | merge (a b : Nat) (law : Nat → Cell → Cell → Cell → Cell)

def mergeInto (keep : KeepRule) (s : State) (a : Nat) (ba bb : Branch)
    (law : Nat → Cell → Cell → Cell → Cell) : State :=
  if isAnc s.commits bb.head ba.head then s
  else if isAnc s.commits ba.head bb.head then
    { s with branches := upd s.branches a (some ⟨bb.head, max ba.clock bb.clock⟩) }
  else
    let base := mergeBase s ba.head bb.head
    let clk := max (max ba.clock bb.clock) (baseClock s base) + 1
    addCommit s ⟨[ba.head, bb.head], clk, fun k => mergedAtom keep clk (law k) (baseAtom s base k)
      (atomAt s.commits ba.head k) (atomAt s.commits bb.head k)⟩ a

def step (keep : KeepRule) (s : State) : Op → State
  | .commit a ws =>
    match s.branches a with
    | some br =>
      match s.commits br.head with
      | some hm => addCommit s ⟨[br.head], br.clock + 1, commitRows hm.rows ws (br.clock + 1)⟩ a
      | none => s
    | none => s
  | .fork a b =>
    match s.branches a, s.branches b with
    | none, some bb => { s with branches := upd s.branches a (some bb) }
    | _, _ => s
  | .merge a b law =>
    match s.branches a, s.branches b with
    | some ba, some bb => mergeInto keep s a ba bb law
    | _, _ => s

def runWith (keep : KeepRule) (s : State) : List Op → State
  | [] => s
  | op :: ops => runWith keep (step keep s op) ops

/-- Production: every op from the initial home, merges by `keepTarget`. -/
def run (ops : List Op) : State := runWith keepTarget init ops

/-! The invariant. -/

/-- `a2` dominates `a1`: no lower stamp, and one stamp means one cell. -/
def Dom (a1 a2 : Atom) : Prop := a1.stamp ≤ a2.stamp ∧ (a1.stamp = a2.stamp → a1.cell = a2.cell)

def ParentsBelow (cs : Nat → Option Commit) : Prop :=
  ∀ c cm, cs c = some cm → ∀ p ∈ cm.parents, ∃ pm, cs p = some pm ∧ pm.clock < cm.clock

structure Inv (s : State) : Prop where
  fresh : ∀ c, s.next ≤ c → s.commits c = none
  parents : ParentsBelow s.commits
  stamps : ∀ c cm, s.commits c = some cm → ∀ k a, cm.rows k = some a → a.stamp ≤ cm.clock
  heads : ∀ br bm, s.branches br = some bm → ∃ hm, s.commits bm.head = some hm ∧ hm.clock ≤ bm.clock
  dom : ∀ k c1 c2, Anc s.commits c1 c2 → ∀ a1 a2,
    atomAt s.commits c1 k = some a1 → atomAt s.commits c2 k = some a2 → Dom a1 a2

theorem dom_refl (a : Atom) : Dom a a := ⟨Nat.le_refl _, fun _ => rfl⟩

theorem dom_fresh {a1 a2 : Atom} (h : a1.stamp < a2.stamp) : Dom a1 a2 :=
  ⟨Nat.le_of_lt h, fun e => absurd e (Nat.ne_of_lt h)⟩

theorem anc_clock {cs : Nat → Option Commit} (hp : ParentsBelow cs) {x c : Nat}
    (h : Anc cs x c) : ∀ {cm}, cs c = some cm → ∃ xm, cs x = some xm ∧ xm.clock ≤ cm.clock := by
  induction h with
  | refl => intro cm hc; exact ⟨cm, hc, Nat.le_refl _⟩
  | parent _ hc hpm ih =>
    intro cm' hc'
    rw [hc] at hc'
    injection hc' with hc'
    subst hc'
    obtain ⟨pm, hpp, hlt⟩ := hp _ _ hc _ hpm
    obtain ⟨xm, hx, hle⟩ := ih hpp
    exact ⟨xm, hx, Nat.le_trans hle (Nat.le_of_lt hlt)⟩

theorem anc_strict {cs : Nat → Option Commit} (hp : ParentsBelow cs) {x c : Nat}
    (h : Anc cs x c) : x = c ∨ ∀ {cm}, cs c = some cm → ∃ xm, cs x = some xm ∧ xm.clock < cm.clock := by
  cases h with
  | refl => exact Or.inl rfl
  | parent hxp hc hpm =>
    refine Or.inr fun hc' => ?_
    rw [hc] at hc'
    injection hc' with hc'
    subst hc'
    obtain ⟨pm, hpp, hlt⟩ := hp _ _ hc _ hpm
    obtain ⟨xm, hx, hle⟩ := anc_clock hp hxp hpp
    exact ⟨xm, hx, Nat.lt_of_le_of_lt hle hlt⟩

/-- An atom of an ancestor is stamped below a later commit's clock. -/
theorem below_clock {s : State} (hs : Inv s) {c1 p : Nat} {pm : Commit} {a1 : Atom} {k : Nat}
    (hanc : Anc s.commits c1 p) (hp : s.commits p = some pm) (ha : atomAt s.commits c1 k = some a1) :
    a1.stamp ≤ pm.clock := by
  obtain ⟨xm, hx, hle⟩ := anc_clock hs.parents hanc hp
  simp only [atomAt, hx, Option.bind_some] at ha
  exact Nat.le_trans (hs.stamps _ _ hx _ _ ha) hle

theorem reach_sound (cs : Nat → Option Commit) :
    ∀ (fuel x c : Nat), reach cs fuel x c = true → Anc cs x c
  | 0, _, _, h => by simp [reach] at h
  | fuel + 1, x, c, h => by
    simp only [reach, Bool.or_eq_true, decide_eq_true_eq] at h
    rcases h with rfl | h
    · exact Anc.refl x
    · split at h
      · rename_i cm hc
        obtain ⟨p, hp, hr⟩ := List.any_eq_true.mp h
        exact Anc.parent (reach_sound cs fuel x p hr) hc hp
      · simp at h

theorem merge_base_common {s : State} {x y b : Nat} (h : mergeBase s x y = some b) :
    Anc s.commits b x ∧ Anc s.commits b y := by
  have := List.find?_some h
  simp only [Bool.and_eq_true] at this
  exact ⟨reach_sound _ _ _ _ this.1, reach_sound _ _ _ _ this.2⟩

/-! Adding a commit. -/

section add
variable {s : State} {cm : Commit} {a : Nat}

theorem ne_next (hs : Inv s) {p : Nat} {pm : Commit} (hp : s.commits p = some pm) : p ≠ s.next :=
  fun e => by rw [e, hs.fresh _ (Nat.le_refl _)] at hp; cases hp

theorem lift (hs : Inv s) {p : Nat} {pm : Commit} (hp : s.commits p = some pm) :
    upd s.commits s.next (some cm) p = some pm := by
  have : p ≠ s.next := fun e => by rw [e, hs.fresh _ (Nat.le_refl _)] at hp; cases hp
  simp [upd, this, hp]

theorem anc_old (hs : Inv s) {x c : Nat} (h : Anc (upd s.commits s.next (some cm)) x c) :
    c ≠ s.next → Anc s.commits x c := by
  induction h with
  | refl => intro _; exact Anc.refl _
  | parent _ hc hpm ih =>
    intro ne
    simp only [upd, ne, ite_false] at hc
    obtain ⟨pm, hpp, _⟩ := hs.parents _ _ hc _ hpm
    exact Anc.parent (ih (ne_next hs hpp)) hc hpm

theorem anc_top (hs : Inv s) (hpar : ∀ p ∈ cm.parents, ∃ pm, s.commits p = some pm ∧ pm.clock < cm.clock)
    {x c : Nat} (h : Anc (upd s.commits s.next (some cm)) x c) (e : c = s.next) :
    x = s.next ∨ ∃ p ∈ cm.parents, Anc s.commits x p := by
  cases h with
  | refl => exact Or.inl e
  | parent hxp hc hpm =>
    subst e
    simp only [upd, ite_true] at hc
    injection hc with hc
    subst hc
    obtain ⟨pm, hpp, _⟩ := hpar _ hpm
    exact Or.inr ⟨_, hpm, anc_old hs hxp (ne_next hs hpp)⟩

theorem not_anc_of_fresh (hs : Inv s) {c : Nat} (h : Anc s.commits s.next c)
    (hc : (s.commits c).isSome) : False := by
  obtain ⟨cm', hcm⟩ := Option.isSome_iff_exists.mp hc
  obtain ⟨xm, hx, _⟩ := anc_clock hs.parents h hcm
  rw [hs.fresh _ (Nat.le_refl _)] at hx
  cases hx

theorem inv_addCommit (hs : Inv s)
    (hpar : ∀ p ∈ cm.parents, ∃ pm, s.commits p = some pm ∧ pm.clock < cm.clock)
    (hst : ∀ k x, cm.rows k = some x → x.stamp ≤ cm.clock)
    (hdom : ∀ k p, p ∈ cm.parents → ∀ c1, Anc s.commits c1 p → ∀ a1 a2,
      atomAt s.commits c1 k = some a1 → cm.rows k = some a2 → Dom a1 a2) :
    Inv (addCommit s cm a) := by
  have atom_new : ∀ c k, c ≠ s.next →
      atomAt (upd s.commits s.next (some cm)) c k = atomAt s.commits c k := fun c k ne => by
    simp [atomAt, upd, ne]
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro c hc
    have ne : c ≠ s.next := by simp [addCommit] at hc; omega
    simp only [addCommit, upd, ne, ite_false]
    exact hs.fresh c (by simp [addCommit] at hc; omega)
  · intro c cm' hc p hp
    simp only [addCommit, upd] at hc
    split at hc
    · injection hc with hc
      subst hc
      obtain ⟨pm, hpp, hlt⟩ := hpar p hp
      exact ⟨pm, lift hs hpp, hlt⟩
    · obtain ⟨pm, hpp, hlt⟩ := hs.parents c cm' hc p hp
      exact ⟨pm, lift hs hpp, hlt⟩
  · intro c cm' hc k x hx
    simp only [addCommit, upd] at hc
    split at hc
    · injection hc with hc
      subst hc
      exact hst k x hx
    · exact hs.stamps c cm' hc k x hx
  · intro br bm hb
    simp only [addCommit, upd] at hb
    split at hb
    · injection hb with hb
      subst hb
      exact ⟨cm, by simp [addCommit, upd], Nat.le_refl _⟩
    · obtain ⟨hm, hh, hle⟩ := hs.heads br bm hb
      exact ⟨hm, lift hs hh, hle⟩
  · intro k c1 c2 hanc a1 a2 h1 h2
    simp only [addCommit] at hanc h1 h2
    by_cases e2 : c2 = s.next
    · subst e2
      by_cases e1 : c1 = s.next
      · subst e1
        rw [h1] at h2
        injection h2 with h2
        subst h2
        exact dom_refl _
      · rcases anc_top hs hpar hanc rfl with e | ⟨p, hp, hold⟩
        · exact absurd e e1
        · rw [atom_new _ _ e1] at h1
          simp only [atomAt, upd, ite_true, Option.bind_some] at h2
          exact hdom k p hp c1 hold a1 a2 h1 h2
    · have hold := anc_old hs hanc e2
      rw [atom_new _ _ e2] at h2
      have e1 : c1 ≠ s.next := by
        intro e1
        subst e1
        refine not_anc_of_fresh hs hold ?_
        cases hc : s.commits c2 <;> simp_all [atomAt]
      rw [atom_new _ _ e1] at h1
      exact hs.dom k c1 c2 hold a1 a2 h1 h2

end add

/-! Each op keeps the invariant. -/

theorem inv_branches {s : State} (hs : Inv s) (a : Nat) (b : Branch)
    (hb : ∃ hm, s.commits b.head = some hm ∧ hm.clock ≤ b.clock) :
    Inv { s with branches := upd s.branches a (some b) } := by
  refine ⟨hs.fresh, hs.parents, hs.stamps, ?_, hs.dom⟩
  intro br bm h
  simp only [upd] at h
  split at h
  · injection h with h
    subst h
    exact hb
  · exact hs.heads br bm h

theorem inv_commit {s : State} (hs : Inv s) (a : Nat) (br : Branch) (hm : Commit)
    (hh : s.commits br.head = some hm) (hle : hm.clock ≤ br.clock) (ws : List (Nat × Cell)) :
    Inv (addCommit s ⟨[br.head], br.clock + 1, commitRows hm.rows ws (br.clock + 1)⟩ a) := by
  apply inv_addCommit hs
  · intro p hp
    simp only [List.mem_singleton] at hp
    subst hp
    exact ⟨hm, hh, show hm.clock < br.clock + 1 by omega⟩
  · intro k x hx
    simp only [commitRows] at hx
    split at hx
    · exact Nat.le_of_eq (store_some hx).1
    · have := hs.stamps _ _ hh k x hx
      show x.stamp ≤ br.clock + 1
      omega
  · intro k p hp c1 hanc a1 a2 h1 h2
    simp only [List.mem_singleton] at hp
    subst hp
    simp only [commitRows] at h2
    split at h2
    · have := below_clock hs hanc hh h1
      apply dom_fresh
      rw [(store_some h2).1]
      omega
    · exact hs.dom k c1 _ hanc a1 a2 h1 (by simp [atomAt, hh, h2])

theorem keep_cases {base t src : Option Atom} {m : Cell} (h : keepTarget base t src m = true) :
    t = src ∨ ∃ b x, base = some b ∧ src = some x ∧ b.stamp = x.stamp := by
  simp only [keepTarget, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at h
  rcases h.2 with e | u
  · exact Or.inl e
  · right
    cases base with
    | none => simp [unchanged] at u
    | some b =>
      cases src with
      | none => simp [unchanged] at u
      | some x => exact ⟨b, x, rfl, rfl, by simpa [unchanged] using u⟩

theorem inv_merge {s : State} (hs : Inv s) (a : Nat) (ba bb : Branch)
    (hA : ∃ hm, s.commits ba.head = some hm ∧ hm.clock ≤ ba.clock)
    (hB : ∃ hm, s.commits bb.head = some hm ∧ hm.clock ≤ bb.clock)
    (law : Nat → Cell → Cell → Cell → Cell) :
    Inv (mergeInto keepTarget s a ba bb law) := by
  obtain ⟨am, hAm, hAle⟩ := hA
  obtain ⟨bm, hBm, hBle⟩ := hB
  unfold mergeInto
  split
  · exact hs
  split
  · exact inv_branches hs a _ ⟨bm, hBm, Nat.le_trans hBle (Nat.le_max_right _ _)⟩
  dsimp only
  generalize hbase : mergeBase s ba.head bb.head = base
  have clkA : ba.clock < max (max ba.clock bb.clock) (baseClock s base) + 1 := by omega
  have clkB : bb.clock < max (max ba.clock bb.clock) (baseClock s base) + 1 := by omega
  generalize max (max ba.clock bb.clock) (baseClock s base) + 1 = clk at clkA clkB
  apply inv_addCommit hs
  · intro p hp
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hp
    rcases hp with rfl | rfl
    · exact ⟨am, hAm, by simp only; omega⟩
    · exact ⟨bm, hBm, by simp only; omega⟩
  · intro k x hx
    simp only [mergedAtom] at hx
    split at hx
    · have := hs.stamps _ _ hAm k x (by simpa [atomAt, hAm] using hx)
      simp only; omega
    · exact Nat.le_of_eq (store_some hx).1
  · intro k p hp c1 hanc a1 a2 h1 h2
    simp only [mergedAtom] at h2
    split at h2
    · rename_i hk
      have hT : atomAt s.commits ba.head k = some a2 := h2
      simp only [List.mem_cons, List.not_mem_nil, or_false] at hp
      rcases hp with rfl | rfl
      · exact hs.dom k c1 _ hanc a1 a2 h1 hT
      · rcases keep_cases hk with e | ⟨bx, sx, hb, hsx, hst⟩
        · exact hs.dom k c1 _ hanc a1 a2 h1 (e ▸ hT)
        · cases base with
          | none => simp [baseAtom] at hb
          | some β =>
            obtain ⟨ancA, ancB⟩ := merge_base_common hbase
            simp only [baseAtom, Option.bind_some] at hb
            have d1 := hs.dom k c1 _ hanc a1 sx h1 hsx
            have d2 := hs.dom k β _ ancA bx a2 hb hT
            have d3 := hs.dom k β _ ancB bx sx hb hsx
            refine ⟨by have := d1.1; have := d2.1; omega, fun e => ?_⟩
            have e1 : a1.stamp = sx.stamp := by have := d1.1; have := d2.1; omega
            have e2 : bx.stamp = a2.stamp := by have := d1.1; have := d2.1; omega
            rw [d1.2 e1, ← d3.2 hst, d2.2 e2]
    · apply dom_fresh
      rw [(store_some h2).1]
      simp only [List.mem_cons, List.not_mem_nil, or_false] at hp
      rcases hp with rfl | rfl
      · have := below_clock hs hanc hAm h1; omega
      · have := below_clock hs hanc hBm h1; omega

theorem inv_step {s : State} (hs : Inv s) (op : Op) : Inv (step keepTarget s op) := by
  cases op with
  | commit a ws =>
    simp only [step]
    split
    · rename_i br hb
      split
      · rename_i hm hh
        obtain ⟨hm', hh', hle⟩ := hs.heads a br hb
        rw [hh] at hh'
        injection hh' with hh'
        subst hh'
        exact inv_commit hs a br hm hh hle ws
      · exact hs
    · exact hs
  | fork a b =>
    simp only [step]
    split
    · rename_i bb _ hb
      exact inv_branches hs a bb (hs.heads b bb hb)
    · exact hs
  | merge a b law =>
    simp only [step]
    split
    · rename_i ba bb ha hb
      exact inv_merge hs a ba bb (hs.heads a ba ha) (hs.heads b bb hb) law
    · exact hs

theorem inv_init : Inv init := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro c hc
    simp only [init] at hc ⊢
    simp; omega
  · intro c cm hc p hp
    simp only [init] at hc
    split at hc
    · injection hc with hc; subst hc; simp at hp
    · cases hc
  · intro c cm hc k x hx
    simp only [init] at hc
    split at hc
    · injection hc with hc; subst hc; simp at hx
    · cases hc
  · intro br bm hb
    simp only [init] at hb
    split at hb
    · injection hb with hb; subst hb; exact ⟨⟨[], 0, fun _ => none⟩, by simp [init], Nat.le_refl _⟩
    · cases hb
  · intro k c1 c2 _ a1 a2 h1 _
    simp only [atomAt, init] at h1
    split at h1 <;> simp at h1

theorem inv_runWith : ∀ (s : State) (ops : List Op), Inv s → Inv (runWith keepTarget s ops)
  | _, [], hs => hs
  | s, op :: ops, hs => inv_runWith (step keepTarget s op) ops (inv_step hs op)

theorem inv_run (ops : List Op) : Inv (run ops) := inv_runWith init ops inv_init

/-! The guarantees. -/

/-- **Lamport soundness.** Along ancestry, one stamp at one key is one
cell: a base and a side it descends from that carry one stamp hold one
cell, which is what makes the merge's stamp skip sound. -/
theorem lamport_sound (ops : List Op) (k c1 c2 : Nat) (hanc : Anc (run ops).commits c1 c2)
    (a1 a2 : Atom) (h1 : atomAt (run ops).commits c1 k = some a1)
    (h2 : atomAt (run ops).commits c2 k = some a2) (e : a1.stamp = a2.stamp) : a1.cell = a2.cell :=
  ((inv_run ops).dom k c1 c2 hanc a1 a2 h1 h2).2 e

/-- Along ancestry a key's stamp never falls. -/
theorem stamps_rise_along_ancestry (ops : List Op) (k c1 c2 : Nat)
    (hanc : Anc (run ops).commits c1 c2) (a1 a2 : Atom)
    (h1 : atomAt (run ops).commits c1 k = some a1) (h2 : atomAt (run ops).commits c2 k = some a2) :
    a1.stamp ≤ a2.stamp :=
  ((inv_run ops).dom k c1 c2 hanc a1 a2 h1 h2).1

/-- Every commit's clock exceeds every proper ancestor's. -/
theorem ancestor_clock_below (ops : List Op) (x c : Nat) (cm : Commit)
    (hanc : Anc (run ops).commits x c) (ne : x ≠ c) (hc : (run ops).commits c = some cm) :
    ∃ xm, (run ops).commits x = some xm ∧ xm.clock < cm.clock := by
  rcases anc_strict (inv_run ops).parents hanc with e | h
  · exact absurd e ne
  · exact h hc

/-- A branch's clock is at least its head commit's. -/
theorem branch_clock_covers_head (ops : List Op) (br : Nat) (bm : Branch)
    (hb : (run ops).branches br = some bm) :
    ∃ hm, (run ops).commits bm.head = some hm ∧ hm.clock ≤ bm.clock :=
  (inv_run ops).heads br bm hb

/-! Witnesses. Key `7`; commit ids count from the root `0`. -/

/-- Main and branch 1 each write key 7 once, concurrently. -/
def concurrentOps : List Op :=
  [.fork 1 0, .commit 0 [(7, .present 5)], .commit 1 [(7, .present 9)]]

/-- **Concurrent commits share stamps**: neither of commits 1 and 2 is an
ancestor of the other, both stamp key 7 with 1, and their cells differ, so
stamps cannot decide between a merge's target and source. -/
theorem concurrent_commits_share_stamps :
    ¬Anc (run concurrentOps).commits 1 2 ∧ ¬Anc (run concurrentOps).commits 2 1 ∧
      atomAt (run concurrentOps).commits 1 7 = some ⟨1, .present 5⟩ ∧
      atomAt (run concurrentOps).commits 2 7 = some ⟨1, .present 9⟩ := by
  have hp := (inv_run concurrentOps).parents
  have c1 : (run concurrentOps).commits 1 = some ⟨[0], 1, _⟩ := rfl
  have c2 : (run concurrentOps).commits 2 = some ⟨[0], 1, _⟩ := rfl
  refine ⟨fun h => ?_, fun h => ?_, by decide, by decide⟩
  · rcases anc_strict hp h with e | h
    · cases e
    · obtain ⟨xm, hx, hlt⟩ := h c2
      rw [c1] at hx; injection hx with hx; subst hx; simp at hlt
  · rcases anc_strict hp h with e | h
    · cases e
    · obtain ⟨xm, hx, hlt⟩ := h c1
      rw [c2] at hx; injection hx with hx; subst hx; simp at hlt

/-- Keep the target's atom whenever the merged cell is the target's. -/
def naiveKeep : KeepRule := fun _ t _ m => decide (m = cellOf t)

def targetLaw : Nat → Cell → Cell → Cell → Cell := fun _ => resolvedLaw (some .target)

/-- Branch 1 writes key 7 twice (5 at stamp 1, then 9 at stamp 2); main
writes 9 once at stamp 1; branch 1 merges into main. Both sides agree on 9. -/
def collidingOps : List Op :=
  [.fork 1 0, .commit 1 [(7, .present 5)], .commit 1 [(7, .present 9)],
    .commit 0 [(7, .present 9)], .merge 0 1 targetLaw]

/-- **The keep rule's extra condition is load-bearing.** Under the naive
rule the merge commit 4 keeps main's atom (stamp 1, cell 9) while its
ancestor commit 1 holds stamp 1 with cell 5: a later merge with base 1
would skip key 7 as unchanged and lose the 9. Under `keepTarget` the merge
rewrites key 7 at its own clock 3. -/
theorem naive_keep_breaks_lamport :
    Anc (runWith naiveKeep init collidingOps).commits 1 4 ∧
      atomAt (runWith naiveKeep init collidingOps).commits 1 7 = some ⟨1, .present 5⟩ ∧
      atomAt (runWith naiveKeep init collidingOps).commits 4 7 = some ⟨1, .present 9⟩ ∧
      atomAt (run collidingOps).commits 4 7 = some ⟨3, .present 9⟩ :=
  ⟨reach_sound _ 5 1 4 (by decide), by decide, by decide, by decide⟩

/-! The conformance vector. -/

def opOf (op a b : Nat) : Op :=
  match op with
  | 0 => .commit a []
  | 1 => .fork a b
  | _ => .merge a b targetLaw

def clockOf (s : State) (a : Nat) : Nat :=
  match s.branches a with
  | some b => b.clock
  | none => 0

/-- Each row: `[op (0 commit, 1 fork, 2 merge), a, b, a's clock after]`. -/
def replayClock : State → List (List Nat) → Bool
  | _, [] => true
  | s, [op, a, b, clk] :: rest =>
    let s' := step keepTarget s (opOf op a b)
    clockOf s' a == clk && replayClock s' rest
  | _, _ :: _ => false

def clockVector : Array Nat :=
  #[0, 0, 0, 1,
    0, 0, 0, 2,
    1, 1, 0, 2,
    1, 2, 0, 2,
    0, 1, 0, 3,
    0, 2, 0, 3,
    0, 2, 0, 4,
    0, 2, 0, 5,
    0, 2, 0, 6,
    0, 2, 0, 7,
    2, 1, 2, 8,
    2, 1, 2, 8,
    2, 2, 1, 8,
    0, 0, 0, 3,
    2, 0, 2, 9,
    0, 1, 0, 9,
    2, 0, 1, 10,
    2, 1, 0, 10]

theorem clock_vector_conforms : replayClock init (rows 4 clockVector.toList) = true := by
  decide +kernel

end FieldMergeClock
