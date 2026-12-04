/-!
# `ForkGrantCeiling` (Inv 15)

Inside a fork an authority holds only while every basis of its ceiling holds
it too: the origin frontier of the fork and of each ancestor, live production,
and every forker in the chain, judged as the principal it still is in live
production. `ForkCeiling::require` walks the verified `ceiling_roster` (each
origin, then production, then each forker) and reads each again at every
decision, so a
revocation in production restricts an already open fork at once. A fork
whose ancestry is unbound, evidence that cannot be established, and a forker
production no longer knows all refuse. A fork's environment extends its
parent's origins and forkers (`govern`, `bind`), so a nested fork never
widens its ancestors' ceiling.

proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/fork_ceiling.rs:94-136 sha256:a651d0c88b450850851752c23db4f98451d481e078df58451e7bdb94263d7b45
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/fork_ceiling.rs:144-190 sha256:2183fe0f75c4bbeeb18b0f3a18312b9976831d925115e63bf005fa08f7e8eb55
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/fork_ceiling.rs:198-260 sha256:34f01af0846c1e6c5eb14f9a5a4899eed3dd80b1b1d3e98bf3dab38b550930f9
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/fork_ceiling/roster/mod.rs:40-81 sha256:82a3e1c811432be2fc7dca55152e5810a884d99a726137e0436bb11b82f34231
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/environments.rs:99-137 sha256:7c1228081013d7e978bfeda3ec64c0cd496dc9c6718e8abe4e11d96a2b36477c
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/environments.rs:140-174 sha256:08e14c2dbd58bc304c07a573066b3f0649b99cf47e8fd14c711dadbb7f6bd53c
-/

namespace SemanticGit.ForkGrantCeiling

/-- What one basis answers for one subject. -/
inductive Answer where
  | grants
  | withholds
  /-- The evidence could not be established. -/
  | unestablished
  /-- The request was stopped; that is no verdict on the authority. -/
  | stopped
  deriving DecidableEq, Repr

inductive Verdict where
  | refused
  | stopped
  /-- The forker's identity could not be judged current in production. -/
  | currentness
  deriving DecidableEq, Repr

/-- Where an answer is read. -/
inductive Basis where
  | origin (branch : Nat)
  | production
  deriving DecidableEq, Repr

/-- Whose authority is judged. -/
inductive Subject where
  | acting
  | forker (principal : Nat)
  deriving DecidableEq, Repr

/-- The environment one decision is checked against, as `govern` and `bind`
build it: this fork's origin and forker first, then its ancestors'. -/
structure Environment where
  origins : List Nat
  forkers : List Nat
  deriving DecidableEq, Repr

def Environment.nest (parent : Environment) (origin forker : Nat) : Environment :=
  ⟨origin :: parent.origins, forker :: parent.forkers⟩

/-- `check` inside `ForkCeiling::require`. -/
def check : Answer → Except Verdict Unit
  | .grants => .ok ()
  | .stopped => .error .stopped
  | .withholds | .unestablished => .error .refused

def checkAll : List Answer → Except Verdict Unit
  | [] => .ok ()
  | answer :: rest =>
    match check answer with
    | .ok () => checkAll rest
    | .error verdict => .error verdict

/-- Every forker, as live production resolves it now (`forkers`). -/
def resolveAll (resolve : Nat → Except Verdict (Option Nat)) :
    List Nat → Except Verdict (List Nat)
  | [] => .ok []
  | forker :: rest =>
    match resolve forker with
    | .error verdict => .error verdict
    | .ok none => .error .refused
    | .ok (some principal) =>
      match resolveAll resolve rest with
      | .ok principals => .ok (principal :: principals)
      | .error verdict => .error verdict

/-- `observe_governed_capability`'s question for a forker: production already
answered for the acting principal itself. -/
def forkerAnswer (acting : Nat) (permits : Basis → Subject → Answer) (forker : Nat) : Answer :=
  if forker = acting then .grants else permits .production (.forker forker)

