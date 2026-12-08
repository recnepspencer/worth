/-
Two reuse boundaries on the warm `session.run` path.

Mirrors
  workspaces/worth-query/crates/worth-query-installation/src/application_operation/binding/
    installed_binding.rs        `installed_mutation_binding`       -> `fastM`
                                (the unchanged full validation      -> `slowM`)
    mutation_binding_reuse.rs   `reuse`, `remember`                -> `reuse`, `remember`
  crates/worth-execution/src/backend/meter/kernel_state_pool.rs
                                `acquire`, `release`               -> `acquire`, `release`

Mutation bindings. One installed-schema instance holds a fixed member list and
a fixed mutation catalogue, so its full validation of a requested binding
(rebuild `Binding::descriptor()`, compare it with the catalogue entry, install
the principal binding) is a pure function `validate` of the requested
`(identity, binding type)`. The instance remembers a binding only after that
validation succeeded and reuses it only for the exact identity and binding type.
Under `Inv` (every remembered binding is what the full validation yields):

  * `fast_equiv`: the outcome with reuse is exactly the full validation's;
  * `fast_inv`: the invariant survives every lookup;
  * `refusal_never_masked`, `refusal_not_remembered`: a refused binding is
    refused with reuse too and is never remembered;
  * `impostor_takes_full_validation`: a same-identity binding of another Rust
    type pays the full validation (and so meets its refusal);
  * `fresh_instance_takes_full_validation`: a new or rebound schema starts empty;
  * `warm_hit_cost`: a remembered lookup costs one ordered-map probe and one indexed operation
    slot retain, independent of the descriptor rebuild `s.cost`;
  * `binding_vector_outcomes`, `binding_vector_steps`: the decided trace the Rust
    court `a_validated_mutation_binding_is_reused_without_masking_an_impostor`
    replays.

Kernel state cells. Each admitted scope builds its whole kernel state `st`; the
per-thread pool lends only the heap cell. `release` pools a cell only when its
finishing owner is the cell's only owner, vacating it first, and the pool is
bounded. Under `PoolVacant` (every pooled cell holds `vacant`):

  * `acquire_holds_exactly_the_new_state`: whatever the pool held, the acquired
    cell holds exactly the state the scope built: nothing crosses scopes;
  * `release_keeps_pool_vacant`, `release_bounded`: the invariant and the bound
    survive every release;
  * `shared_cell_not_pooled`: a cell another owner still reaches is never pooled;
  * `cell_vector`: the decided trace the Rust courts
    `a_reused_cell_carries_nothing_from_the_scope_that_finished_in_it` and
    `a_cell_another_owner_still_reaches_is_not_pooled` replay.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/binding/installed_binding.rs:127-176 sha256:d3b810144352df7e151363ed81506ab74ead3017141ad0e3e0ff33c296d4bb2a
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/binding/mutation_binding_reuse.rs:48-91 sha256:3acc46cab516629a577a0a01ca736cce2f68ca6e280001a104acb4fe4494c000
-- proof-mirror: crates/worth-execution/src/backend/meter/kernel_state_pool.rs:25-66 sha256:ee4c7feaeeee26ece14273bedda9951bcacc743a5ad4b7f1b8a5f7de32814863

namespace WarmScopeAndBindingReuse

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-! ## Mutation binding reuse -/

/-- A requested binding: its identity and its Rust binding type identity. -/
structure Key where
  name : Nat
  ty : Nat
  deriving DecidableEq, Repr

/-- The validated meaning a lookup returns (catalogue entry and principal). -/
abbrev Meaning := Nat

/-- One installed-schema instance: its full validation and its step cost. -/
structure Schema where
  validate : Key → Option Meaning
  cost : Nat

def slowM (s : Schema) (k : Key) : TimeM (Option Meaning) :=
  ⟨s.validate k, s.cost⟩

/-- The instance's reuse map, keyed by identity, remembering the binding type. -/
abbrev Memo := Nat → Option (Nat × Meaning)

def reuse (m : Memo) (k : Key) : Option Meaning :=
  match m k.name with
  | some (ty, b) => if ty = k.ty then some b else none
  | none => none

def remember (m : Memo) (k : Key) (b : Meaning) : Memo :=
  fun x => if x = k.name then (match m x with | some e => some e | none => some (k.ty, b)) else m x

def fastM (probe : Nat) (s : Schema) (m : Memo) (k : Key) : TimeM (Option Meaning × Memo) :=
  match reuse m k with
  | some b => ⟨(some b, m), probe⟩
  | none =>
    match s.validate k with
    | some b => ⟨(some b, remember m k b), probe + s.cost + probe⟩
    | none => ⟨(none, m), probe + s.cost⟩

