/- Assumptions & Code-Path Map
Fixed authenticated identities. crates/worth-store/src/cluster/witness.rs
bind/verify/publish require independent exclusive non-rollback custody for a live
voter. The verified inputs represent those checks.
crates/worth-store/src/cluster/election.rs begin_pre_vote, pre_vote and campaign
require an inactive window, distinct fresh support and both witnesses
(campaign_requires_support, decisions_conform). Pre-votes leave no grant. Reachable
overapproximates real grants by admitting any verified ballot, even without a prior
probe. Its term is the last winning term. Individual terms and expiry are inputs to
pre-vote. peer adopts the durable reply term on pre-vote and append refusals.
Quint and Rust cover transport and crash cuts outside this abstraction.
crates/worth-store/src/cluster/election.rs campaign/vote/win: preserve the grant
history across crashes. Failed campaigns may leave grants in skipped terms. Recheck
eligibility at the election cut. A win includes the local barrier write.
crates/worth-store/src/cluster/replication.rs publish/append/commit: model one
position at a time.
A successful follower catch-up copies a continuous prefix through the
leader tip, coalescing intermediate transfers. A lost reply stutters.
crates/worth-store/src/cluster/snapshot.rs install: keep the logical entries ending
at the snapshot boundary as ghost data. Archive progress is an external input.
Prefix equality abstracts the digest under collision freedom. Unique term
and index identify a single leader's payload. Standalone and replica opens
cannot vote. Excludes byte corruption, interleaved transfer fragments,
transport, provider actions and clock validation. Quint checks delayed
messages. Rust voter_recovery/conformance exercises the guards below.

Rust witnesses:
  crates/worth-store/tests/suite/voter_recovery/conformance.rs::vote_replay_conflict_and_snapshot_decisions_match_lean
-/
namespace ClusterQuorum

inductive V where | a | b | third deriving DecidableEq
-- A majority is named by its excluded voter.
theorem majority_intersection (p q : V) : ∃ v : V, v ≠ p ∧ v ≠ q := by
  cases p <;> cases q <;>
    first | exact ⟨.a, by decide⟩ | exact ⟨.b, by decide⟩ | exact ⟨.third, by decide⟩

abbrev Coord := Nat × Nat -- (term, LSN)
abbrev History := List (Coord × Nat) -- opaque payload identity
structure Log where
  base : History
  wal : History

def Log.entries (l : Log) := l.base ++ l.wal
def tip (xs : History) : Coord := (xs.getLast?.getD ((0,0),0)).1
def Later (x y : History) :=
  (tip x).1 > (tip y).1 ∨ ((tip x).1 = (tip y).1 ∧ (tip x).2 > (tip y).2)
def Fresh (x y : History) := Later x y ∨ x = y
instance (x y : History) : Decidable (Fresh x y) := by unfold Fresh Later; infer_instance

theorem Fresh.trans {x y z : History} (a : Fresh x y) (b : Fresh y z) : Fresh x z := by
  rcases a with a | rfl
  · rcases b with b | rfl
    · left; unfold Later at *; omega
    · exact Or.inl a
  · exact b

theorem Fresh.antisymm {x y : History} (a : Fresh x y) (b : Fresh y x) : x = y := by
  rcases a with a | e
  · rcases b with b | e
    · unfold Later at *; omega
    · exact e.symm
  · exact e

structure State where
  term : Nat
  leader : V
  log : V → Log
  grants : List (V × Nat × V)
  commits : List History

def init : State := ⟨0, .a, fun _ => ⟨[], []⟩, [], []⟩
def State.atV (s : State) (v : V) := (s.log v).entries
def State.head (s : State) := s.atV s.leader
def Eligible (s : State) (p c : V) :=
  ∀ v, v ≠ p → Fresh (s.atV c) (s.atV v)

def preVoteDecision (s : State) (v : V) (here next : Nat) (c : V) (verified active : Bool) :=
  verified && !active && decide (here < next) && decide (Fresh (s.atV c) (s.atV v))

def observeTerm (localTerm durable : Nat) := max localTerm durable

