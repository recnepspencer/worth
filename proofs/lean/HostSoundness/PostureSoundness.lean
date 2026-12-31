/-!
# Disclosure posture soundness (S8)

Models the authoritative disclosure posture worth-relational computes for
the host (`crates/worth-relational/src/view/posture.rs`, read by
`Core::open_view` in `crates/worth-query-runtime/src/core/fenced.rs`): the
authority lanes every commit carries forward from the rows it writes
(`AuthorityLanes::advanced`,
`crates/worth-relational/src/constraints/authority_lanes.rs`), the subjects a
principal's posture folds (`reach`), the folded digest (`posture_of`, abstracted to
its framed preimage), and, under a policy that inherits or withholds through
relation edges, the head's relation epoch: the last commit that moved a relation
edge or an existing placement (`relation_epoch`,
`crates/worth-relational/src/commit/relation.rs`). There is no host-side record of it.
The disclosure it must decide is the authorizer's
(`crates/worth-authz/src/rebac/`): grants held by the principal or a group it
belongs to transitively, live in their window, on a target covering the row (an
entity, a scope, the branch, or, under `inherit_through`, an entity the row is
related to), deny dominating, a delegated allow only behind a live, delegable allow
chain on the same target whose grantors are active, a conflict rule withholding through relation edges, plus
the branch's protection.

`posture_completeness`: across ANY sequence of grants, revocations,
memberships, status and protection changes, window openings and lapses,
and commits (data commits and relation moves alike), equal postures at two
points of one history imply equal disclosure of every row; so a change of
what a principal may see always moves its posture.
`posture_noninterference`: an authority change unreachable from
`(P, B)`, and time passing no boundary of a folded lane, leave the posture
byte-identical. `data_commit_keeps_posture`: a commit that moves no relation
edge leaves the posture byte-identical under every policy.
-/

/- Assumptions & Code-Path Map
System guarantee: `posture_completeness`, `posture_complete_step`,
`posture_noninterference`, `posture_noninterference_time`,
`data_commit_keeps_posture` and `relation_move_moves_posture`.

Assumptions:
  A1 Every authority write advances exactly the lanes of the rows it
     writes, in the commit that writes them, derived from the rows alone:
     `AuthorityLanes::advanced`
     (crates/worth-relational/src/constraints/authority_lanes.rs), so a replay or
     reopen reaches the same lanes. Modelled by `moved` and `advance`; a revocation
     of a grant the home never held writes no row and moves nothing. Mutants drop
     the replaced holder's lane, or record no window boundary.
  A2 A posture folds the branch's protection and, for every subject the
     lanes reach (itself, its groups transitively, the holders of the
     grants its holdings are delegated from), that subject's lane and its
     lane on the branch: `reach` and `posture_of`
     (crates/worth-relational/src/view/posture.rs). Mutants drop the group or the
     delegation edge of `Reach`, or the branch lane.
  A3 A lane names its rows and their stamps, log positions that are unique
     and never rewound, modelled as a strictly increasing change count; the
     digest is SHA-256 over the framed lanes. Environment: SHA-256 is
     collision resistant, so equal digests mean equal framed preimages;
     `image` is that preimage.
  A4 Window boundaries reached are decided at the view's instant (`window`,
     crates/worth-relational/src/kernel/posture.rs, Verus-verified).
     `compaction_preserves_reached` shows a count kept as `passed` plus the
     boundaries still ahead is the same under the home clock's
     monotonicity (an environment assumption of `ManualClock` and
     `SystemClock`).
  A5 Under a policy with `inherit_through` or `conflict_rules`
     (`relation_bound`), the posture names the head's relation epoch,
     which a commit keeps when it moves no relation edge and replaces with
     itself when it does (`relationEpoch`); so the head always holds its
     epoch commit's edges (`Bound`, `steps_bound`). Load-bearing:
     `unbound_relation_move_is_missed`; mutants: `relationBound` ignoring
     conflict rules, a relation move keeping the epoch.
  A6 A grant is live on `valid_from <= now < expires_at`
     (`Grant::is_live_at`, crates/worth-authz/src/facts/grant.rs); a
     delegated grant needs every ancestor a live, delegable allow on the
     same target held by an active subject, at most 8 deep
     (`Authorizer::delegated_rights`, `Authorizer::parent_link`,
     `DelegationFault::GrantorSuspended`,
     crates/worth-authz/src/rebac/delegation.rs); the ancestor's subject is
     in `Reach`, so its standing is a folded lane. Vectors:
     `delegation_allowed_while_grantor_active`,
     `delegation_withheld_once_grantor_suspended`. Mutants: expiry
     inclusive; a delegation stands while its grantor is deactivated.
  Load-bearing hypotheses: `untracked_window_is_missed` (the `Tracked`
  invariant), `unbound_relation_move_is_missed` (epoch binding).
  Reachability: `revocation_moves_posture`, `bob_grant_keeps_alice_posture`.

Modeled Rust paths:
  crates/worth-relational/src/view/posture.rs: posture_of, reach,
    fold_lane, relation_bound, ReadView::posture
  crates/worth-relational/src/constraints/authority_lanes.rs: Lane,
    AuthorityLanes::advanced
  crates/worth-relational/src/commit/relation.rs: relation_epoch
  crates/worth-query-runtime/src/core/fenced.rs: Core::open_view,
    Core::posture
  crates/worth-authz/src/rebac/delegation.rs: delegated_rights, parent_link
  crates/worth-authz/src/facts/grant.rs: Grant::is_live_at

Unmodeled Rust paths: the content of lane rows beyond their count and
  window flags, rights finer than one read ability (`Rights::intersect`),
  ability-specific field policies (FieldDisclosureNonInterference.lean in
  proofs/lean/authz), which row clusters decide disclosure on a branch
  (`DisclosureInput::DecidesOnBranch`, abstracted as `world` changing),
  the relational writer fence ordering an authority write against data
  commits (crates/worth-relational/src/commit/), and the caches that key
  by the posture (CacheRefinement.lean, HostSessionLifecycle.qnt).

Conformance: `crates/worth-query-open/tests/suite/lean_vectors.rs` reads
`aliceHome`, `aliceReads` and the grant and revocation that
`revocation_moves_posture` and `bob_grant_keeps_alice_posture` state from
this file and replays them through `PinnedSnapshot::disclosure_fingerprint`
(`ReadView::posture`) on a real home.

Rust witnesses:
  crates/worth-query-open/tests/suite/lean_vectors.rs::granting_bob_keeps_alices_posture_as_bob_grant_keeps_alice_posture_states
  crates/worth-query-open/tests/suite/lean_vectors.rs::revoking_alices_grant_moves_her_posture_as_revocation_moves_posture_states
-/

namespace PostureSoundness

inductive Target where
  | entity (e : Nat)
  | scope (k : Nat)
  | branch (b : Nat)
  deriving DecidableEq, Repr

/-- One grant row, keyed by `(id, target)`: its holder, effect, delegation
and window. -/
structure Holding where
  subject : Nat
  allow : Bool
  delegable : Bool
  validFrom : Option Nat
  expiresAt : Option Nat
  parent : Option Nat
  deriving DecidableEq, Repr

inductive Lane where
  | subject (s : Nat)
  | subjectOn (s b : Nat)
  | branch (b : Nat)
  deriving DecidableEq, Repr

def laneOf (s : Nat) : Target → Lane
  | .branch b => .subjectOn s b
  | .entity _ => .subject s
  | .scope _ => .subject s

/-- A lane's epoch: its change count (`0` is no epoch) and every window
boundary installed in it. -/
structure Epoch where
  changes : Nat
  bounds : List Nat

/-- The home's authority: its lanes, and the rows they describe. -/
structure Auth where
  lanes : Lane → Epoch
  groups : Nat → Nat → Bool
  grants : Nat → Target → Option Holding
  active : Nat → Bool
  prot : Nat → Nat

inductive Change where
  | principal (p : Nat) (active : Bool)
  | membership (member group : Nat) (joined : Bool)
  | grant (id : Nat) (target : Target) (h : Holding)
  | revoke (target : Target) (id : Nat)
  | protection (b level : Nat)

def windowOf (h : Holding) : List Nat := h.validFrom.toList ++ h.expiresAt.toList

