/-
Install-time meaning reused on the warm `session.run` path.

Mirrors
  workspaces/worth-query/crates/worth-query-installation/src/application_operation/
    installed.rs                 `from_installed_schema`            -> `fastM`
                                 (the unchanged full installation    -> `slowM`)
    installed/instance_reuse.rs  `reuse`, `remember`                -> `reuse`, `remember`
    installed/retention.rs       `InstalledOperationCatalog::register`-> `register`
  crates/worth-signal/src/data/resource/policy_registry/registry/mod.rs
                                 `FrozenResourcePolicyRegistry::built_in` -> `builtInM`

Installed operations. One installed-schema instance holds immutable
installation inputs, so its full installation (`slowM`: resolve, compile,
derive obligations, encode and digest contracts, then register in the shared
insert-only catalogue) is a pure function of the requested
`(name, Operation, Input)`. The instance remembers an installation only after
the catalogue accepted it, and reuses it only for the exact name and both type
identities. Under the invariant `Inv` (every remembered backing is what the
full installation yields and is the catalogue's entry):

  * `fast_equiv`: reuse returns exactly the full installation's outcome and
    leaves the catalogue exactly as the full installation would;
  * `fast_inv`: the invariant survives every call;
  * `refusal_never_masked`, `refusal_not_remembered`: a refused installation
    is refused with reuse too and is never remembered;
  * `type_mismatch_takes_full_installation`: a same-name impostor type pays
    the full installation (and so meets its refusal);
  * `fresh_instance_takes_full_installation`: a new or rebound schema instance
    starts empty, so reuse never crosses instances;
  * `warm_hit_cost`, `warm_repeat_cost`, `first_then_warm`: a warm call costs
    one ordered-map probe, independent of the contract size `s.cost`, and
    after one successful installation every repeat is warm;
  * `vector_outcomes`, `vector_steps`: the decided trace the Rust court
    `installed_operation_reuse_reproduces_the_lean_model_vectors` replays.

Built-in policy registry. `builtIn_equiv`, `builtIn_inv`, `builtIn_warm_cost`:
every call returns the one frozen registry, and after the first call each
call costs one shared clone instead of a fresh freeze.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed.rs:131-152 sha256:202dd9a96cf0791aa8fb81c54bf806b15b1aa64090f44d4bf1b222ecfeddd475
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/instance_reuse.rs:20-70 sha256:776de4c764bfd28cdeb585e4778a3815048071a631b857b2181a79d5055596be
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/retention.rs:58-78 sha256:f397ca69840d1f95e63f62d23f2f152fe3f744949fe74461a345a44516c65310
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/retention.rs:81-86 sha256:de98afbcb033c44b156a1a29d8c298eef21d6b86ae0f8d093f974bc93fbc97dd
-- proof-mirror: crates/worth-signal/src/data/resource/policy_registry/registry/mod.rs:77-88 sha256:1bb19833be831a334ba2752a8d0a633539e5a760b59f27e31aa9433ff2c2e9c4

namespace InstalledOperationReuse

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- A requested operation: its name and the `Operation` / `Input` type identities. -/
structure Key where
  name : Nat
  opTy : Nat
  inTy : Nat
  deriving DecidableEq, Repr

/-- An installed backing: its catalogue name, type identities and compared meaning
(binding, contracts, authority seal, definition identity). -/
structure Backing where
  decl : Nat
  opTy : Nat
  inTy : Nat
  meaning : Nat
  deriving DecidableEq, Repr

/-- One installed-schema instance: the full installation and its step cost. -/
structure Schema where
  install : Key → Option Backing
  cost : Nat

/-- A successful installation carries the requested type identities. -/
def TypesFaithful (s : Schema) : Prop :=
  ∀ k b, s.install k = some b → b.opTy = k.opTy ∧ b.inTy = k.inTy

/-- The shared, insert-only catalogue. -/
abbrev Catalog := Nat → Option Backing

def register (c : Catalog) (b : Backing) : Option Catalog :=
  match c b.decl with
  | none => some (fun n => if n = b.decl then some b else c n)
  | some e => if e = b then some c else none

/-- `from_installed_schema` without reuse. -/
def slowM (s : Schema) (c : Catalog) (k : Key) : TimeM (Option Backing × Catalog) :=
  match s.install k with
  | none => ⟨(none, c), s.cost⟩
  | some b =>
    match register c b with
    | none => ⟨(none, c), s.cost + 1⟩
    | some c' => ⟨(some b, c'), s.cost + 1⟩