theorem retry_after_refusal (localTerm durable : Nat) (higher : localTerm < durable) :
    observeTerm localTerm durable + 1 = durable + 1 := by
  simp [observeTerm, Nat.max_eq_right (Nat.le_of_lt higher)]

def campaignDecision (s : State) (c v : V) (localTerm here : Nat)
    (own peer active : Bool) :=
  own && decide (v ≠ c) && preVoteDecision s v here (localTerm + 1) c peer active

theorem campaign_requires_support (s : State) (c v : V) (t u : Nat) (a b active : Bool)
    (ok : campaignDecision s c v t u a b active = true) :
    a = true ∧ b = true ∧ active = false ∧ v ≠ c ∧ u < t + 1 ∧ Fresh (s.atV c) (s.atV v) := by
  simp [campaignDecision, preVoteDecision] at ok
  exact ⟨ok.1.1, ok.2.1.1.1, ok.2.1.1.2, ok.1.2, ok.2.1.2, ok.2.2⟩

def voteDecision (s : State) (v : V) (t : Nat) (c : V) (verified : Bool) :=
  verified && decide (s.term < t) && decide (Fresh (s.atV c) (s.atV v)) &&
  s.grants.all fun g => decide (g.1 ≠ v ∨ g.2.1 < t ∨ (g.2.1 = t ∧ g.2.2 = c))

theorem unverified_cannot_vote (s : State) (v : V) (t : Nat) (c : V) :
    voteDecision s v t c false = false := by simp [voteDecision]

def appendDecision (prev localLog incoming : History) (commits : List History) :=
  decide (prev <+: localLog) && decide (prev <+: incoming) &&
  (decide (localLog <+: incoming) ||
    !(commits.any fun xs => decide (xs <+: localLog) && !decide (xs <+: incoming)))

def snapshotDecision (xs : History) (commits : List History) (archived : Nat) :=
  decide (xs ∈ commits) && decide ((tip xs).2 ≤ archived)

def grant (s : State) (v : V) (t : Nat) (c : V) : State :=
  {s with grants := (v,t,c) :: s.grants}

def extend (s : State) (c : V) (t : Nat) : State :=
  let l := s.log c
  let entry := ((t, (tip l.entries).2 + 1), 0)
  {s with term := t, leader := c, log := fun v => if v = c then ⟨l.base, l.wal ++ [entry]⟩ else s.log v}

def copyLog (s : State) (dst src : V) (snapshot : Bool) : State :=
  let xs := s.atV src
  let copy : Log := if snapshot then ⟨xs, []⟩ else ⟨[], xs⟩
  {s with log := fun v => if v = dst then copy else s.log v}

def commit (s : State) : State := {s with commits := s.head :: s.commits}

inductive Reachable : State → Prop
  | genesis : Reachable init
  | vote {s v t c} (r : Reachable s) (ok : voteDecision s v t c true = true) :
      Reachable (grant s v t c)
  | win {s p c t} (r : Reachable s) (fresh : s.term < t) (self : c ≠ p)
      (votes : ∀ v, v ≠ p → (v,t,c) ∈ s.grants) (ok : Eligible s p c) :
      Reachable (extend s c t)
  | propose {s} (r : Reachable s) (ready : s.head ∈ s.commits) :
      Reachable (extend s s.leader s.term)
  | replicate {s dst prev} (r : Reachable s)
      (ok : appendDecision prev (s.atV dst) s.head s.commits = true) :
      Reachable (copyLog s dst s.leader false)
  | publish {s p} (r : Reachable s) (active : 0 < s.term)
      (quorum : ∀ v, v ≠ p → s.atV v = s.head) : Reachable (commit s)
  | install {s dst src archived} (r : Reachable s)
      (ok : snapshotDecision (s.atV src) s.commits archived = true)
      (newer : Fresh (s.atV src) (s.atV dst)) :
      Reachable (copyLog s dst src true)