/-- `fork_ceiling` and `ForkCeiling::require`. -/
def require (environment : Environment) (acting : Nat) (permits : Basis → Subject → Answer)
    (resolve : Nat → Except Verdict (Option Nat)) : Except Verdict Unit :=
  if environment.origins = [] then .error .refused
  else
    match checkAll (environment.origins.map fun origin => permits (.origin origin) .acting) with
    | .error verdict => .error verdict
    | .ok () =>
      match check (permits .production .acting) with
      | .error verdict => .error verdict
      | .ok () =>
        match resolveAll resolve environment.forkers with
        | .error verdict => .error verdict
        | .ok principals => checkAll (principals.map (forkerAnswer acting permits))

/-- An authority holds in the fork only when the branch's own observation and
the whole ceiling hold it. -/
def admitted (local_ : Bool) (environment : Environment) (acting : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat)) : Bool :=
  local_ && (require environment acting permits resolve matches .ok ())

theorem checkAll_ok (answers : List Answer) :
    checkAll answers = .ok () ↔ ∀ answer ∈ answers, answer = .grants := by
  induction answers with
  | nil => simp [checkAll]
  | cons answer rest ih =>
    cases answer <;> simp [checkAll, check, ih]

theorem resolveAll_ok (resolve : Nat → Except Verdict (Option Nat)) (forkers : List Nat)
    (principals : List Nat) (resolved : resolveAll resolve forkers = .ok principals) :
    principals.length = forkers.length ∧
      ∀ forker ∈ forkers, ∃ principal ∈ principals, resolve forker = .ok (some principal) := by
  induction forkers generalizing principals with
  | nil => simp [resolveAll] at resolved; subst resolved; simp
  | cons forker rest ih =>
    simp only [resolveAll] at resolved
    split at resolved
    · cases resolved
    · cases resolved
    · rename_i principal found
      split at resolved
      · rename_i more rested
        cases resolved
        have := ih more rested
        refine ⟨by simp [this.1], ?_⟩
        intro f mem
        simp at mem
        rcases mem with rfl | inner
        · exact ⟨principal, by simp, found⟩
        · obtain ⟨p, pm, pr⟩ := this.2 f inner
          exact ⟨p, by simp [pm], pr⟩
      · cases resolved

/-- The ceiling holds exactly when the ancestry is bound and every origin,
live production and every resolved forker grant it. -/
theorem ForkGrantCeiling (environment : Environment) (acting : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat)) :
    require environment acting permits resolve = .ok () ↔
      environment.origins ≠ [] ∧
        (∀ origin ∈ environment.origins, permits (.origin origin) .acting = .grants) ∧
        permits .production .acting = .grants ∧
        ∃ principals, resolveAll resolve environment.forkers = .ok principals ∧
          ∀ principal ∈ principals, forkerAnswer acting permits principal = .grants := by
  unfold require
  by_cases unbound : environment.origins = []
  · simp [unbound]
  · have originsIff :
        checkAll (environment.origins.map fun origin => permits (.origin origin) .acting) = .ok () ↔
          ∀ origin ∈ environment.origins, permits (.origin origin) .acting = .grants := by
      rw [checkAll_ok]; simp
    have checkIff : ∀ answer, check answer = .ok () ↔ answer = .grants := by
      intro answer; cases answer <;> simp [check]
    simp only [unbound, ite_false]
    constructor
    · intro h
      split at h
      · cases h
      · rename_i origins
        split at h
        · cases h
        · rename_i production
          split at h
          · cases h
          · rename_i principals resolved
            refine ⟨unbound, originsIff.1 origins, (checkIff _).1 production, principals, resolved,
              fun p mem => (checkAll_ok _).1 h _ (List.mem_map_of_mem mem)⟩
    · rintro ⟨_, all, production, principals, resolved, forkers⟩
      rw [originsIff.2 all]
      simp only [production, check, resolved]
      exact (checkAll_ok _).2 (by simpa using forkers)

/-- A revocation in live production refuses the fork's next decision, whatever
its origin and its own branch still say. -/
theorem production_revocation_restricts_the_fork (local_ : Bool) (environment : Environment)
    (acting : Nat) (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat))
    (revoked : permits .production .acting = .withholds) :
    admitted local_ environment acting permits resolve = false := by
  have : require environment acting permits resolve ≠ .ok () := by
    rw [Ne, ForkGrantCeiling]; simp [revoked]
  unfold admitted
  cases h : require environment acting permits resolve with
  | error v => simp
  | ok u => exact absurd h this