def Inv (s : Schema) (m : Memo) : Prop :=
  ∀ n ty b, m n = some (ty, b) → s.validate ⟨n, ty⟩ = some b

theorem reuse_spec {m : Memo} {k : Key} {b : Meaning} (h : reuse m k = some b) :
    m k.name = some (k.ty, b) := by
  cases hm : m k.name with
  | none => simp [reuse, hm] at h
  | some e =>
    obtain ⟨ty, b'⟩ := e
    simp only [reuse, hm] at h
    by_cases ht : ty = k.ty
    · simp only [ht, ite_true, Option.some.injEq] at h
      subst h
      rw [ht]
    · simp [ht] at h

theorem hit_is_full {s : Schema} {m : Memo} {k : Key} {b : Meaning}
    (hinv : Inv s m) (h : reuse m k = some b) : s.validate k = some b := by
  have hm := reuse_spec h
  have := hinv k.name k.ty b hm
  cases k
  exact this

theorem fast_equiv (probe : Nat) (s : Schema) (m : Memo) (k : Key) (hinv : Inv s m) :
    (fastM probe s m k).val.1 = (slowM s k).val := by
  cases hr : reuse m k with
  | some b => simp [fastM, slowM, hr, hit_is_full hinv hr]
  | none =>
    simp only [fastM, slowM, hr]
    cases s.validate k <;> rfl

theorem fast_inv (probe : Nat) (s : Schema) (m : Memo) (k : Key) (hinv : Inv s m) :
    Inv s (fastM probe s m k).val.2 := by
  cases hr : reuse m k with
  | some b => simp only [fastM, hr]; exact hinv
  | none =>
    cases hv : s.validate k with
    | none => simp only [fastM, hr, hv]; exact hinv
    | some b =>
      simp only [fastM, hr, hv]
      intro n ty e he
      unfold remember at he
      by_cases hn : n = k.name
      · subst hn
        cases hm : m k.name with
        | some e' =>
          simp only [hm, ite_true, Option.some.injEq] at he
          subst he
          exact hinv k.name ty e hm
        | none =>
          simp only [hm, ite_true, Option.some.injEq, Prod.mk.injEq] at he
          obtain ⟨hty, hb⟩ := he
          subst hty hb
          cases k
          exact hv
      · simp only [hn, ite_false] at he
        exact hinv n ty e he

theorem refusal_never_masked (probe : Nat) (s : Schema) (m : Memo) (k : Key)
    (hinv : Inv s m) (hrefused : s.validate k = none) : (fastM probe s m k).val.1 = none := by
  rw [fast_equiv probe s m k hinv]
  exact hrefused

theorem refusal_not_remembered (probe : Nat) (s : Schema) (m : Memo) (k : Key)
    (hrefused : (fastM probe s m k).val.1 = none) : (fastM probe s m k).val.2 = m := by
  revert hrefused
  cases hr : reuse m k with
  | some b => simp [fastM, hr]
  | none =>
    simp only [fastM, hr]
    cases s.validate k <;> simp

theorem miss_cost (probe : Nat) (s : Schema) (m : Memo) (k : Key) (hr : reuse m k = none) :
    s.cost ≤ (fastM probe s m k).steps := by
  simp only [fastM, hr]
  cases s.validate k <;> simp <;> omega

theorem impostor_takes_full_validation (probe : Nat) (s : Schema) (m : Memo) (k : Key)
    (ty : Nat) (b : Meaning) (hm : m k.name = some (ty, b)) (hty : ty ≠ k.ty) :
    reuse m k = none ∧ s.cost ≤ (fastM probe s m k).steps := by
  have hr : reuse m k = none := by simp [reuse, hm, hty]
  exact ⟨hr, miss_cost probe s m k hr⟩

theorem fresh_instance_takes_full_validation (probe : Nat) (s : Schema) (k : Key) :
    (fastM probe s (fun _ => none) k).val.1 = (slowM s k).val ∧
      s.cost ≤ (fastM probe s (fun _ => none) k).steps :=
  ⟨fast_equiv probe s _ k (fun _ _ _ h => by cases h), miss_cost probe s _ k rfl⟩

theorem warm_hit_cost (probe : Nat) (s : Schema) (m : Memo) (k : Key) (b : Meaning)
    (h : reuse m k = some b) :
    (fastM probe s m k).steps = probe ∧ (fastM probe s m k).val = (some b, m) := by
  simp [fastM, h]

/-! ### Decided binding vector -/

def genuine : Key := ⟨0, 1⟩
/-- Same identity and principal types, another principal binding. -/
def principalImpostor : Key := ⟨0, 2⟩
/-- Same identity, another handler. -/
def handlerImpostor : Key := ⟨0, 3⟩