theorem vote_uniqueness {s : State} (r : Reachable s) :
    ∀ v t x y, (v,t,x) ∈ s.grants → (v,t,y) ∈ s.grants → x = y := by
  induction r with
  | @vote s v t c _ ok ih =>
    have free : ∀ x, (v,t,x) ∈ s.grants → x = c := by
      intro x hx
      have all := List.all_eq_true.mp (Bool.and_eq_true_iff.mp ok).2
      simpa using all (v,t,x) hx
    intro i k x y a b
    simp only [grant, List.mem_cons, Prod.mk.injEq] at a b
    rcases a with ⟨rfl,rfl,rfl⟩ | a
    · rcases b with ⟨_,_,rfl⟩ | b
      · rfl
      · exact (free _ b).symm
    · rcases b with ⟨rfl,rfl,rfl⟩ | b
      · exact free _ a
      · exact ih _ _ _ _ a b
  | genesis => simp [init]
  | win _ _ _ _ _ ih | propose _ _ ih | replicate _ _ ih
  | publish _ _ _ ih | install _ _ _ ih => exact ih

theorem one_leader {s : State} (r : Reachable s) (p q x y : V) (t : Nat)
    (a : ∀ v, v ≠ p → (v,t,x) ∈ s.grants)
    (b : ∀ v, v ≠ q → (v,t,y) ∈ s.grants) : x = y := by
  obtain ⟨v,h,k⟩ := majority_intersection p q
  exact vote_uniqueness r v t x y (a v h) (b v k)

-- A majority remains at or above each published coordinate. Any voter
-- at or above that coordinate retains the entire corresponding prefix.
def Protected (s : State) (xs : History) :=
  (∃ p, ∀ v, v ≠ p → Fresh (s.atV v) xs) ∧
  (∀ v, Fresh (s.atV v) xs → xs <+: s.atV v)

structure Safe (s : State) : Prop where
  current : (tip s.head).1 = s.term
  latest : ∀ v, Fresh s.head (s.atV v)
  protectedLog : ∀ xs ∈ s.commits, Protected s xs

theorem selected {s : State} {xs : History} (h : Protected s xs)
    {p c : V} (ok : Eligible s p c) : xs <+: s.atV c := by
  obtain ⟨q,supported⟩ := h.1
  obtain ⟨v,a,b⟩ := majority_intersection p q
  exact h.2 c ((ok v a).trans (supported v b))

theorem Safe.grow {s : State} (h : Safe s) (c : V) (t : Nat)
    (newTerm : s.term < t ∨ (s.term = t ∧ c = s.leader))
    (keep : ∀ xs ∈ s.commits, xs <+: s.atV c) : Safe (extend s c t) := by
  let out := extend s c t
  let entry := (t, (tip (s.atV c)).2 + 1)
  have head : out.head = s.atV c ++ [(entry,0)] := by
    simp [out, State.head, State.atV, extend, Log.entries, entry]
  have atC : out.atV c = out.head := rfl
  have other (v : V) (e : v ≠ c) : out.atV v = s.atV v := by
    simp [out, State.atV, extend, e]
  have endPos : tip out.head = entry := by rw [head]; simp [tip]
  have later : Fresh out.head s.head := by
    left; unfold Later; rw [endPos, h.current]
    rcases newTerm with ht | ⟨ht,eq⟩
    · exact Or.inl ht
    · right; exact ⟨ht.symm, by simp [entry, eq, State.head]⟩
  have latest (v : V) : Fresh out.head (out.atV v) := by
    by_cases e : v = c
    · rw [e, atC]; exact Or.inr rfl
    · rw [other v e]; exact later.trans (h.latest v)
  refine ⟨?_, latest, ?_⟩
  · change (tip out.head).1 = t
    rw [endPos]
  intro xs hx
  obtain ⟨⟨p,support⟩,ext⟩ := h.protectedLog xs hx
  refine ⟨⟨p, ?_⟩, ?_⟩
  · intro v ne
    change Fresh (out.atV v) xs
    by_cases e : v = c
    · rw [e, atC]
      exact later.trans ((h.latest v).trans (support v ne))
    · rw [other v e]; exact support v ne
  · intro v ge
    change Fresh (out.atV v) xs at ge
    change xs <+: out.atV v
    by_cases e : v = c
    · rw [e, atC, head]
      obtain ⟨tail,he⟩ := keep xs hx
      exact ⟨tail ++ [(entry,0)], by rw [← List.append_assoc, he]⟩
    · rw [other v e] at ge ⊢; exact ext v ge