/-- Evidence that cannot be established refuses, never admits. -/
theorem unestablished_evidence_refuses (environment : Environment) (acting : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat))
    (basis : Basis) (missing : permits basis .acting = .unestablished)
    (read : basis = .production ∨ ∃ origin ∈ environment.origins, basis = .origin origin) :
    require environment acting permits resolve ≠ .ok () := by
  rw [Ne, ForkGrantCeiling]
  rcases read with rfl | ⟨origin, mem, rfl⟩
  · simp [missing]
  · intro ⟨_, all, _⟩
    have := all origin mem
    rw [missing] at this
    cases this

/-- A forker live production no longer knows refuses every decision in the fork. -/
theorem unknown_forker_refuses (environment : Environment) (acting forker : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat))
    (mem : forker ∈ environment.forkers) (gone : resolve forker = .ok none) :
    require environment acting permits resolve ≠ .ok () := by
  rw [Ne, ForkGrantCeiling]
  rintro ⟨_, _, _, principals, resolved, _⟩
  obtain ⟨principal, _, found⟩ := (resolveAll_ok resolve _ principals resolved).2 forker mem
  rw [gone] at found
  cases found

/-- A nested fork never widens its ancestors' ceiling, at any depth. -/
theorem nested_fork_never_widens (parent : Environment) (origin forker acting : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat))
    (bound : parent.origins ≠ [])
    (child : require (parent.nest origin forker) acting permits resolve = .ok ()) :
    require parent acting permits resolve = .ok () := by
  rw [ForkGrantCeiling] at child ⊢
  obtain ⟨_, origins, production, principals, resolved, forkers⟩ := child
  refine ⟨bound, fun o mem => origins o (by simp [Environment.nest, mem]), production, ?_⟩
  simp only [Environment.nest, resolveAll] at resolved
  split at resolved
  · cases resolved
  · cases resolved
  · rename_i principal _
    split at resolved
    · rename_i more rested
      cases resolved
      exact ⟨more, rested, fun p mem => forkers p (by simp [mem])⟩
    · cases resolved

theorem nested_ceiling_at_any_depth (environment : Environment) (chain : List (Nat × Nat))
    (acting : Nat) (permits : Basis → Subject → Answer)
    (resolve : Nat → Except Verdict (Option Nat)) (bound : environment.origins ≠ [])
    (deepest : require (chain.foldl (fun env level => env.nest level.1 level.2) environment) acting
      permits resolve = .ok ()) :
    require environment acting permits resolve = .ok () := by
  induction chain generalizing environment with
  | nil => simpa using deepest
  | cons level rest ih =>
    simp only [List.foldl_cons] at deepest
    have nested := ih (environment.nest level.1 level.2) (by simp [Environment.nest]) deepest
    exact nested_fork_never_widens environment level.1 level.2 acting permits resolve bound nested

/-- A fork whose ancestry is not yet bound refuses. -/
theorem unbound_ancestry_refuses (forkers : List Nat) (acting : Nat)
    (permits : Basis → Subject → Answer) (resolve : Nat → Except Verdict (Option Nat)) :
    require ⟨[], forkers⟩ acting permits resolve = .error .refused := rfl

/-- A grandchild admitted by every basis, and the same grandchild after the
grandparent's forker is revoked in production. -/
def grandchild : Environment := ⟨[3, 2, 1], [7, 6, 5]⟩

def everyone (_ : Basis) (_ : Subject) : Answer := .grants

def revokedForker : Basis → Subject → Answer
  | .production, .forker 5 => .withholds
  | _, _ => .grants

def known (principal : Nat) : Except Verdict (Option Nat) := .ok (some principal)

theorem ceiling_admits_and_revokes :
    admitted true grandchild 9 everyone known = true ∧
      admitted true grandchild 9 revokedForker known = false ∧
      admitted false grandchild 9 everyone known = false := by
  decide

end SemanticGit.ForkGrantCeiling