/-- The instance's reuse map, keyed by requested name. -/
abbrev Memo := Nat → Option Backing

def reuse (m : Memo) (k : Key) : Option Backing :=
  match m k.name with
  | some b => if b.opTy = k.opTy ∧ b.inTy = k.inTy then some b else none
  | none => none

def remember (m : Memo) (n : Nat) (b : Backing) : Memo :=
  fun x => if x = n then (match m n with | some e => some e | none => some b) else m x

/-- `from_installed_schema` with reuse; `probe` is one ordered-map lookup
(O(log installed operations)), never a function of the contract size. -/
def fastM (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key) :
    TimeM (Option Backing × Catalog × Memo) :=
  match reuse m k with
  | some b => ⟨(some b, c, m), probe⟩
  | none =>
    let r := slowM s c k
    match r.val.1 with
    | some b => ⟨(some b, r.val.2, remember m k.name b), probe + r.steps + probe⟩
    | none => ⟨(none, r.val.2, m), probe + r.steps⟩

def Inv (s : Schema) (c : Catalog) (m : Memo) : Prop :=
  ∀ n b, m n = some b → s.install ⟨n, b.opTy, b.inTy⟩ = some b ∧ c b.decl = some b

/-- The full installation either refuses, leaving the catalogue unchanged, or
installs `b` and the catalogue accepts it. -/
theorem slow_cases (s : Schema) (c : Catalog) (k : Key) :
    ((slowM s c k).val = (none, c) ∧ s.cost ≤ (slowM s c k).steps) ∨
      ∃ b c', s.install k = some b ∧ register c b = some c' ∧
        slowM s c k = ⟨(some b, c'), s.cost + 1⟩ := by
  cases hi : s.install k with
  | none => exact Or.inl (by simp [slowM, hi])
  | some b =>
    cases hr : register c b with
    | none => exact Or.inl (by simp [slowM, hi, hr])
    | some c' => exact Or.inr ⟨b, c', rfl, hr, by simp [slowM, hi, hr]⟩

theorem reuse_spec {m : Memo} {k : Key} {b : Backing} (h : reuse m k = some b) :
    m k.name = some b ∧ b.opTy = k.opTy ∧ b.inTy = k.inTy := by
  cases hm : m k.name with
  | none => simp [reuse, hm] at h
  | some e =>
    simp only [reuse, hm] at h
    by_cases ht : e.opTy = k.opTy ∧ e.inTy = k.inTy
    · simp only [ht, and_self, ite_true, Option.some.injEq] at h
      subst h
      exact ⟨rfl, ht.1, ht.2⟩
    · simp [ht] at h

theorem register_existing {c c' : Catalog} {b : Backing} (h : register c b = some c') :
    ∀ d e, c d = some e → c' d = some e := by
  intro d e hd
  cases hb : c b.decl with
  | none =>
    simp only [register, hb] at h
    cases h
    by_cases hdb : d = b.decl
    · subst hdb
      rw [hb] at hd
      cases hd
    · simp [hdb, hd]
  | some e' =>
    simp only [register, hb] at h
    by_cases he : e' = b
    · simp only [he, ite_true, Option.some.injEq] at h
      subst h
      exact hd
    · simp [he] at h

theorem register_self {c c' : Catalog} {b : Backing} (h : register c b = some c') :
    c' b.decl = some b := by
  cases hb : c b.decl with
  | none =>
    simp only [register, hb] at h
    cases h
    simp
  | some e' =>
    simp only [register, hb] at h
    by_cases he : e' = b
    · simp only [he, ite_true, Option.some.injEq] at h
      subst h
      rw [hb, he]
    · simp [he] at h

theorem key_of_types {k : Key} {b : Backing} (ho : b.opTy = k.opTy) (hi : b.inTy = k.inTy) :
    (⟨k.name, b.opTy, b.inTy⟩ : Key) = k := by
  cases k
  simp_all

/-- A remembered backing is exactly what the full installation yields now. -/
theorem hit_is_full {s : Schema} {c : Catalog} {m : Memo} {k : Key} {b : Backing}
    (hinv : Inv s c m) (h : reuse m k = some b) :
    slowM s c k = ⟨(some b, c), s.cost + 1⟩ := by
  obtain ⟨hm, ho, hi⟩ := reuse_spec h
  obtain ⟨hs, hc⟩ := hinv k.name b hm
  rw [key_of_types ho hi] at hs
  have hr : register c b = some c := by
    unfold register
    rw [hc]
    simp
  simp [slowM, hs, hr]

theorem fast_equiv (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (hinv : Inv s c m) :
    (fastM probe s c m k).val.1 = (slowM s c k).val.1 ∧
      (fastM probe s c m k).val.2.1 = (slowM s c k).val.2 := by
  cases hr : reuse m k with
  | some b => simp [fastM, hr, hit_is_full hinv hr]
  | none =>
    simp only [fastM, hr]
    cases (slowM s c k).val.1 <;> simp

theorem fast_inv (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (hf : TypesFaithful s) (hinv : Inv s c m) :
    Inv s (fastM probe s c m k).val.2.1 (fastM probe s c m k).val.2.2 := by
  cases hr : reuse m k with
  | some b => simp only [fastM, hr]; exact hinv
  | none =>
    rcases slow_cases s c k with ⟨hv, _⟩ | ⟨b, c', hi, hreg, hs⟩
    · simp only [fastM, hr, hv]
      exact hinv
    · simp only [fastM, hr, hs]
      intro n e he
      unfold remember at he
      by_cases hn : n = k.name
      · subst hn
        cases hm : m k.name with
        | some e' =>
          simp only [hm, ite_true, Option.some.injEq] at he
          subst he
          obtain ⟨hs', hc⟩ := hinv k.name e' hm
          exact ⟨hs', register_existing hreg _ _ hc⟩
        | none =>
          simp only [hm, ite_true, Option.some.injEq] at he
          subst he
          obtain ⟨ho, hin⟩ := hf k b hi
          exact ⟨(key_of_types ho hin).symm ▸ hi, register_self hreg⟩
      · simp only [hn, ite_false] at he
        obtain ⟨hs', hc⟩ := hinv n e he
        exact ⟨hs', register_existing hreg _ _ hc⟩

theorem refusal_never_masked (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (hinv : Inv s c m) (hrefused : (slowM s c k).val.1 = none) :
    (fastM probe s c m k).val.1 = none := by
  rw [(fast_equiv probe s c m k hinv).1, hrefused]

theorem refusal_not_remembered (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (hrefused : (fastM probe s c m k).val.1 = none) :
    (fastM probe s c m k).val.2.2 = m := by
  revert hrefused
  cases hr : reuse m k with
  | some b => simp [fastM, hr]
  | none =>
    simp only [fastM, hr]
    cases (slowM s c k).val.1 <;> simp

/-- Every full-installation path pays the full installation cost. -/
theorem miss_cost (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (hr : reuse m k = none) : s.cost ≤ (fastM probe s c m k).steps := by
  rcases slow_cases s c k with ⟨hv, hle⟩ | ⟨b, c', _, _, hs⟩
  · simp only [fastM, hr, hv]
    omega
  · simp only [fastM, hr, hs]
    omega

theorem type_mismatch_takes_full_installation (probe : Nat) (s : Schema) (c : Catalog)
    (m : Memo) (k : Key) (b : Backing) (hm : m k.name = some b)
    (hty : ¬(b.opTy = k.opTy ∧ b.inTy = k.inTy)) :
    reuse m k = none ∧ s.cost ≤ (fastM probe s c m k).steps := by
  have hr : reuse m k = none := by
    simp [reuse, hm, hty]
  exact ⟨hr, miss_cost probe s c m k hr⟩

theorem fresh_instance_takes_full_installation (probe : Nat) (s : Schema) (c : Catalog)
    (k : Key) :
    (fastM probe s c (fun _ => none) k).val.1 = (slowM s c k).val.1 ∧
      s.cost ≤ (fastM probe s c (fun _ => none) k).steps :=
  ⟨(fast_equiv probe s c _ k (fun _ _ h => by cases h)).1, miss_cost probe s c _ k rfl⟩

theorem warm_hit_cost (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (b : Backing) (h : reuse m k = some b) :
    (fastM probe s c m k).steps = probe ∧ (fastM probe s c m k).val = (some b, c, m) := by
  simp [fastM, h]

/-- `n` sequential calls for the same request. -/
def repeatM (probe : Nat) (s : Schema) : Nat → Catalog → Memo → Key → TimeM (Catalog × Memo)
  | 0, c, m, _ => ⟨(c, m), 0⟩
  | n + 1, c, m, k =>
    let r := fastM probe s c m k
    let t := repeatM probe s n r.val.2.1 r.val.2.2 k
    ⟨t.val, r.steps + t.steps⟩

theorem warm_repeat_cost (probe : Nat) (s : Schema) (k : Key) (b : Backing) :
    ∀ n c m, reuse m k = some b → (repeatM probe s n c m k).steps = n * probe := by
  intro n
  induction n with
  | zero => intro c m _; simp [repeatM]
  | succ n ih =>
    intro c m h
    have hw := warm_hit_cost probe s c m k b h
    simp only [repeatM, hw.1, hw.2]
    rw [ih c m h, Nat.succ_mul]
    omega

theorem first_then_warm (probe : Nat) (s : Schema) (c : Catalog) (m : Memo) (k : Key)
    (b : Backing) (hfresh : m k.name = none) (hf : TypesFaithful s)
    (hok : (fastM probe s c m k).val.1 = some b) :
    reuse (fastM probe s c m k).val.2.2 k = some b := by
  have hr : reuse m k = none := by
    unfold reuse
    rw [hfresh]
  revert hok
  rcases slow_cases s c k with ⟨hv, _⟩ | ⟨b', c', hi, _, hs⟩
  · simp [fastM, hr, hv]
  · simp only [fastM, hr, hs]
    intro hok
    cases hok
    obtain ⟨ho, hin⟩ := hf k _ hi
    simp [reuse, remember, hfresh, ho, hin]

/-! ### Decided vector: the Rust court replays this trace. -/

def genuine : Key := ⟨0, 1, 2⟩
def impostor : Key := ⟨0, 9, 2⟩

/-- The genuine operation installs; the same-name impostor type resolves to a
backing the catalogue refuses (`OperationMeaningChanged`). -/
def vectorSchema : Schema where
  install k :=
    if k = genuine then some ⟨0, 1, 2, 7⟩
    else if k = impostor then some ⟨0, 9, 2, 8⟩
    else none
  cost := 100

def vectorTrace : List Key := [genuine, genuine, impostor, impostor, genuine]

def runTrace (probe : Nat) (s : Schema) :
    List Key → Catalog → Memo → List (Option Backing) × Nat
  | [], _, _ => ([], 0)
  | k :: ks, c, m =>
    let r := fastM probe s c m k
    let t := runTrace probe s ks r.val.2.1 r.val.2.2
    (r.val.1 :: t.1, r.steps + t.2)

def vectorRun : List (Option Backing) × Nat :=
  runTrace 1 vectorSchema vectorTrace (fun _ => none) (fun _ => none)

theorem vector_outcomes :
    vectorRun.1 = [some ⟨0, 1, 2, 7⟩, some ⟨0, 1, 2, 7⟩, none, none, some ⟨0, 1, 2, 7⟩] := by
  decide

/-- One cold installation (103), two refused impostor installations (102 each)
and two warm probes (1 each). -/
theorem vector_steps : vectorRun.2 = 309 := by decide

/-! ## Built-in resource policy registry -/

structure Registry where
  digest : Nat
  deriving DecidableEq, Repr

def builtInM (freeze : Registry) (freezeCost : Nat) :
    Option Registry → TimeM (Registry × Option Registry)
  | none => ⟨(freeze, some freeze), freezeCost⟩
  | some r => ⟨(r, some r), 1⟩

def CellInv (freeze : Registry) (cell : Option Registry) : Prop :=
  cell = none ∨ cell = some freeze

theorem builtIn_equiv (freeze : Registry) (cost : Nat) (cell : Option Registry)
    (h : CellInv freeze cell) : (builtInM freeze cost cell).val.1 = freeze := by
  rcases h with h | h <;> subst h <;> rfl

theorem builtIn_inv (freeze : Registry) (cost : Nat) (cell : Option Registry)
    (h : CellInv freeze cell) : CellInv freeze (builtInM freeze cost cell).val.2 := by
  rcases h with h | h <;> subst h <;> exact Or.inr rfl

theorem builtIn_warm_cost (freeze : Registry) (cost : Nat) :
    (builtInM freeze cost (some freeze)).steps = 1 := rfl

end InstalledOperationReuse