theorem Safe.copy {s : State} (h : Safe s) (dst src : V) (snap : Bool)
    (newer : Fresh (s.atV src) (s.atV dst)) : Safe (copyLog s dst src snap) := by
  let out := copyLog s dst src snap
  let f := fun v => if v = dst then src else v
  have eq (v : V) : out.atV v = s.atV (f v) := by
    by_cases e : v = dst <;> cases snap <;>
      simp [out, f, State.atV, copyLog, Log.entries, e]
  have forward (v : V) : Fresh (out.atV v) (s.atV v) := by
    rw [eq]; unfold f; split
    next e => rw [e]; exact newer
    next => exact Or.inr rfl
  have head : out.head = s.head := by
    apply Fresh.antisymm (forward s.leader)
    change Fresh s.head (out.atV s.leader)
    rw [eq]; exact h.latest _
  constructor
  · change (tip out.head).1 = s.term
    rw [head]; exact h.current
  · intro v
    change Fresh out.head (out.atV v)
    rw [head, eq]; exact h.latest _
  · intro xs hx
    obtain ⟨⟨p, support⟩, ext⟩ := h.protectedLog xs hx
    refine ⟨⟨p, fun v ne => (forward v).trans (support v ne)⟩, ?_⟩
    intro v ge
    change Fresh (out.atV v) xs at ge
    change xs <+: out.atV v
    rw [eq] at ge ⊢; exact ext _ ge

theorem invariant {s : State} (r : Reachable s) : Safe s := by
  induction r with
  | genesis => exact ⟨rfl, fun _ => Or.inr rfl, by simp [init]⟩
  | vote _ _ ih => exact ⟨ih.current, ih.latest, ih.protectedLog⟩
  | win _ fresh _ _ ok ih =>
    exact ih.grow _ _ (Or.inl fresh) fun xs hx => selected (ih.protectedLog xs hx) ok
  | @propose s _ _ ih =>
    apply ih.grow _ _ (Or.inr ⟨rfl, rfl⟩)
    intro xs hx
    obtain ⟨⟨p, support⟩, ext⟩ := ih.protectedLog xs hx
    obtain ⟨v,ne,_⟩ := majority_intersection p p
    exact ext _ ((ih.latest v).trans (support v ne))
  | replicate _ _ ih => exact ih.copy _ _ _ (ih.latest _)
  | install _ _ newer ih => exact ih.copy _ _ _ newer
  | @publish s p _ _ quorum ih =>
    refine ⟨ih.current, ih.latest, ?_⟩
    intro xs hx
    rcases List.mem_cons.mp hx with rfl | prev
    · refine ⟨⟨p, fun v ne => Or.inr (quorum v ne)⟩, ?_⟩
      intro v ge
      change Fresh (s.atV v) s.head at ge
      change s.head <+: s.atV v
      rw [ge.antisymm (ih.latest v)]
      exact List.prefix_refl _
    · exact ih.protectedLog xs prev

theorem leader_completeness {s : State} (r : Reachable s) (p c : V)
    (ok : Eligible s p c) : ∀ xs ∈ s.commits, xs <+: (s.log c).entries :=
  fun xs h => selected ((invariant r).protectedLog xs h) ok

-- A and B split the first term, then grant the third voter a later term.
def splitVotes := grant (grant init .a 1 .a) .b 1 .b
def nextVotes := grant (grant splitVotes .third 2 .third) .a 2 .third
theorem skipped_term_reachable : Reachable (extend nextVotes .third 2) := by
  apply Reachable.win (p := .b)
  · unfold nextVotes splitVotes
    repeat' first | apply Reachable.vote | exact Reachable.genesis | decide
  · decide
  · decide
  · intro v h; cases v <;> first | decide | contradiction
  · intro v _; cases v <;> decide

