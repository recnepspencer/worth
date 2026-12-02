/-!
# Step-counted computations (`TimeM`)

`TimeM α` pairs a computed value with the exact number of abstract work units
spent computing it. Incremental posting-list delta maintenance, block-max
pruned top-k search, and cold reopen from persisted sealed roots use `TimeM`
to prove explicit abstract work bounds.
-/
namespace ManagedMultikeyIndex

/-- A value together with the number of abstract work steps spent computing it. -/
structure TimeM (α : Type) where
  val : α
  steps : Nat

namespace TimeM

/-- Zero-step pure value. -/
def pure {α : Type} (a : α) : TimeM α := ⟨a, 0⟩

/-- Sequential composition summing the steps of both halves. -/
def bind {α β : Type} (m : TimeM α) (f : α → TimeM β) : TimeM β :=
  ⟨(f m.val).val, m.steps + (f m.val).steps⟩

/-- One unit step producing `a`. -/
def tick {α : Type} (a : α) : TimeM α := ⟨a, 1⟩

@[simp] theorem pure_val {α : Type} (a : α) : (pure a).val = a := rfl
@[simp] theorem pure_steps {α : Type} (a : α) : (pure a).steps = 0 := rfl

@[simp] theorem bind_val {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).val = (f m.val).val := rfl

@[simp] theorem bind_steps {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).steps = m.steps + (f m.val).steps := rfl

@[simp] theorem tick_val {α : Type} (a : α) : (tick a).val = a := rfl
@[simp] theorem tick_steps {α : Type} (a : α) : (tick a).steps = 1 := rfl

end TimeM

/-- Left fold ticking once per visited element. -/
def foldlStep {σ α : Type} (f : σ → α → σ) : σ → List α → TimeM σ
  | s, [] => TimeM.pure s
  | s, a :: as => TimeM.bind (TimeM.tick (f s a)) (fun s' => foldlStep f s' as)

/-- Monadic left fold accumulating steps of a step-counted body. -/
def foldlStepM {σ α : Type} (f : σ → α → TimeM σ) : σ → List α → TimeM σ
  | s, [] => TimeM.pure s
  | s, a :: as => TimeM.bind (f s a) (fun s' => foldlStepM f s' as)

@[simp] theorem foldlStep_val {σ α : Type} (f : σ → α → σ) :
    ∀ (s : σ) (l : List α), (foldlStep f s l).val = l.foldl f s
  | _, [] => rfl
  | s, a :: as => by simp [foldlStep, foldlStep_val f (f s a) as]

@[simp] theorem foldlStep_steps {σ α : Type} (f : σ → α → σ) :
    ∀ (s : σ) (l : List α), (foldlStep f s l).steps = l.length
  | _, [] => rfl
  | s, a :: as => by simp [foldlStep, foldlStep_steps f (f s a) as]; omega

@[simp] theorem foldlStepM_val {σ α : Type} (f : σ → α → TimeM σ) :
    ∀ (s : σ) (l : List α), (foldlStepM f s l).val = l.foldl (fun acc x => (f acc x).val) s
  | _, [] => rfl
  | s, a :: as => by simp [foldlStepM, foldlStepM_val f (f s a).val as]

end ManagedMultikeyIndex
