/- Assumptions & Code-Path Map
majority_intersection, vote_uniqueness, leader_completeness. Authenticated,
fixed, non-cloned voters, collision-free prefix identity and atomic durable
replacement without rollback. cluster/election.rs campaign, vote, win retain
one grant per term, including across reboot. cluster/replication.rs append
and commit: collapse a term's barrier and following entries into one batch
identified by its unique term. A win extends the winner's logical log on
self alone or on a majority. A lost reply stutters. No direct commitment
of an inherited batch. cluster/snapshot.rs install preserves the logical
history (including the last term when the WAL is empty). Compaction moves
the whole committed log to the boundary. An old suffix may be superseded.
Outside this abstraction: partial replication within one term, reordered
network deliveries (Quint), byte/clock validity, object transfer, and
provider calls. Ordinary Store::open cannot vote. Decision vector exercises
same-term retry, digest equality and snapshot holds in Rust. Install may
copy a committed boundary to a lagging member. The concrete Rust model
uses (term, LSN) freshness and equal-coordinate digest equality.
-/
namespace ClusterQuorum

inductive V where | a | b | third deriving DecidableEq
-- Name a pair by its excluded member.
theorem majority_intersection (p q : V) : ∃ v : V, v ≠ p ∧ v ≠ q := by
  cases p <;> cases q <;>
    first | exact ⟨.a, by decide⟩ | exact ⟨.b, by decide⟩ | exact ⟨.third, by decide⟩

structure Log where
  base : List Nat
  wal : List Nat

def Log.entries (l : Log) := l.base ++ l.wal
def Log.tip (l : Log) := l.entries.getLast?.getD 0

structure State where
  term : Nat
  log : V → Log
  grants : List (V × Nat × V)
  commits : List (List Nat)

def init : State := ⟨0, fun _ => ⟨[], []⟩, [], []⟩
def Eligible (s : State) (p c : V) :=
  ∀ v, v ≠ p → (s.log v).tip ≤ (s.log c).tip

def elect (s : State) (c : V) (copies : V → Bool) (publish : Bool) : State :=
  let batch := (s.log c).entries ++ [s.term + 1]
  ⟨s.term + 1, fun v => if copies v then ⟨[], batch⟩ else s.log v,
   s.grants, if publish then batch :: s.commits else s.commits⟩

def compact (s : State) (i : V) : State :=
  { s with log := fun v => if v = i then ⟨(s.log v).entries, []⟩ else s.log v }

def install (s : State) (dst src : V) : State :=
  { s with log := fun v => if v = dst then ⟨(s.log src).entries, []⟩ else s.log v }

inductive Reachable : State → Prop
  | genesis : Reachable init
  | grant {s v t c} (r : Reachable s) (fresh : s.term < t)
      (free : ∀ x, (v,t,x) ∈ s.grants → x = c) :
      Reachable { s with grants := (v,t,c) :: s.grants }
  | win {s p c copies publish} (r : Reachable s) (votes : ∀ v, v ≠ p →
        (v,s.term+1,c) ∈ s.grants) (ok : Eligible s p c)
      (self : copies c = true)
      (quorum : publish = true → ∃ q, ∀ v, v ≠ q → copies v = true) :
      Reachable (elect s c copies publish)
  | snapshot {s i} (r : Reachable s) (durable : (s.log i).entries ∈ s.commits) :
      Reachable (compact s i)
  | catchup {s dst src} (r : Reachable s) (durable : (s.log src).entries ∈ s.commits)
      (newer : (s.log dst).tip ≤ (s.log src).tip) :
      Reachable (install s dst src)

theorem vote_uniqueness {s : State} (r : Reachable s) :
    ∀ v t x y, (v,t,x) ∈ s.grants → (v,t,y) ∈ s.grants → x = y := by
  induction r with
  | genesis => simp [init]
  | grant _ _ free ih =>
    intro v t x y a b
    simp only [List.mem_cons, Prod.mk.injEq] at a b
    rcases a with ⟨rfl,rfl,rfl⟩ | a
    · rcases b with ⟨_,_,rfl⟩ | b
      · rfl
      · exact (free _ b).symm
    · rcases b with ⟨rfl,rfl,rfl⟩ | b
      · exact free _ a
      · exact ih _ _ _ _ a b
  | win _ _ _ _ _ ih => exact ih
  | snapshot _ _ ih => exact ih
  | catchup _ _ _ ih => exact ih