def voted := grant (grant init .a 1 .a) .b 1 .a
def barrier := extend voted .a 1
def landed := commit (copyLog barrier .b .a false)
def compact (s : State) (i : V) := copyLog s i i true
def install (s : State) (dst src : V) := copyLog s dst src true
def first : History := [((1,1),0)]
theorem landed_reachable : Reachable landed := by
  apply Reachable.publish (p := .third)
  · apply Reachable.replicate (prev := [])
    · apply Reachable.win (p := .third)
      · exact Reachable.vote (Reachable.vote .genesis (by decide)) (by decide)
      · decide
      · decide
      · intro v h; cases v <;> first | decide | contradiction
      · intro v _; cases v <;> decide
    · decide
  · decide
  · intro v h; cases v <;> first | decide | contradiction

theorem snapshot_reachable : Reachable (compact landed .a) :=
  Reachable.install (archived := 1) landed_reachable (by decide) (by decide)

theorem stale_vote_loses_commit : first ∈ (compact landed .a).commits ∧
    ¬ (first <+: ((compact landed .a).log .third).entries) := by decide

theorem donor_reachable : Reachable (install (compact landed .a) .third .a) :=
  Reachable.install (archived := 1) snapshot_reachable (by decide) (by decide)

-- Same term, different indices. The third voter has just the barrier.
def caughtUp := copyLog landed .third .a false
def pending := extend caughtUp .a 1
def published := commit (copyLog pending .b .a false)
theorem publication_reachable : Reachable published := by
  apply Reachable.publish (p := .third)
  · apply Reachable.replicate (prev := first)
    · apply Reachable.propose
      · exact Reachable.replicate (prev := []) landed_reachable (by decide)
      · decide
    · decide
  · decide
  · intro v h; cases v <;> first | decide | contradiction

theorem shorter_same_term_loses : published.head ∈ published.commits ∧
    (tip published.head).1 = (tip (published.atV .third)).1 ∧
    ¬ (published.head <+: published.atV .third) ∧
    voteDecision published .b 2 .third true = false := by decide

-- Missing-premise counterexample. A and C have an inherited term-1
-- entry. Term-2 B can still win a vote from C without that prefix.
def inherited : State :=
  ⟨3, .a, fun v => if v = .b then ⟨[], [((2,1),0)]⟩ else ⟨[], first⟩, [], []⟩
theorem older_quorum_is_insufficient :
    (∀ v, v ≠ V.b → (inherited.log v).entries = first) ∧
    Eligible inherited .a .b ∧ ¬ (first <+: (inherited.log .b).entries) := by
  refine ⟨?_,?_,by decide⟩
  · intro v h; simp [inherited,h,Log.entries]
  · intro v _; cases v <;> decide

-- The same executable guards as vote, replicate and install. The forged
-- history substitutes a different digest at an identical coordinate.
def forged : History := [((1,1),1)]
def decisions := [
  voteDecision (grant init .a 1 .a) .b 1 .a true,
  voteDecision voted .b 1 .a true,
  voteDecision voted .b 1 .third true,
  appendDecision forged (landed.atV .b) forged landed.commits,
  appendDecision [] (landed.atV .b) landed.head landed.commits,
  appendDecision [] (landed.atV .b) forged landed.commits,
  snapshotDecision (landed.atV .b) landed.commits 0,
  snapshotDecision (landed.atV .b) landed.commits 1,
  voteDecision (compact landed .b) .b 2 .third true,
  voteDecision published .b 2 .third true,
  campaignDecision init .a .b 0 0 true true false,
  preVoteDecision voted .b 1 2 .third true true,
  preVoteDecision voted .b 1 1 .third true false,
  preVoteDecision published .b 1 2 .third true false,
  preVoteDecision init .b 0 1 .a false false,
  voteDecision init .b 1 .a false,
  campaignDecision init .a .b 0 0 false true false,
  preVoteDecision voted .b 1 (observeTerm 0 1 + 1) .third true false]
def decisionVector : List Nat := [1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1]
theorem decisions_conform : decisions.map Bool.toNat = decisionVector := by decide
#print axioms leader_completeness
#print axioms vote_uniqueness
end ClusterQuorum
