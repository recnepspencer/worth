/-!
# Step-counted computations (`TimeM`)

`TimeM α` pairs a computed value with an explicit natural-number step count.
Each modelled primitive operation ticks via `TimeM.tick` or `TimeM.tickN`, so
theorems about `.steps` bound the algorithmic work of the warm point-read fast
path directly (independent of total row count `N` and checkpoint depth `C`).

Step-count infrastructure only; `Model`, `InvalidationSoundness`, and
`StepBound` model and prove the Issue #693 warm point-read contract.
-/
namespace WarmPointRead

/-- A value paired with the exact number of abstract unit steps spent computing it. -/
structure TimeM (α : Type) where
  val : α
  steps : Nat
  deriving DecidableEq, Repr

namespace TimeM

/-- Zero-step lift of an already-materialized value. -/
def pure {α : Type} (a : α) : TimeM α := ⟨a, 0⟩

/-- Sequential composition: sums the steps of both stages. -/
def bind {α β : Type} (m : TimeM α) (f : α → TimeM β) : TimeM β :=
  ⟨(f m.val).val, m.steps + (f m.val).steps⟩

/-- One unit step producing `a`. -/
def tick {α : Type} (a : α) : TimeM α := ⟨a, 1⟩

/-- `k` unit steps producing `a`. -/
def tickN {α : Type} (k : Nat) (a : α) : TimeM α := ⟨a, k⟩

@[simp] theorem pure_val {α : Type} (a : α) : (pure a).val = a := rfl
@[simp] theorem pure_steps {α : Type} (a : α) : (pure a).steps = 0 := rfl

@[simp] theorem bind_val {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).val = (f m.val).val := rfl

@[simp] theorem bind_steps {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).steps = m.steps + (f m.val).steps := rfl

@[simp] theorem tick_val {α : Type} (a : α) : (tick a).val = a := rfl
@[simp] theorem tick_steps {α : Type} (a : α) : (tick a).steps = 1 := rfl

@[simp] theorem tickN_val {α : Type} (k : Nat) (a : α) : (tickN k a).val = a := rfl
@[simp] theorem tickN_steps {α : Type} (k : Nat) (a : α) : (tickN k a).steps = k := rfl

/-- Left identity monad law (value and step count). -/
theorem pure_bind {α β : Type} (a : α) (f : α → TimeM β) :
    bind (pure a) f = f a := by
  cases h : f a with
  | mk v s => simp [bind, pure, h]

/-- Right identity monad law (value and step count). -/
theorem bind_pure {α : Type} (m : TimeM α) :
    bind m pure = m := by
  cases m with
  | mk v s => simp [bind, pure]

/-- Associativity monad law (value and step count). -/
theorem bind_assoc {α β γ : Type} (m : TimeM α) (f : α → TimeM β) (g : β → TimeM γ) :
    bind (bind m f) g = bind m (fun x => bind (f x) g) := by
  simp [bind, Nat.add_assoc]

end TimeM

/-- A map over a list ticking once per element. -/
def mapStep {α β : Type} (f : α → β) : List α → TimeM (List β)
  | [] => TimeM.pure []
  | a :: as =>
    TimeM.bind (TimeM.tick (f a)) (fun b =>
      TimeM.bind (mapStep f as) (fun bs => TimeM.pure (b :: bs)))

@[simp] theorem mapStep_val {α β : Type} (f : α → β) :
    ∀ (l : List α), (mapStep f l).val = l.map f
  | [] => rfl
  | a :: as => by simp [mapStep, mapStep_val f as]

@[simp] theorem mapStep_steps {α β : Type} (f : α → β) :
    ∀ (l : List α), (mapStep f l).steps = l.length
  | [] => rfl
  | a :: as => by simp [mapStep, mapStep_steps f as]; omega

/-- A left fold ticking once per element. -/
def foldlStep {σ α : Type} (f : σ → α → σ) : σ → List α → TimeM σ
  | s, [] => TimeM.pure s
  | s, a :: as => TimeM.bind (TimeM.tick (f s a)) (fun s' => foldlStep f s' as)

@[simp] theorem foldlStep_val {σ α : Type} (f : σ → α → σ) :
    ∀ (s : σ) (l : List α), (foldlStep f s l).val = l.foldl f s
  | _, [] => rfl
  | s, a :: as => by simp [foldlStep, foldlStep_val f (f s a) as]

@[simp] theorem foldlStep_steps {σ α : Type} (f : σ → α → σ) :
    ∀ (s : σ) (l : List α), (foldlStep f s l).steps = l.length
  | _, [] => rfl
  | s, a :: as => by simp [foldlStep, foldlStep_steps f (f s a) as]; omega

end WarmPointRead