def bindingSchema : Schema where
  validate k := if k = genuine then some 7 else none
  cost := 100

def runBindings (probe : Nat) (s : Schema) : List Key → Memo → List (Option Meaning) × Nat
  | [], _ => ([], 0)
  | k :: ks, m =>
    let r := fastM probe s m k
    let t := runBindings probe s ks r.val.2
    (r.val.1 :: t.1, r.steps + t.2)

/-- One schema: genuine, genuine, two impostors; then a rebound schema. -/
def bindingVector : List (Option Meaning) × Nat :=
  let first := runBindings 1 bindingSchema
    [genuine, genuine, principalImpostor, handlerImpostor] (fun _ => none)
  let rebound := runBindings 1 bindingSchema [genuine] (fun _ => none)
  (first.1 ++ rebound.1, first.2 + rebound.2)

theorem binding_vector_outcomes :
    bindingVector.1 = [some 7, some 7, none, none, some 7] := by decide

/-- Cold validation (102), one warm probe (1), two refused impostors (101 each)
and the rebound schema's own cold validation (102). -/
theorem binding_vector_steps : bindingVector.2 = 407 := by decide

/-! ## Kernel state cells -/

structure Cell (α : Type) where
  id : Nat
  content : α
  deriving DecidableEq, Repr

/-- `acquire`: pop a pooled cell and overwrite it whole, or allocate `fresh`. -/
def acquire {α : Type} (pool : List (Cell α)) (fresh : Nat) (st : α) : Cell α × List (Cell α) :=
  match pool with
  | c :: rest => (⟨c.id, st⟩, rest)
  | [] => (⟨fresh, st⟩, [])

/-- `release`: pool only an exclusively owned cell, vacated, within the bound. -/
def release {α : Type} (vacant : α) (cap : Nat) (pool : List (Cell α)) (c : Cell α)
    (owners : Nat) : List (Cell α) :=
  if owners = 1 ∧ pool.length < cap then ⟨c.id, vacant⟩ :: pool else pool

def PoolVacant {α : Type} (vacant : α) (pool : List (Cell α)) : Prop :=
  ∀ c ∈ pool, c.content = vacant

theorem acquire_holds_exactly_the_new_state {α : Type} (pool : List (Cell α)) (fresh : Nat)
    (st : α) : (acquire pool fresh st).1.content = st := by
  cases pool <;> rfl

theorem acquire_keeps_pool_vacant {α : Type} (vacant : α) (pool : List (Cell α)) (fresh : Nat)
    (st : α) (h : PoolVacant vacant pool) : PoolVacant vacant (acquire pool fresh st).2 := by
  cases pool with
  | nil => intro c hc; cases hc
  | cons c rest => exact fun x hx => h x (List.mem_cons_of_mem c hx)

theorem release_keeps_pool_vacant {α : Type} (vacant : α) (cap : Nat) (pool : List (Cell α))
    (c : Cell α) (owners : Nat) (h : PoolVacant vacant pool) :
    PoolVacant vacant (release vacant cap pool c owners) := by
  unfold release
  split
  · intro x hx
    cases hx with
    | head => rfl
    | tail _ hx => exact h x hx
  · exact h

theorem release_bounded {α : Type} (vacant : α) (cap : Nat) (pool : List (Cell α)) (c : Cell α)
    (owners : Nat) (h : pool.length ≤ cap) : (release vacant cap pool c owners).length ≤ cap := by
  unfold release
  split
  · rename_i hc
    simp only [List.length_cons]
    omega
  · exact h

theorem shared_cell_not_pooled {α : Type} (vacant : α) (cap : Nat) (pool : List (Cell α))
    (c : Cell α) (owners : Nat) (h : owners ≠ 1) : release vacant cap pool c owners = pool := by
  simp [release, h]

/-! ### Decided cell vector (states: 0 vacant, 1 finished scope, 2 next scope) -/

/-- Scope 1 finishes alone and is pooled; scope 2 takes that cell and holds only
its own state; a finished cell still shared is not pooled. -/
def cellVector : (Nat × Nat × Nat) × (Nat × Nat) :=
  let (first, pool0) := acquire ([] : List (Cell Nat)) 10 1
  let pool1 := release 0 32 pool0 first 1
  let (next, pool2) := acquire pool1 11 2
  let pool3 := release 0 32 pool2 ⟨12, 1⟩ 2
  ((pool1.length, next.id, next.content), (pool2.length, pool3.length))

theorem cell_vector : cellVector = ((1, 10, 2), (0, 0)) := by decide

end WarmScopeAndBindingReuse