theorem one_leader {s : State} (r : Reachable s) (p q x y : V) (t : Nat)
    (a : ∀ v, v ≠ p → (v,t,x) ∈ s.grants)
    (b : ∀ v, v ≠ q → (v,t,y) ∈ s.grants) : x = y := by
  obtain ⟨v,h,k⟩ := majority_intersection p q
  exact vote_uniqueness r v t x y (a v h) (b v k)

-- Every past committed prefix has a majority at or above its term,
-- and every log at or above that term extends the prefix.
def Protected (s : State) (xs : List Nat) :=
  ∃ (floor : Nat) (pair : V), floor ≤ s.term ∧
    (∀ v, v ≠ pair → floor ≤ (s.log v).tip) ∧
    (∀ v, floor ≤ (s.log v).tip → xs <+: (s.log v).entries)

theorem selected {s : State} {xs : List Nat} (h : Protected s xs)
    {p c : V} (ok : Eligible s p c) : xs <+: (s.log c).entries := by
  obtain ⟨_,q,_,supported,extendsLog⟩ := h
  obtain ⟨v,a,b⟩ := majority_intersection p q
  exact extendsLog c (Nat.le_trans (supported v b) (ok v a))

theorem invariant {s : State} (r : Reachable s) :
    (∀ v, (s.log v).tip ≤ s.term) ∧ (∀ xs ∈ s.commits, Protected s xs) := by
  induction r with
  | genesis => simp [init, Log.tip, Log.entries]
  | grant _ _ _ ih => exact ih
  | @snapshot s i _ _ ih =>
    have eq (v : V) : ((compact s i).log v).entries = (s.log v).entries := by
      simp [compact]; split <;> simp [Log.entries]
    simpa only [Protected, Log.tip, eq, show (compact s i).term = s.term from rfl,
      show (compact s i).commits = s.commits from rfl] using ih
  | @catchup s dst src _ _ newer ih =>
    let out := install s dst src
    have atDst : (out.log dst).entries = (s.log src).entries := by
      simp [out, install, Log.entries]
    have tip : (out.log dst).tip = (s.log src).tip := by rw [Log.tip, atDst]; rfl
    have other (v : V) (h : v ≠ dst) : out.log v = s.log v := by simp [out, install, h]
    constructor
    · intro v
      change (out.log v).tip ≤ s.term
      by_cases e : v = dst
      · rw [e,tip]; exact ih.1 src
      · rw [other v e]; exact ih.1 v
    intro xs hx
    obtain ⟨k,p,le,support,ext⟩ := ih.2 xs hx
    refine ⟨k,p,le,?_,?_⟩
    · intro v h
      change k ≤ (out.log v).tip
      by_cases e : v = dst
      · subst v; rw [tip]; exact Nat.le_trans (support dst h) newer
      · rw [other v e]; exact support v h
    · intro v h
      change k ≤ (out.log v).tip at h
      change xs <+: (out.log v).entries
      by_cases e : v = dst
      · subst v; rw [tip] at h; rw [atDst]; exact ext src h
      · rw [other v e] at h ⊢; exact ext v h
  | @win s p c copies publish _ _ ok _ quorum ih =>
    let out := elect s c copies publish
    have tip (v : V) : (out.log v).tip = if copies v then s.term + 1 else (s.log v).tip := by
      simp [out, elect]; split <;> simp [Log.tip, Log.entries]
    constructor
    · intro v
      change (out.log v).tip ≤ s.term + 1
      rw [tip]; split
      · exact Nat.le_refl _
      · exact Nat.le.step (ih.1 v)
    intro xs hx
    have carry (prev : xs ∈ s.commits) : Protected out xs := by
      have keep := selected (ih.2 xs prev) ok
      obtain ⟨k,q,le,support,ext⟩ := ih.2 xs prev
      refine ⟨k,q,Nat.le.step le,?_,?_⟩
      · intro v h
        rw [tip]; split
        · exact Nat.le.step le
        · exact support v h
      · intro v h
        rw [tip] at h
        by_cases e : copies v = true
        · obtain ⟨tail,he⟩ := keep
          refine ⟨tail ++ [s.term+1], ?_⟩
          simp [out, elect, e, Log.entries, ← List.append_assoc]
          exact he
        · simpa [out, elect, e] using ext v (by simpa [e] using h)
    cases publish with
    | false => exact carry hx
    | true =>
      simp only [elect, ite_true, List.mem_cons] at hx
      rcases hx with rfl | prev
      · obtain ⟨q,yes⟩ := quorum rfl
        refine ⟨s.term+1,q,Nat.le_refl _,?_,?_⟩
        · intro v h
          change _ ≤ (out.log v).tip
          simp [tip, yes v h]
        · intro v h
          change _ ≤ (out.log v).tip at h
          rw [tip] at h
          split at h
          next e => simp [elect, e, Log.entries]
          next => exact False.elim (Nat.not_succ_le_self _ (Nat.le_trans h (ih.1 v)))
      · exact carry prev