/-- The lanes one authority write advances (`AuthorityLanes::advanced`). -/
def moved (A : Auth) : Change → List Lane
  | .principal p _ => [.subject p]
  | .membership m _ _ => [.subject m]
  | .grant id t h =>
    match A.grants id t with
    | some old => [laneOf old.subject t, laneOf h.subject t]
    | none => [laneOf h.subject t]
  | .revoke t id =>
    match A.grants id t with
    | some old => [laneOf old.subject t]
    | none => []
  | .protection b _ => [.branch b]

/-- The window boundaries a write installs in lane `ℓ`. -/
def installed : Change → Lane → List Nat
  | .grant _ t h, ℓ => if ℓ = laneOf h.subject t then windowOf h else []
  | _, _ => []

def advance (A : Auth) (c : Change) (ℓ : Lane) : Epoch :=
  if ℓ ∈ moved A c then
    ⟨(A.lanes ℓ).changes + 1, (A.lanes ℓ).bounds ++ installed c ℓ⟩
  else A.lanes ℓ

/-- What the write does to the authority rows. -/
def write (A : Auth) : Change → Auth
  | .principal p a => { A with active := fun q => if q = p then a else A.active q }
  | .membership m g j =>
    { A with groups := fun x y => if x = m ∧ y = g then j else A.groups x y }
  | .grant id t h =>
    { A with grants := fun i u => if i = id ∧ u = t then some h else A.grants i u }
  | .revoke t id =>
    match A.grants id t with
    | some _ => { A with grants := fun i u => if i = id ∧ u = t then none else A.grants i u }
    | none => A
  | .protection b l => { A with prot := fun x => if x = b then l else A.prot x }

/-- One front-door authority write: the rows and their lanes, in one commit. -/
def apply (A : Auth) (c : Change) : Auth := { write A c with lanes := advance A c }

/-- The authorizer's subjects for `P`: itself and its groups, transitively. -/
inductive Member (A : Auth) (P : Nat) : Nat → Prop where
  | self : Member A P P
  | group {m g : Nat} : Member A P m → A.groups m g = true → Member A P g

/-- The subjects `P`'s posture folds (`reach`). -/
inductive Reach (A : Auth) (P : Nat) : Nat → Prop where
  | self : Reach A P P
  | group {m g : Nat} : Reach A P m → A.groups m g = true → Reach A P g
  | parent {s i x : Nat} {t u : Target} {h l : Holding} :
      Reach A P s → A.grants i t = some h → h.subject = s → h.parent = some x →
      A.grants x u = some l → Reach A P l.subject

/-- The lanes `P`'s posture on branch `B` folds. -/
def Folded (A : Auth) (P B : Nat) : Lane → Prop
  | .branch b => b = B
  | .subject s => Reach A P s
  | .subjectOn s b => Reach A P s ∧ b = B

def reached (e : Epoch) (now : Nat) : Nat :=
  (e.bounds.filter (fun b => decide (b ≤ now))).length

open Classical in
/-- The framed preimage of the posture digest: which lanes it folds, and
each one's epoch and boundaries reached. -/
noncomputable def image (A : Auth) (P B now : Nat) (ℓ : Lane) : Option (Nat × Nat) :=
  if Folded A P B ℓ then some ((A.lanes ℓ).changes, reached (A.lanes ℓ) now) else none

structure Policy where
  inherits : Bool
  withholds : Bool

/-- `relation_bound`: the policy reads relation edges. -/
def Policy.relationBound (pol : Policy) : Bool := pol.inherits || pol.withholds

/-- The posture a cache or fenced reader compares (`ReadView::posture`):
the folded lanes and, under a relation-reading policy, the head's relation
epoch. -/
noncomputable def posture (pol : Policy) (A : Auth) (P B now epoch : Nat) :
    (Lane → Option (Nat × Nat)) × Option Nat :=
  (image A P B now, if pol.relationBound = true then some epoch else none)

/-- What a branch head holds that disclosure reads: relation edges. -/
structure Data where
  filedIn : Nat → List Nat
  blocked : Nat → Bool

structure Row where
  id : Nat
  scope : Nat

def live (h : Holding) (now : Nat) : Prop :=
  (∀ v, h.validFrom = some v → v ≤ now) ∧ (∀ e, h.expiresAt = some e → now < e)

def covers (pol : Policy) (d : Data) (B : Nat) (r : Row) : Target → Prop
  | .branch b => b = B
  | .scope k => k = r.scope
  | .entity e => e = r.id ∨ (pol.inherits = true ∧ e ∈ d.filedIn r.id)

def depth : Nat := 8

def chainOk (A : Auth) (now : Nat) (t : Target) : Nat → Holding → Prop
  | 0, h => h.parent = none
  | n + 1, h => ∀ x, h.parent = some x →
      ∃ l, A.grants x t = some l ∧ l.allow = true ∧ l.delegable = true ∧ live l now ∧
        A.active l.subject = true ∧ chainOk A now t n l

def Applies (pol : Policy) (A : Auth) (d : Data) (P B : Nat) (r : Row) (now : Nat)
    (allow : Bool) : Prop :=
  ∃ i t h, A.grants i t = some h ∧ h.allow = allow ∧ Member A P h.subject ∧
    A.active h.subject = true ∧ live h now ∧ covers pol d B r t ∧
    (allow = true → chainOk A now t depth h)

inductive Decision where
  | allowed
  | denied
  | withheld
  deriving DecidableEq, Repr

open Classical in
noncomputable def decision (pol : Policy) (A : Auth) (d : Data) (P B : Nat) (r : Row)
    (now : Nat) : Decision :=
  if Applies pol A d P B r now false then .denied
  else if pol.withholds = true ∧ d.blocked r.id = true then .withheld
  else if Applies pol A d P B r now true then .allowed
  else .withheld

/-- What principal `P` is disclosed of row `R` on branch `B`. -/
structure Disclosure where
  decision : Decision
  protection : Nat

noncomputable def disclosure (pol : Policy) (A : Auth) (d : Data) (P B : Nat) (r : Row)
    (now : Nat) : Disclosure :=
  ⟨decision pol A d P B r now, A.prot B⟩

/-- A point of one home's history: its authority, clock, branch head and
the head's relation epoch (the last commit that moved a relation edge). -/
structure State where
  auth : Auth
  now : Nat
  head : Nat
  epoch : Nat