theorem leader_completeness {s : State} (r : Reachable s) (p c : V)
    (ok : Eligible s p c) : ∀ xs ∈ s.commits, xs <+: (s.log c).entries :=
  fun xs h => selected ((invariant r).2 xs h) ok

def voted : State := { init with grants := [(.a,1,.a),(.b,1,.a)] }
def landed := elect voted .a (fun v => decide (v ≠ .third)) true

theorem snapshot_reachable : Reachable (compact landed .a) := by
  apply Reachable.snapshot
  · apply Reachable.win (p := .third)
    · have first := Reachable.grant (v := .b) (t := 1) (c := .a) .genesis
        (by decide) (by simp [init])
      exact Reachable.grant (v := .a) (t := 1) (c := .a) first (by decide) (by simp [init])
    · intro v h; cases v <;> simp_all [voted, init]
    · intro v _; exact Nat.le_refl 0
    · decide
    · exact fun _ => ⟨.third, fun v h => decide_eq_true h⟩
  · decide

theorem stale_vote_loses_commit : [1] ∈ (compact landed .a).commits ∧
    ¬ ([1] <+: ((compact landed .a).log .third).entries) := by decide

theorem donor_reachable : Reachable (install (compact landed .a) .third .a) :=
  Reachable.catchup snapshot_reachable (by decide) (by decide)

-- An inherited batch on A and C is a numerical majority. Without a fresh
-- barrier the competing term-2 suffix on B wins the next vote with C.
def inherited : State :=
  ⟨3, fun v => if v = .b then ⟨[],[2]⟩ else ⟨[],[1]⟩, [], []⟩
theorem older_quorum_is_insufficient :
    (∀ v, v ≠ V.b → (inherited.log v).entries = [1]) ∧
    Eligible inherited .a .b ∧ ¬ ([1] <+: (inherited.log .b).entries) := by
  refine ⟨?_,?_,by decide⟩
  · intro v h; simp [inherited,h,Log.entries]
  · intro v _; cases v <;> decide

-- Retry, competing vote, digest substitution, equal append and held snapshot.
def vote (prior candidate localTerm remoteTerm : Nat) :=
  (prior == 0 || prior == candidate) && decide (localTerm ≤ remoteTerm)
def append (matched equal committed : Bool) := matched && (equal || !committed)
def snapshot (point committed archived : Nat) :=
  decide (point = committed ∧ point ≤ archived)
def decisions := [vote 0 1 0 0, vote 1 1 0 0, vote 1 3 0 0,
  append false true true, append true true true, append true false true,
  snapshot 1 1 0, snapshot 1 1 1, vote 0 3 1 0]
def decisionVector : List Nat := [1, 1, 0, 0, 1, 0, 0, 1, 0]
theorem decisions_conform : decisions.map Bool.toNat = decisionVector := by decide
#print axioms leader_completeness
#print axioms vote_uniqueness
end ClusterQuorum