open Classical in
/-- `relation_epoch` (crates/worth-relational/src/commit/stage.rs): a
commit to head `h` keeps its parent's epoch when it moves no relation edge
(its edges are the parent head's), and is its own epoch when it does. -/
noncomputable def relationEpoch (world : Nat → Data) (s : State) (h : Nat) : Nat :=
  if world h = world s.head then s.epoch else h

/-- One step of history over `world`, each head's relation edges. -/
inductive Step (world : Nat → Data) : State → State → Prop where
  | change (s : State) (c : Change) : Step world s { s with auth := apply s.auth c }
  | tick (s : State) (t : Nat) : s.now ≤ t → Step world s { s with now := t }
  | commit (s : State) (h : Nat) :
      Step world s { s with head := h, epoch := relationEpoch world s h }

inductive Steps (world : Nat → Data) : State → State → Prop where
  | refl (s : State) : Steps world s s
  | tail {s m t : State} : Steps world s m → Step world m t → Steps world s t

/-- The head holds the relation edges of its epoch's commit. -/
def Bound (world : Nat → Data) (s : State) : Prop := world s.head = world s.epoch

/-- Every grant's window boundaries are recorded in its holder's lane. -/
def Tracked (A : Auth) : Prop :=
  ∀ i t h, A.grants i t = some h → ∀ b ∈ windowOf h, b ∈ (A.lanes (laneOf h.subject t)).bounds

/-- Two authorities agree on everything lane `ℓ` describes. -/
def SameLane (A A' : Auth) (ℓ : Lane) : Prop :=
  A.lanes ℓ = A'.lanes ℓ ∧
  (∀ b, ℓ = .branch b → A.prot b = A'.prot b) ∧
  (∀ s, ℓ = .subject s → A.active s = A'.active s ∧ ∀ g, A.groups s g = A'.groups s g) ∧
  (∀ i t h, laneOf h.subject t = ℓ → (A.grants i t = some h ↔ A'.grants i t = some h))

/-! ## Lane bookkeeping -/

theorem sameLane_refl (A : Auth) (ℓ : Lane) : SameLane A A ℓ :=
  ⟨rfl, fun _ _ => rfl, fun _ _ => ⟨rfl, fun _ => rfl⟩, fun _ _ _ _ => Iff.rfl⟩

theorem sameLane_symm {A A' : Auth} {ℓ : Lane} (h : SameLane A A' ℓ) : SameLane A' A ℓ := by
  obtain ⟨h1, h3, h4, h5⟩ := h
  refine ⟨h1.symm, fun b e => (h3 b e).symm, fun s e => ?_,
    fun i t g e => (h5 i t g e).symm⟩
  obtain ⟨a, g⟩ := h4 s e
  exact ⟨a.symm, fun x => (g x).symm⟩

theorem sameLane_trans {A B C : Auth} {ℓ : Lane} (h : SameLane A B ℓ) (k : SameLane B C ℓ) :
    SameLane A C ℓ := by
  obtain ⟨h1, h3, h4, h5⟩ := h
  obtain ⟨k1, k3, k4, k5⟩ := k
  refine ⟨h1.trans k1, fun b e => (h3 b e).trans (k3 b e),
    fun s e => ?_, fun i t g e => (h5 i t g e).trans (k5 i t g e)⟩
  obtain ⟨a, g⟩ := h4 s e
  obtain ⟨a', g'⟩ := k4 s e
  exact ⟨a.trans a', fun x => (g x).trans (g' x)⟩

theorem lanes_apply (A : Auth) (c : Change) : (apply A c).lanes = advance A c := rfl

theorem advance_unmoved {A : Auth} {c : Change} {ℓ : Lane} (h : ℓ ∉ moved A c) :
    advance A c ℓ = A.lanes ℓ := by
  simp [advance, h]

theorem advance_moved {A : Auth} {c : Change} {ℓ : Lane} (h : ℓ ∈ moved A c) :
    advance A c ℓ = ⟨(A.lanes ℓ).changes + 1, (A.lanes ℓ).bounds ++ installed c ℓ⟩ := by
  simp [advance, h]

theorem changes_le (A : Auth) (c : Change) (ℓ : Lane) :
    (A.lanes ℓ).changes ≤ ((apply A c).lanes ℓ).changes := by
  rw [lanes_apply]
  by_cases h : ℓ ∈ moved A c
  · rw [advance_moved h]; exact Nat.le_succ _
  · rw [advance_unmoved h]; exact Nat.le_refl _

theorem bounds_grow (A : Auth) (c : Change) (ℓ : Lane) :
    ∀ b ∈ (A.lanes ℓ).bounds, b ∈ ((apply A c).lanes ℓ).bounds := by
  intro b hb
  rw [lanes_apply]
  by_cases h : ℓ ∈ moved A c
  · rw [advance_moved h]; exact List.mem_append_left _ hb
  · rw [advance_unmoved h]; exact hb

/-- A write changes no row of a lane it does not advance. -/
theorem unmoved_same {A : Auth} {c : Change} {ℓ : Lane} (hm : ℓ ∉ moved A c) :
    SameLane A (apply A c) ℓ := by
  refine ⟨(advance_unmoved hm).symm, ?_, ?_, ?_⟩
  · intro b hℓ
    subst hℓ
    cases c with
    | protection b' l =>
      have : b ≠ b' := by intro e; subst e; simp [moved] at hm
      simp [apply, write, this]
    | revoke t id => cases hg : A.grants id t <;> simp [apply, write, hg]
    | _ => rfl
  · intro s hℓ
    subst hℓ
    cases c with
    | principal p a =>
      have : s ≠ p := by intro e; subst e; simp [moved] at hm
      simp [apply, write, this]
    | membership m g j =>
      have : s ≠ m := by intro e; subst e; simp [moved] at hm
      simp [apply, write, this]
    | revoke t id => cases hg : A.grants id t <;> simp [apply, write, hg]
    | _ => exact ⟨rfl, fun _ => rfl⟩
  · intro i u h0 hℓ
    cases c with
    | grant id t h =>
      show A.grants i u = some h0 ↔ (if i = id ∧ u = t then some h else A.grants i u) = some h0
      by_cases k : i = id ∧ u = t
      · obtain ⟨e1, e2⟩ := k
        subst e1 e2
        simp only [and_self, ite_true]
        constructor
        · intro hg
          exfalso
          apply hm
          simp [moved, hg, hℓ]
        · intro e
          exfalso
          apply hm
          cases e
          cases hg : A.grants i u <;> simp [moved, hg, hℓ]
      · simp [k]
    | revoke t id =>
      cases hg : A.grants id t with
      | none => simp [apply, write, hg]
      | some old =>
        simp only [apply, write, hg]
        show A.grants i u = some h0 ↔ (if i = id ∧ u = t then none else A.grants i u) = some h0
        by_cases k : i = id ∧ u = t
        · obtain ⟨e1, e2⟩ := k
          subst e1 e2
          simp only [and_self, ite_true]
          constructor
          · intro hg'
            rw [hg] at hg'
            cases hg'
            exfalso
            apply hm
            simp [moved, hg, hℓ]
          · intro e; cases e
        · simp [k]
    | _ => exact Iff.rfl

theorem grants_apply {A : Auth} {c : Change} {i : Nat} {u : Target} {h0 : Holding}
    (hg : (apply A c).grants i u = some h0) :
    A.grants i u = some h0 ∨ ∃ t h, c = .grant i t h ∧ u = t ∧ h0 = h := by
  cases c with
  | grant id t h =>
    change (if i = id ∧ u = t then some h else A.grants i u) = some h0 at hg
    by_cases k : i = id ∧ u = t
    · obtain ⟨e1, e2⟩ := k
      subst e1 e2
      simp at hg
      exact Or.inr ⟨u, h, rfl, rfl, hg.symm⟩
    · simp [k] at hg; exact Or.inl hg
  | revoke t id =>
    cases hk : A.grants id t with
    | none => simp [apply, write, hk] at hg; exact Or.inl hg
    | some old =>
      simp [apply, write, hk] at hg
      exact Or.inl hg.2
  | _ => exact Or.inl hg

theorem tracked_apply {A : Auth} (inv : Tracked A) (c : Change) : Tracked (apply A c) := by
  intro i u h0 hg b hb
  rcases grants_apply hg with old | ⟨t, h, rfl, rfl, rfl⟩
  · exact bounds_grow A _ _ b (inv i u h0 old b hb)
  · have mem : laneOf h0.subject u ∈ moved A (.grant i u h0) := by
      cases hk : A.grants i u <;> simp [moved, hk]
    rw [lanes_apply, advance_moved mem]
    exact List.mem_append_right _ (by simp [installed, hb])

theorem steps_tracked {world : Nat → Data} {s s' : State} (steps : Steps world s s')
    (inv : Tracked s.auth) :
    Tracked s'.auth := by
  induction steps with
  | refl => exact inv
  | tail _ step ih =>
    cases step with
    | change c => exact tracked_apply ih c
    | tick => exact ih
    | commit => exact ih

theorem steps_now {world : Nat → Data} {s s' : State} (steps : Steps world s s') : s.now ≤ s'.now := by
  induction steps with
  | refl => exact Nat.le_refl _
  | tail _ step ih =>
    cases step with
    | change => exact ih
    | tick t le => exact Nat.le_trans ih le
    | commit => exact ih

/-- Along one history a lane's change count never falls, and a lane whose
count stands describes the same rows at both ends. -/
theorem steps_lanes {world : Nat → Data} {s s' : State} (steps : Steps world s s') (ℓ : Lane) :
    (s.auth.lanes ℓ).changes ≤ (s'.auth.lanes ℓ).changes ∧
    ((s.auth.lanes ℓ).changes = (s'.auth.lanes ℓ).changes → SameLane s.auth s'.auth ℓ) := by
  induction steps with
  | refl => exact ⟨Nat.le_refl _, fun _ => sameLane_refl _ _⟩
  | @tail m t0 _ step ih =>
    obtain ⟨le, same⟩ := ih
    cases step with
    | change c =>
      have l2 := changes_le m.auth c ℓ
      refine ⟨Nat.le_trans le l2, fun eq => ?_⟩
      change (s.auth.lanes ℓ).changes = ((apply m.auth c).lanes ℓ).changes at eq
      have e1 : (s.auth.lanes ℓ).changes = (m.auth.lanes ℓ).changes := by omega
      have e2 : (m.auth.lanes ℓ).changes = ((apply m.auth c).lanes ℓ).changes := by omega
      refine sameLane_trans (same e1) (unmoved_same ?_)
      intro hm
      rw [lanes_apply, advance_moved hm] at e2
      simp at e2
    | tick => exact ⟨le, same⟩
    | commit => exact ⟨le, same⟩

/-- Along one history the head keeps the edges of its epoch's commit. -/
theorem steps_bound {world : Nat → Data} {s s' : State} (steps : Steps world s s')
    (bound : Bound world s) : Bound world s' := by
  induction steps with
  | refl => exact bound
  | @tail m _ _ step ih =>
    cases step with
    | change => exact ih
    | tick => exact ih
    | commit h =>
      show world h = world (relationEpoch world m h)
      unfold relationEpoch
      by_cases same : world h = world m.head
      · simp only [same, ite_true]; exact ih
      · simp only [same, ite_false]

/-! ## Window boundaries -/

theorem filter_le_mono (l : List Nat) {now now' : Nat} (h : now ≤ now') :
    (l.filter (fun b => decide (b ≤ now))).length ≤ (l.filter (fun b => decide (b ≤ now'))).length := by
  induction l with
  | nil => exact Nat.le_refl _
  | cons b l ih =>
    by_cases k : b ≤ now
    · have k' : b ≤ now' := Nat.le_trans k h
      simp [k, k']
      exact ih
    · by_cases k' : b ≤ now'
      · simp [k, k']; omega
      · simp [k, k']; exact ih

/-- Equal counts of boundaries reached at `now ≤ now'` mean no boundary
lies between them. -/
theorem reached_eq_iff (l : List Nat) {now now' : Nat} (h : now ≤ now')
    (eq : (l.filter (fun b => decide (b ≤ now))).length = (l.filter (fun b => decide (b ≤ now'))).length) :
    ∀ b ∈ l, (b ≤ now ↔ b ≤ now') := by
  induction l with
  | nil => intro b hb; cases hb
  | cons c l ih =>
    have mono := filter_le_mono l h
    by_cases k : c ≤ now
    · have k' : c ≤ now' := Nat.le_trans k h
      simp [k, k'] at eq
      intro b hb
      cases hb with
      | head => exact ⟨fun _ => k', fun _ => k⟩
      | tail _ hb => exact ih eq b hb
    · by_cases k' : c ≤ now'
      · simp [k, k'] at eq; omega
      · simp [k, k'] at eq
        intro b hb
        cases hb with
        | head => exact ⟨fun x => absurd x k, fun x => absurd x k'⟩
        | tail _ hb => exact ih eq b hb

theorem live_iff {h : Holding} {now now' : Nat} {bounds : List Nat}
    (w : ∀ b ∈ windowOf h, b ∈ bounds) (agree : ∀ b ∈ bounds, (b ≤ now ↔ b ≤ now')) :
    live h now ↔ live h now' := by
  have from_ : ∀ v, h.validFrom = some v → (v ≤ now ↔ v ≤ now') := fun v e =>
    agree v (w v (by simp [windowOf, e]))
  have exp : ∀ e, h.expiresAt = some e → (now < e ↔ now' < e) := fun e k => by
    have := agree e (w e (by simp [windowOf, k]))
    constructor
    · intro x; apply Nat.lt_of_not_le; intro y; exact absurd (this.mpr y) (Nat.not_le_of_lt x)
    · intro x; apply Nat.lt_of_not_le; intro y; exact absurd (this.mp y) (Nat.not_le_of_lt x)
  constructor
  · rintro ⟨a, b⟩
    exact ⟨fun v e => (from_ v e).mp (a v e), fun e k => (exp e k).mp (b e k)⟩
  · rintro ⟨a, b⟩
    exact ⟨fun v e => (from_ v e).mpr (a v e), fun e k => (exp e k).mpr (b e k)⟩

/-- A count kept as `passed` plus the boundaries still `ahead` counts what
the cumulative list counts, once the clock is past the split: the
boundaries reached are a function of the instant alone. -/
theorem compaction_preserves_reached (old : List Nat) {at_ now : Nat} (h : at_ ≤ now) :
    (old.filter (fun b => decide (b ≤ at_))).length +
      ((old.filter (fun b => decide (at_ < b))).filter (fun b => decide (b ≤ now))).length =
    (old.filter (fun b => decide (b ≤ now))).length := by
  induction old with
  | nil => rfl
  | cons c l ih =>
    by_cases k : c ≤ at_
    · have k' : c ≤ now := Nat.le_trans k h
      have k2 : ¬ at_ < c := Nat.not_lt_of_le k
      simp only [List.filter_cons, decide_eq_true k, decide_eq_false k2, decide_eq_true k',
        ite_true, Bool.false_eq_true, ite_false, List.length_cons]
      omega
    · have k2 : at_ < c := Nat.lt_of_not_le k
      by_cases k' : c ≤ now
      · simp only [List.filter_cons, decide_eq_false k, decide_eq_true k2, decide_eq_true k',
          ite_true, Bool.false_eq_true, ite_false, List.length_cons]
        omega
      · simp only [List.filter_cons, decide_eq_false k, decide_eq_true k2, decide_eq_false k',
          ite_true, Bool.false_eq_true, ite_false]
        omega

/-! ## Completeness -/

def OnBranch (B : Nat) (t : Target) : Prop := ∀ b, t = .branch b → b = B

theorem covers_onBranch {pol : Policy} {d : Data} {B : Nat} {r : Row} {t : Target}
    (h : covers pol d B r t) : OnBranch B t := by
  intro b e; subst e; exact h

theorem folded_laneOf {A : Auth} {P B s : Nat} {t : Target} (hr : Reach A P s)
    (hb : OnBranch B t) : Folded A P B (laneOf s t) := by
  cases t with
  | branch b => exact ⟨hr, hb b rfl⟩
  | entity => exact hr
  | scope => exact hr

theorem member_reach {A : Auth} {P s : Nat} (h : Member A P s) : Reach A P s := by
  induction h with
  | self => exact Reach.self
  | group _ hg ih => exact Reach.group ih hg

/-- What one direction of completeness needs of two authorities. -/
structure Agree (A A' : Auth) (P B now now' : Nat) : Prop where
  same : ∀ ℓ, Folded A P B ℓ → SameLane A A' ℓ
  bounds : ∀ ℓ, Folded A P B ℓ → ∀ b ∈ (A.lanes ℓ).bounds, (b ≤ now ↔ b ≤ now')
  tracked : Tracked A

theorem member_transfer {A A' : Auth} {P B now now' s : Nat} (ag : Agree A A' P B now now')
    (h : Member A P s) : Member A' P s := by
  induction h with
  | self => exact Member.self
  | @group m g hm hg ih =>
    have := ((ag.same (.subject m) (member_reach hm)).2.2.1 m rfl).2 g
    exact Member.group ih (this ▸ hg)

theorem live_transfer {A A' : Auth} {P B now now' i : Nat} {t : Target} {h : Holding}
    (ag : Agree A A' P B now now') (hg : A.grants i t = some h)
    (hf : Folded A P B (laneOf h.subject t)) : live h now ↔ live h now' :=
  live_iff (ag.tracked i t h hg) (ag.bounds _ hf)

theorem chain_transfer {A A' : Auth} {P B now now' : Nat} {t : Target}
    (ag : Agree A A' P B now now') (hb : OnBranch B t) :
    ∀ n h, (∃ i, A.grants i t = some h) → Reach A P h.subject →
      chainOk A now t n h → chainOk A' now' t n h := by
  intro n
  induction n with
  | zero => intro h _ _ c; exact c
  | succ n ih =>
    intro h ⟨i, hi⟩ hr c x hx
    obtain ⟨l, hl, a, dl, lv, act, rest⟩ := c x hx
    have rl : Reach A P l.subject := Reach.parent hr hi rfl hx hl
    have fl := folded_laneOf rl hb
    have hl' := ((ag.same _ fl).2.2.2 x t l rfl).mp hl
    have fs : Folded A P B (.subject l.subject) := rl
    have act' := ((ag.same _ fs).2.2.1 l.subject rfl).1 ▸ act
    exact ⟨l, hl', a, dl, (live_transfer ag hl fl).mp lv, act', ih l ⟨x, hl⟩ rl rest⟩

theorem applies_transfer {pol : Policy} {A A' : Auth} {d d' : Data} {P B now now' : Nat}
    {r : Row} {a : Bool} (ag : Agree A A' P B now now')
    (cov : ∀ t, covers pol d B r t → covers pol d' B r t)
    (h : Applies pol A d P B r now a) : Applies pol A' d' P B r now' a := by
  obtain ⟨i, t, g, hg, ha, hm, hact, hl, hc, hch⟩ := h
  have rm := member_reach hm
  have hb := covers_onBranch hc
  have fl := folded_laneOf rm hb
  have sl := ag.same _ fl
  refine ⟨i, t, g, (sl.2.2.2 i t g rfl).mp hg, ha, member_transfer ag hm, ?_,
    (live_transfer ag hg fl).mp hl, cov t hc, fun e => chain_transfer ag hb _ g ⟨i, hg⟩ rm (hch e)⟩
  have fs : Folded A P B (.subject g.subject) := rm
  exact ((ag.same _ fs).2.2.1 g.subject rfl).1 ▸ hact

theorem covers_congr {pol : Policy} {d d' : Data} {B : Nat} {r : Row}
    (h : pol.relationBound = false ∨ d = d') (t : Target) :
    covers pol d B r t → covers pol d' B r t := by
  rcases h with h | rfl
  · have hi : pol.inherits = false := by
      simp [Policy.relationBound] at h; exact h.1
    cases t with
    | entity e =>
      rintro (x | ⟨y, _⟩)
      · exact Or.inl x
      · rw [hi] at y; cases y
    | scope => exact id
    | branch => exact id
  · exact id

theorem ite3_congr {α : Type} {p p' q q' u u' : Prop} {_ : Decidable p} {_ : Decidable p'}
    {_ : Decidable q} {_ : Decidable q'} {_ : Decidable u} {_ : Decidable u'}
    (hp : p ↔ p') (hq : q ↔ q') (hu : u ↔ u') (a b c e : α) :
    (if p then a else if q then b else if u then c else e) =
    (if p' then a else if q' then b else if u' then c else e) := by
  by_cases x : p
  · rw [ite_eq_left x, ite_eq_left (hp.mp x)]
  · rw [ite_eq_right x, ite_eq_right (fun y => x (hp.mpr y))]
    by_cases y : q
    · rw [ite_eq_left y, ite_eq_left (hq.mp y)]
    · rw [ite_eq_right y, ite_eq_right (fun z => y (hq.mpr z))]
      by_cases z : u
      · rw [ite_eq_left z, ite_eq_left (hu.mp z)]
      · rw [ite_eq_right z, ite_eq_right (fun w => z (hu.mpr w))]

/-- Two authorities that agree, in both directions, on every lane the
posture folds decide every row alike, given the same relation edges
wherever the policy reads them. -/
theorem disclosure_of_agree {pol : Policy} {A A' : Auth} {d d' : Data} {P B now now' : Nat}
    (ag : Agree A A' P B now now') (ag' : Agree A' A P B now' now)
    (edges : pol.relationBound = false ∨ d = d') (r : Row) :
    disclosure pol A d P B r now = disclosure pol A' d' P B r now' := by
  classical
  have edges' : pol.relationBound = false ∨ d' = d := edges.imp id Eq.symm
  have ap : ∀ a, Applies pol A d P B r now a ↔ Applies pol A' d' P B r now' a := fun a =>
    ⟨applies_transfer ag (covers_congr edges), applies_transfer ag' (covers_congr edges')⟩
  have bl : (pol.withholds = true ∧ d.blocked r.id = true) ↔
      (pol.withholds = true ∧ d'.blocked r.id = true) := by
    rcases edges with h | rfl
    · have : pol.withholds = false := by simp [Policy.relationBound] at h; exact h.2
      simp [this]
    · exact Iff.rfl
  have prot : A.prot B = A'.prot B := (ag.same (.branch B) rfl).2.1 B rfl
  simp only [disclosure, decision, prot]
  rw [ite3_congr (ap false) bl (ap true)]

/-- **Posture completeness.** Along any history of authority writes, clock
ticks and commits (which move relation edges), equal postures at its two
ends mean every row is disclosed alike: a change that moves what `P` may
see on `B` always moves its posture. -/
theorem posture_completeness {pol : Policy} {world : Nat → Data} {s s' : State}
    (inv : Tracked s.auth) (bound : Bound world s) (steps : Steps world s s') (P B : Nat) (r : Row)
    (moves : disclosure pol s.auth (world s.head) P B r s.now ≠
      disclosure pol s'.auth (world s'.head) P B r s'.now) :
    posture pol s.auth P B s.now s.epoch ≠ posture pol s'.auth P B s'.now s'.epoch := by
  intro same
  apply moves
  have img := congrArg Prod.fst same
  have hd := congrArg Prod.snd same
  simp only [posture] at img hd
  have at_ : ∀ ℓ, image s.auth P B s.now ℓ = image s'.auth P B s'.now ℓ := fun ℓ => congrFun img ℓ
  have fold : ∀ ℓ, Folded s.auth P B ℓ ↔ Folded s'.auth P B ℓ := by
    intro ℓ
    have := at_ ℓ
    unfold image at this
    by_cases x : Folded s.auth P B ℓ <;> by_cases y : Folded s'.auth P B ℓ <;> simp [x, y] at this ⊢
  have epoch : ∀ ℓ, Folded s.auth P B ℓ →
      (s.auth.lanes ℓ).changes = (s'.auth.lanes ℓ).changes ∧
      reached (s.auth.lanes ℓ) s.now = reached (s'.auth.lanes ℓ) s'.now := by
    intro ℓ f
    have := at_ ℓ
    unfold image at this
    simp [f, (fold ℓ).mp f] at this
    exact this
  have same_lane : ∀ ℓ, Folded s.auth P B ℓ → SameLane s.auth s'.auth ℓ := fun ℓ f =>
    (steps_lanes steps ℓ).2 (epoch ℓ f).1
  have le := steps_now steps
  have agree_bounds : ∀ ℓ, Folded s.auth P B ℓ →
      ∀ b ∈ (s.auth.lanes ℓ).bounds, (b ≤ s.now ↔ b ≤ s'.now) := by
    intro ℓ f
    have r := (epoch ℓ f).2
    rw [← (same_lane ℓ f).1] at r
    exact reached_eq_iff _ le r
  have ag : Agree s.auth s'.auth P B s.now s'.now := ⟨same_lane, agree_bounds, inv⟩
  have ag' : Agree s'.auth s.auth P B s'.now s.now := by
    refine ⟨fun ℓ f => sameLane_symm (same_lane ℓ ((fold ℓ).mpr f)), fun ℓ f b hb => ?_,
      steps_tracked steps inv⟩
    have f0 := (fold ℓ).mpr f
    rw [← (same_lane ℓ f0).1] at hb
    exact (agree_bounds ℓ f0 b hb).symm
  have edges : pol.relationBound = false ∨ world s.head = world s'.head := by
    cases hb : pol.relationBound
    · exact Or.inl rfl
    · simp [hb] at hd
      exact Or.inr (bound.trans ((congrArg world hd).trans (steps_bound steps bound).symm))
  exact disclosure_of_agree ag ag' edges r

/-- One step of history: a write, a tick or a commit that changes what `P`
may see moves its posture. -/
theorem posture_complete_step {pol : Policy} {world : Nat → Data} {s s' : State}
    (inv : Tracked s.auth) (bound : Bound world s) (step : Step world s s') (P B : Nat) (r : Row)
    (moves : disclosure pol s.auth (world s.head) P B r s.now ≠
      disclosure pol s'.auth (world s'.head) P B r s'.now) :
    posture pol s.auth P B s.now s.epoch ≠ posture pol s'.auth P B s'.now s'.epoch :=
  posture_completeness inv bound (Steps.tail (Steps.refl s) step) P B r moves

/-! ## Non-interference (S8) -/

/-- No holding of a subject `P` reaches is delegated from grant `id`. -/
def NotParentOfReached (A : Auth) (P id : Nat) : Prop :=
  ∀ i t h, A.grants i t = some h → Reach A P h.subject → h.parent ≠ some id

/-- An authority write `(P, B)` cannot reach: about a subject `P`'s posture
does not fold, or a grant on another branch that changes no delegation. -/
def Unreachable (A : Auth) (P B : Nat) : Change → Prop
  | .principal p _ => ¬ Reach A P p
  | .membership m _ _ => ¬ Reach A P m
  | .grant id t h => NotParentOfReached A P id ∧
      ((¬ Reach A P h.subject ∧ ∀ old, A.grants id t = some old → ¬ Reach A P old.subject) ∨
       (∃ b, t = .branch b ∧ b ≠ B ∧ h.parent = none ∧
          ∀ old, A.grants id t = some old → old.parent = none))
  | .revoke t id => ∃ old, A.grants id t = some old ∧ NotParentOfReached A P id ∧
      (¬ Reach A P old.subject ∨ ∃ b, t = .branch b ∧ b ≠ B ∧ old.parent = none)
  | .protection b _ => b ≠ B

/-- The row key a write changes, if any. -/
def keyOf : Change → Option (Nat × Target)
  | .grant id t _ => some (id, t)
  | .revoke t id => some (id, t)
  | _ => none

theorem grants_apply_other {A : Auth} {c : Change} {i : Nat} {u : Target}
    (h : ∀ id t, keyOf c = some (id, t) → ¬ (i = id ∧ u = t)) :
    (apply A c).grants i u = A.grants i u := by
  cases c with
  | grant id t g =>
    have := h id t rfl
    show (if i = id ∧ u = t then some g else A.grants i u) = A.grants i u
    simp [this]
  | revoke t id =>
    have := h id t rfl
    cases hk : A.grants id t <;> simp [apply, write, hk, this]
  | _ => rfl

theorem groups_apply_other {A : Auth} {c : Change} {m : Nat}
    (h : ∀ g j, ∀ n, c = .membership n g j → n ≠ m) (g : Nat) :
    (apply A c).groups m g = A.groups m g := by
  cases c with
  | membership n g' j =>
    have := h g' j n rfl
    show (if m = n ∧ g = g' then j else A.groups m g) = A.groups m g
    simp [Ne.symm this]
  | revoke t id => cases hk : A.grants id t <;> simp [apply, write, hk]
  | _ => rfl

theorem reach_back {A : Auth} {P B : Nat} {c : Change} (u : Unreachable A P B c) {s : Nat}
    (h : Reach (apply A c) P s) : Reach A P s := by
  induction h with
  | self => exact Reach.self
  | @group m g _ hg ih =>
    refine Reach.group ih ?_
    rw [← groups_apply_other (c := c) ?_ g]
    · exact hg
    · rintro g' j n rfl rfl; exact u ih
  | @parent s i x t w h l _ hi hs hx hl ih =>
    have hi' : A.grants i t = some h := by
      rcases grants_apply hi with old | ⟨t', h', rfl, rfl, rfl⟩
      · exact old
      · rcases u.2 with ⟨nr, _⟩ | ⟨_, _, _, np, _⟩
        · exact absurd (hs ▸ ih) nr
        · rw [np] at hx; cases hx
    have hl' : A.grants x w = some l := by
      rcases grants_apply hl with old | ⟨t', h', e, rfl, rfl⟩
      · exact old
      · cases c with
        | grant id t'' g =>
          cases e
          exact absurd hx (u.1 i t h hi' (hs ▸ ih))
        | _ => cases e
    exact Reach.parent ih hi' hs hx hl'

theorem reach_fwd {A : Auth} {P B : Nat} {c : Change} (u : Unreachable A P B c) {s : Nat}
    (h : Reach A P s) : Reach (apply A c) P s := by
  have keyed : ∀ i t h x, A.grants i t = some h → Reach A P h.subject → h.parent = some x →
      (apply A c).grants i t = some h ∧
      ∀ w l, A.grants x w = some l → (apply A c).grants x w = some l := by
    intro i t h x hi hr hx
    have np : ∀ id, NotParentOfReached A P id → x ≠ id :=
      fun id n e => n i t h hi hr (e ▸ hx)
    constructor
    · rw [grants_apply_other]
      · exact hi
      intro id t' hk ⟨e1, e2⟩
      subst e1 e2
      cases c with
      | grant id' t'' g =>
        cases hk
        rcases u.2 with ⟨_, no⟩ | ⟨_, _, _, _, po⟩
        · exact no h hi hr
        · rw [po h hi] at hx; cases hx
      | revoke t'' id' =>
        cases hk
        obtain ⟨old, ho, _, no | ⟨_, _, _, po⟩⟩ := u
        · rw [hi] at ho; cases ho; exact no hr
        · rw [hi] at ho; cases ho; rw [po] at hx; cases hx
      | _ => cases hk
    · intro w l hl
      rw [grants_apply_other]
      · exact hl
      intro id t' hk ⟨e1, e2⟩
      subst e1 e2
      cases c with
      | grant id' t'' g => cases hk; exact np x u.1 rfl
      | revoke t'' id' =>
        cases hk
        obtain ⟨_, _, n, _⟩ := u
        exact np x n rfl
      | _ => cases hk
  induction h with
  | self => exact Reach.self
  | @group m g hm hg ih =>
    refine Reach.group ih ?_
    rw [groups_apply_other (c := c) ?_ g]
    · exact hg
    · rintro g' j n rfl rfl; exact u hm
  | @parent s i x t w h l hs0 hi hs hx hl ih =>
    have k := keyed i t h x hi (hs ▸ hs0) hx
    exact Reach.parent ih k.1 hs hx (k.2 w l hl)

theorem folded_unmoved {A : Auth} {P B : Nat} {c : Change} (u : Unreachable A P B c)
    {ℓ : Lane} (f : Folded A P B ℓ) : ℓ ∉ moved A c := by
  have lane : ∀ s t, (¬ Reach A P s ∨ ∃ b, t = .branch b ∧ b ≠ B) → ¬ Folded A P B (laneOf s t) := by
    intro s t h f
    cases t with
    | branch b =>
      obtain ⟨r, e⟩ := f
      rcases h with n | ⟨b', e', ne⟩
      · exact n r
      · cases e'; exact ne e
    | entity => rcases h with n | ⟨_, e', _⟩; exact n f; cases e'
    | scope => rcases h with n | ⟨_, e', _⟩; exact n f; cases e'
  intro hm
  cases c with
  | principal p a => simp [moved] at hm; subst hm; exact u f
  | membership m g j => simp [moved] at hm; subst hm; exact u f
  | grant id t g =>
    rcases u.2 with ⟨ns, no⟩ | ⟨b, e, ne, _, _⟩
    · cases hk : A.grants id t with
      | none => simp [moved, hk] at hm; subst hm; exact lane _ _ (Or.inl ns) f
      | some old =>
        simp [moved, hk] at hm
        rcases hm with rfl | rfl
        · exact lane _ _ (Or.inl (no old hk)) f
        · exact lane _ _ (Or.inl ns) f
    · cases hk : A.grants id t with
      | none => simp [moved, hk] at hm; subst hm; exact lane _ _ (Or.inr ⟨b, e, ne⟩) f
      | some old =>
        simp [moved, hk] at hm
        rcases hm with rfl | rfl <;> exact lane _ _ (Or.inr ⟨b, e, ne⟩) f
  | revoke t id =>
    obtain ⟨old, ho, _, h⟩ := u
    simp [moved, ho] at hm
    subst hm
    exact lane _ _ (h.imp (fun x => x) (fun ⟨b, e, ne, _⟩ => ⟨b, e, ne⟩)) f
  | protection b l => simp [moved] at hm; subst hm; exact u f

/-- **Posture non-interference (S8).** A write `(P, B)` cannot reach leaves
its posture byte-identical. -/
theorem posture_noninterference (pol : Policy) {A : Auth} {P B : Nat} {c : Change}
    (u : Unreachable A P B c) (now head : Nat) :
    posture pol (apply A c) P B now head = posture pol A P B now head := by
  have fold : ∀ ℓ, Folded (apply A c) P B ℓ ↔ Folded A P B ℓ := by
    intro ℓ
    cases ℓ with
    | branch => exact Iff.rfl
    | subject s => exact ⟨reach_back u, reach_fwd u⟩
    | subjectOn s b => exact ⟨fun ⟨r, e⟩ => ⟨reach_back u r, e⟩, fun ⟨r, e⟩ => ⟨reach_fwd u r, e⟩⟩
  have img : image (apply A c) P B now = image A P B now := by
    funext ℓ
    unfold image
    by_cases f : Folded A P B ℓ
    · simp only [(fold ℓ).mpr f, f, ite_true, lanes_apply, advance_unmoved (folded_unmoved u f)]
    · have f' : ¬ Folded (apply A c) P B ℓ := fun x => f ((fold ℓ).mp x)
      simp only [f, f', ite_false]
  simp only [posture, img]

/-- Time passing no window boundary of a folded lane, whoever else's
grants open or lapse, leaves the posture byte-identical. -/
theorem posture_noninterference_time (pol : Policy) (A : Auth) (P B epoch : Nat) {now now' : Nat}
    (quiet : ∀ ℓ, Folded A P B ℓ → ∀ b ∈ (A.lanes ℓ).bounds, (b ≤ now ↔ b ≤ now')) :
    posture pol A P B now epoch = posture pol A P B now' epoch := by
  have img : image A P B now = image A P B now' := by
    funext ℓ
    unfold image
    by_cases f : Folded A P B ℓ
    · have same : (A.lanes ℓ).bounds.filter (fun b => decide (b ≤ now)) =
          (A.lanes ℓ).bounds.filter (fun b => decide (b ≤ now')) :=
        List.filter_congr (fun b hb => by simp [quiet ℓ f b hb])
      simp only [f, ite_true, reached, same]
    · simp only [f, ite_false]
  simp only [posture, img]

/-- A data commit (one that moves no relation edge) never moves a
posture, under any policy: it keeps the head's relation epoch. -/
theorem data_commit_keeps_posture (pol : Policy) {world : Nat → Data} (s : State) (h : Nat)
    (data : world h = world s.head) (P B : Nat) :
    posture pol s.auth P B s.now (relationEpoch world s h) = posture pol s.auth P B s.now s.epoch := by
  simp [relationEpoch, data]

/-- Under a relation-reading policy, a commit that moves a relation edge
always moves the posture: its epoch is new. -/
theorem relation_move_moves_posture {pol : Policy} (hb : pol.relationBound = true)
    {world : Nat → Data} {s : State} (bound : Bound world s) (h : Nat)
    (moves : world h ≠ world s.head) (P B : Nat) :
    posture pol s.auth P B s.now (relationEpoch world s h) ≠ posture pol s.auth P B s.now s.epoch := by
  unfold relationEpoch
  simp only [moves, ite_false]
  intro same
  have hd := congrArg Prod.snd same
  simp only [posture, hb, ite_true, Option.some.injEq] at hd
  exact moves (hd ▸ bound.symm)

/-! ## Reachability and load-bearing hypotheses -/

theorem decision_allowed {pol : Policy} {A : Auth} {d : Data} {P B : Nat} {r : Row} {now : Nat}
    (n : ¬ Applies pol A d P B r now false) (w : pol.withholds = false)
    (a : Applies pol A d P B r now true) : decision pol A d P B r now = .allowed := by
  classical
  unfold decision
  rw [ite_eq_right n, ite_eq_right (by simp [w]), ite_eq_left a]

theorem decision_withheld {pol : Policy} {A : Auth} {d : Data} {P B : Nat} {r : Row} {now : Nat}
    (n : ¬ Applies pol A d P B r now false) (w : pol.withholds = false)
    (a : ¬ Applies pol A d P B r now true) : decision pol A d P B r now = .withheld := by
  classical
  unfold decision
  rw [ite_eq_right n, ite_eq_right (by simp [w]), ite_eq_right a]

/-- Alice (subject 0) holds grant 1, an allow on scope 9. -/
def aliceReads : Holding := ⟨0, true, false, none, none, none⟩

def aliceHome : Auth where
  lanes := fun ℓ => if ℓ = .subject 0 then ⟨1, []⟩ else ⟨0, []⟩
  groups := fun _ _ => false
  grants := fun i t => if i = 1 ∧ t = .scope 9 then some aliceReads else none
  active := fun _ => true
  prot := fun _ => 0

def plain : Policy := ⟨false, false⟩
def noEdges : Data := ⟨fun _ => [], fun _ => false⟩
def row59 : Row := ⟨5, 9⟩

theorem aliceHome_tracked : Tracked aliceHome := by
  intro i t h hg b hb
  simp only [aliceHome] at hg
  by_cases k : i = 1 ∧ t = .scope 9
  · simp [k] at hg; subst hg; simp [windowOf, aliceReads] at hb
  · simp [k] at hg

theorem aliceHome_reach {s : Nat} (h : Reach aliceHome 0 s) : s = 0 := by
  induction h with
  | self => rfl
  | group _ hg _ => simp [aliceHome] at hg
  | @parent _ i x t _ h _ _ hi _ hx _ _ =>
    simp only [aliceHome] at hi
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hi; subst hi; simp [aliceReads] at hx
    · simp [k] at hi

theorem alice_allowed (now : Nat) :
    decision plain aliceHome noEdges 0 0 row59 now = .allowed := by
  have deny : ¬ Applies plain aliceHome noEdges 0 0 row59 now false := by
    rintro ⟨i, t, h, hg, ha, -⟩
    simp only [aliceHome] at hg
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hg; subst hg; simp [aliceReads] at ha
    · simp [k] at hg
  have allow : Applies plain aliceHome noEdges 0 0 row59 now true := by
    refine ⟨1, .scope 9, aliceReads, by simp [aliceHome], rfl, Member.self, rfl,
      ⟨fun v e => by simp [aliceReads] at e, fun e k => by simp [aliceReads] at k⟩, rfl, ?_⟩
    intro _ x hx
    simp [aliceReads] at hx
  exact decision_allowed deny rfl allow

theorem revoked_withheld (now : Nat) :
    decision plain (apply aliceHome (.revoke (.scope 9) 1)) noEdges 0 0 row59 now = .withheld := by
  have none_ : ∀ a, ¬ Applies plain (apply aliceHome (.revoke (.scope 9) 1)) noEdges 0 0 row59 now a := by
    rintro a ⟨i, t, h, hg, -⟩
    have hk : aliceHome.grants 1 (.scope 9) = some aliceReads := by simp [aliceHome]
    simp only [apply, write, hk] at hg
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hg
    · simp only [k, ite_false, aliceHome] at hg; simp at hg
  exact decision_withheld (none_ false) rfl (none_ true)

/-- Revoking Alice's grant changes what she sees, so her posture moves. -/
theorem revocation_moves_posture (now head : Nat) :
    disclosure plain aliceHome noEdges 0 0 row59 now ≠
      disclosure plain (apply aliceHome (.revoke (.scope 9) 1)) noEdges 0 0 row59 now ∧
    posture plain aliceHome 0 0 now head ≠
      posture plain (apply aliceHome (.revoke (.scope 9) 1)) 0 0 now head := by
  have moves : disclosure plain aliceHome noEdges 0 0 row59 now ≠
      disclosure plain (apply aliceHome (.revoke (.scope 9) 1)) noEdges 0 0 row59 now := by
    intro e
    have := congrArg Disclosure.decision e
    simp only [disclosure, alice_allowed, revoked_withheld] at this
    cases this
  refine ⟨moves, ?_⟩
  exact posture_complete_step (world := fun _ => noEdges) (s := ⟨aliceHome, now, head, head⟩)
    aliceHome_tracked rfl (Step.change _ (.revoke (.scope 9) 1)) 0 0 row59 moves

/-- Bob (subject 7) is granted scope 9: Alice's posture does not move. -/
theorem bob_grant_keeps_alice_posture (pol : Policy) (now head : Nat) :
    posture pol (apply aliceHome (.grant 2 (.scope 9) ⟨7, true, false, none, some 50, none⟩))
      0 0 now head = posture pol aliceHome 0 0 now head := by
  apply posture_noninterference
  show NotParentOfReached aliceHome 0 2 ∧ _
  refine ⟨?_, Or.inl ⟨fun r => absurd (aliceHome_reach r) (by decide), ?_⟩⟩
  · intro i t h hg _ hp
    simp only [aliceHome] at hg
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hg; subst hg; simp [aliceReads] at hp
    · simp [k] at hg
  · intro old ho; simp [aliceHome] at ho

/-- Without `Tracked`, a lapsing window the ledger never recorded changes
what Alice sees while her posture stands. -/
def lapsing : Auth := { aliceHome with
  grants := fun i t => if i = 1 ∧ t = .scope 9 then some { aliceReads with expiresAt := some 5 } else none }

theorem untracked_window_is_missed :
    ¬ Tracked lapsing ∧
    posture plain lapsing 0 0 1 0 = posture plain lapsing 0 0 6 0 ∧
    disclosure plain lapsing noEdges 0 0 row59 1 ≠ disclosure plain lapsing noEdges 0 0 row59 6 := by
  have get : lapsing.grants 1 (.scope 9) = some { aliceReads with expiresAt := some 5 } := by
    simp [lapsing]
  refine ⟨fun t => ?_, ?_, ?_⟩
  · have := t 1 (.scope 9) _ get 5 (by simp [windowOf])
    simp [lapsing, aliceHome, laneOf, aliceReads] at this
  · simp only [posture]
    congr 1
    funext ℓ
    unfold image
    have nb : (lapsing.lanes ℓ).bounds = [] := by
      by_cases e : ℓ = .subject 0 <;> simp [lapsing, aliceHome, e]
    by_cases f : Folded lapsing 0 0 ℓ <;> simp [f, reached, nb]
  · intro e
    have := congrArg Disclosure.decision e
    have early : Applies plain lapsing noEdges 0 0 row59 1 true :=
      ⟨1, .scope 9, _, get, rfl, Member.self, rfl,
        ⟨fun v k => by simp [aliceReads] at k, fun x k => by simp at k; omega⟩, rfl,
        fun _ x hx => by simp [aliceReads] at hx⟩
    have nodeny : ∀ n, ¬ Applies plain lapsing noEdges 0 0 row59 n false := by
      rintro n ⟨i, t, h, hg, ha, -⟩
      simp only [lapsing] at hg
      by_cases k : i = 1 ∧ t = .scope 9
      · simp [k] at hg; subst hg; simp [aliceReads] at ha
      · simp [k] at hg
    have late : ¬ Applies plain lapsing noEdges 0 0 row59 6 true := by
      rintro ⟨i, t, h, hg, -, -, -, ⟨-, lv⟩, -⟩
      simp only [lapsing] at hg
      by_cases k : i = 1 ∧ t = .scope 9
      · simp [k] at hg; subst hg; have := lv 5 rfl; omega
      · simp [k] at hg
    simp only [disclosure, decision_allowed (nodeny 1) rfl early,
      decision_withheld (nodeny 6) rfl late] at this
    cases this

/-- Without binding the posture to the relation epoch, moving a row's
relation edge (a commit, which `relationEpoch` makes its own epoch) changes
what Alice sees while the lanes stand. -/
def folderReads : Holding := ⟨0, true, false, none, none, none⟩

def folderHome : Auth := { aliceHome with
  grants := fun i t => if i = 1 ∧ t = .entity 3 then some folderReads else none }

def filed : Data := ⟨fun r => if r = 5 then [3] else [], fun _ => false⟩
def inheriting : Policy := ⟨true, false⟩

/-- Head 1 files row 5 in folder 3; head 2 does not. -/
def refiled (h : Nat) : Data := if h = 1 then filed else noEdges

theorem unbound_relation_move_is_missed :
    Steps refiled ⟨folderHome, 1, 1, 1⟩ ⟨folderHome, 1, 2, 2⟩ ∧
    image folderHome 0 0 1 = image folderHome 0 0 1 ∧
    disclosure inheriting folderHome (refiled 1) 0 0 row59 1 ≠
      disclosure inheriting folderHome (refiled 2) 0 0 row59 1 := by
  have own : relationEpoch refiled ⟨folderHome, 1, 1, 1⟩ 2 = 2 := by
    have moves : refiled 2 ≠ refiled 1 := by
      intro e
      have := congrFun (congrArg Data.filedIn e) 5
      simp [refiled, filed, noEdges] at this
    unfold relationEpoch
    simp only [moves, ite_false]
  have st := Step.commit (world := refiled) ⟨folderHome, 1, 1, 1⟩ 2
  rw [own] at st
  refine ⟨Steps.tail (Steps.refl _) st, rfl, fun e => ?_⟩
  simp only [refiled, ite_true, show (2 : Nat) ≠ 1 by decide, ite_false] at e
  have := congrArg Disclosure.decision e
  have get : folderHome.grants 1 (.entity 3) = some folderReads := by simp [folderHome]
  have nodeny : ∀ d, ¬ Applies inheriting folderHome d 0 0 row59 1 false := by
    rintro d ⟨i, t, h, hg, ha, -⟩
    simp only [folderHome] at hg
    by_cases k : i = 1 ∧ t = .entity 3
    · simp [k] at hg; subst hg; simp [folderReads] at ha
    · simp [k] at hg
  have via : Applies inheriting folderHome filed 0 0 row59 1 true :=
    ⟨1, .entity 3, _, get, rfl, Member.self, rfl,
      ⟨fun v k => by simp [folderReads] at k, fun x k => by simp [folderReads] at k⟩,
      Or.inr ⟨rfl, by simp [filed, row59]⟩, fun _ x hx => by simp [folderReads] at hx⟩
  have unfiled : ¬ Applies inheriting folderHome noEdges 0 0 row59 1 true := by
    rintro ⟨i, t, h, hg, -, -, -, -, hc, -⟩
    simp only [folderHome] at hg
    by_cases k : i = 1 ∧ t = .entity 3
    · obtain ⟨-, rfl⟩ := k
      rcases hc with e | ⟨-, m⟩
      · cases e
      · simp [noEdges] at m
    · simp [k] at hg
  simp only [disclosure, decision_allowed (nodeny filed) rfl via,
    decision_withheld (nodeny noEdges) rfl unfiled] at this
  cases this

/-- Alice (subject 0) holds grant 1, a delegable allow on scope 9; Bob
(subject 7) holds grant 2, delegated from it. `alice` is her standing. -/
def aliceDelegates : Holding := ⟨0, true, true, none, none, none⟩
def bobDelegated : Holding := ⟨7, true, false, none, none, some 1⟩

def delegatedHome (alice : Bool) : Auth where
  lanes := fun _ => ⟨0, []⟩
  groups := fun _ _ => false
  grants := fun i t =>
    if i = 1 ∧ t = .scope 9 then some aliceDelegates
    else if i = 2 ∧ t = .scope 9 then some bobDelegated else none
  active := fun p => if p = 0 then alice else true
  prot := fun _ => 0

theorem delegatedHome_member {alice : Bool} {s : Nat} (h : Member (delegatedHome alice) 7 s) :
    s = 7 := by
  induction h with
  | self => rfl
  | group _ hg _ => simp [delegatedHome] at hg

/-- Bob's delegated grant opens row 5 while Alice stands. -/
theorem delegation_allowed_while_grantor_active (now : Nat) :
    decision plain (delegatedHome true) noEdges 7 0 row59 now = .allowed := by
  have deny : ¬ Applies plain (delegatedHome true) noEdges 7 0 row59 now false := by
    rintro ⟨i, t, h, hg, ha, -⟩
    simp only [delegatedHome] at hg
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hg; subst hg; simp [aliceDelegates] at ha
    · by_cases k2 : i = 2 ∧ t = .scope 9
      · simp [k2] at hg; subst hg; simp [bobDelegated] at ha
      · simp [k, k2] at hg
  have allow : Applies plain (delegatedHome true) noEdges 7 0 row59 now true := by
    refine ⟨2, .scope 9, bobDelegated, by simp [delegatedHome], rfl, Member.self,
      by simp [delegatedHome],
      ⟨fun v e => by simp [bobDelegated] at e, fun e k => by simp [bobDelegated] at k⟩, rfl, ?_⟩
    intro _ x hx
    simp [bobDelegated] at hx; subst hx
    refine ⟨aliceDelegates, by simp [delegatedHome], rfl, rfl,
      ⟨fun v e => by simp [aliceDelegates] at e, fun e k => by simp [aliceDelegates] at k⟩,
      by simp [delegatedHome], ?_⟩
    intro x hx
    simp [aliceDelegates] at hx
  exact decision_allowed deny rfl allow

/-- Once Alice is deactivated, Bob's grant delegated from hers opens
nothing (`Authorizer::parent_link`, `DelegationFault::GrantorSuspended`). -/
theorem delegation_withheld_once_grantor_suspended (now : Nat) :
    decision plain (delegatedHome false) noEdges 7 0 row59 now = .withheld := by
  have none_ : ∀ a, ¬ Applies plain (delegatedHome false) noEdges 7 0 row59 now a := by
    rintro a ⟨i, t, h, hg, ha, hm, -, -, -, hch⟩
    have hs := delegatedHome_member hm
    simp only [delegatedHome] at hg
    by_cases k : i = 1 ∧ t = .scope 9
    · simp [k] at hg; subst hg; simp [aliceDelegates] at hs
    · by_cases k2 : i = 2 ∧ t = .scope 9
      · simp [k2] at hg; subst hg
        obtain ⟨rfl, rfl⟩ := k2
        cases a with
        | false => simp [bobDelegated] at ha
        | true =>
          obtain ⟨l, hl, -, -, -, act, -⟩ := hch rfl 1 rfl
          simp [delegatedHome] at hl; subst hl
          simp [delegatedHome, aliceDelegates] at act
      · simp [k, k2] at hg
  exact decision_withheld (none_ false) rfl (none_ true)

end PostureSoundness
