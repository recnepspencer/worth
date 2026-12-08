/-
An installed schema record confirms each operation meaning once.

Mirrors
  workspaces/worth-query/crates/worth-query-installation/src/
    application_operation/installed/meaning_reuse.rs
        `confirms`, `remember`                         -> `confirms`, `remember`
        `meaning_matches_in`                           -> `fastM`
        (the unchanged recompile-and-compare)          -> `slowM`
    installed_index/application_schema/validation/operation.rs
        `validate_application_operation`'s meaning step -> `fastM`
    installed_index/application_schema_record.rs
        a new record starts with an empty memo          -> `fresh`

Cold candidates without an exact catalog slot validate operation meaning against the package
index (`validate_application_operation`), whose last step recompiles the
operation's whole contract from the record's declaration and compared it
with the operation's own (`meaning_matches`). A record's declaration and an
installed backing are both immutable, so that answer is a fixed function of
the pair: `Record.meaning`. The record remembers, per operation name, the one
backing it last confirmed; a hit requires that exact backing (the Rust
`Arc::ptr_eq`, sound because the record holds the `Arc`). Under `Inv` (every
remembered backing is confirmed by the record and sits under its own name):

  * `fast_equiv`: the memo answers exactly what the recompile answers;
  * `fast_inv`: the invariant survives every call;
  * `refusal_not_remembered`: a refusal never changes the memo;
  * `fresh_inv`, `fresh_takes_full_check`: a new record (a rebound index)
    starts empty, so confirmation never crosses records;
  * `one_backing_per_name`: confirming a backing evicts any other backing of
    the same name, so the memo holds at most one backing per operation name;
  * `warm_hit_cost`, `first_then_warm`: a hit costs one ordered-map probe,
    independent of the contract size `r.cost`, and after one confirmation
    every repeat of that backing is a hit;
  * `vector_outcomes`, `vector_confirms`, `vector_steps`: the decided trace
    the Rust court `confirmed_operation_meanings_reproduce_the_lean_model_vectors`
    replays.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/meaning_reuse.rs:33-79 sha256:c564150df496f198ee71ecb141ddabbdf2bae6f7faf57cb2c3e7ca5afa5255b9
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/retention.rs:108-122 sha256:93971e909f12388927e8bb3bd614f80f9aca0f9b7a2275d369c8fc76aab710e2
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/installed_index/application_schema/validation/operation.rs:9-69 sha256:8bc2a78f0de852134397b0b440ebdbce18314fd1aed68cdef9557cad35623770
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/installed_index/application_schema_record.rs:26-46 sha256:7e7957d7f4ecbcca545df4d84302390b7af34eb72614b2385355e6397c68eda5

namespace ConfirmedOperationMeanings

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- One installed backing: its `Arc` identity and its operation name. -/
structure Backing where
  id : Nat
  name : Nat
  deriving DecidableEq, Repr

/-- One schema record: the recompile-and-compare answer for each backing,
fixed by the record's immutable declaration, and its step cost. -/
structure Record where
  meaning : Backing → Bool
  cost : Nat

/-- The record's memo: at most one confirmed backing per operation name. -/
abbrev Memo := Nat → Option Backing

def fresh : Memo := fun _ => none

def confirms (m : Memo) (b : Backing) : Bool :=
  match m b.name with
  | some e => decide (e = b)
  | none => false

def remember (m : Memo) (b : Backing) : Memo :=
  fun n => if n = b.name then some b else m n

/-- `meaning_matches` without the memo. -/
def slowM (r : Record) (b : Backing) : TimeM Bool :=
  ⟨r.meaning b, r.cost⟩

/-- `meaning_matches_in`; `probe` is one ordered-map lookup. -/
def fastM (probe : Nat) (r : Record) (m : Memo) (b : Backing) : TimeM (Bool × Memo) :=
  if confirms m b then ⟨(true, m), probe⟩
  else if r.meaning b then ⟨(true, remember m b), probe + r.cost + probe⟩
  else ⟨(false, m), probe + r.cost⟩

def Inv (r : Record) (m : Memo) : Prop :=
  ∀ n b, m n = some b → r.meaning b = true ∧ b.name = n

theorem confirms_spec {m : Memo} {b : Backing} (h : confirms m b = true) :
    m b.name = some b := by
  unfold confirms at h
  cases hm : m b.name with
  | none => simp [hm] at h
  | some e =>
    simp only [hm, decide_eq_true_eq] at h
    rw [h]

theorem fast_equiv (probe : Nat) (r : Record) (m : Memo) (b : Backing) (hinv : Inv r m) :
    (fastM probe r m b).val.1 = (slowM r b).val := by
  unfold fastM slowM
  by_cases hc : confirms m b = true
  · simp only [hc, ite_true]
    exact ((hinv b.name b (confirms_spec hc)).1).symm
  · simp only [hc]
    cases hmb : r.meaning b <;> simp

theorem fast_inv (probe : Nat) (r : Record) (m : Memo) (b : Backing) (hinv : Inv r m) :
    Inv r (fastM probe r m b).val.2 := by
  unfold fastM
  by_cases hc : confirms m b = true
  · rw [ite_eq_left hc]
    exact hinv
  · rw [ite_eq_right hc]
    cases hmb : r.meaning b
    · simp only [Bool.false_eq_true, ite_false]
      exact hinv
    · simp only [ite_true]
      intro n e he
      simp only [remember] at he
      by_cases hn : n = b.name
      · rw [ite_eq_left hn] at he
        cases he
        exact ⟨hmb, hn.symm⟩
      · rw [ite_eq_right hn] at he
        exact hinv n e he

theorem refusal_not_remembered (probe : Nat) (r : Record) (m : Memo) (b : Backing)
    (hrefused : (fastM probe r m b).val.1 = false) :
    (fastM probe r m b).val.2 = m := by
  revert hrefused
  unfold fastM
  by_cases hc : confirms m b = true
  · simp [hc]
  · simp only [hc]
    cases r.meaning b <;> simp

theorem fresh_inv (r : Record) : Inv r fresh := by
  intro n b h
  simp [fresh] at h

theorem fresh_takes_full_check (probe : Nat) (r : Record) (b : Backing) :
    r.cost ≤ (fastM probe r fresh b).steps := by
  have hc : confirms fresh b = false := by simp [confirms, fresh]
  unfold fastM
  simp only [hc]
  cases r.meaning b <;> simp <;> omega

theorem one_backing_per_name (m : Memo) (b b' : Backing) (hname : b'.name = b.name)
    (hother : b' ≠ b) : confirms (remember m b) b' = false := by
  simp [confirms, remember, hname, Ne.symm hother]

theorem warm_hit_cost (probe : Nat) (r : Record) (m : Memo) (b : Backing)
    (h : confirms m b = true) : (fastM probe r m b).steps = probe := by
  simp [fastM, h]

theorem first_then_warm (probe : Nat) (r : Record) (m : Memo) (b : Backing)
    (hok : (fastM probe r m b).val.1 = true) :
    confirms (fastM probe r m b).val.2 b = true := by
  revert hok
  unfold fastM
  by_cases hc : confirms m b = true
  · simp [hc]
  · simp only [hc]
    cases hmb : r.meaning b
    · simp
    · simp [confirms, remember]

/-- The Rust court's records: its own declaration confirms the genuine
operation's backings; a declaration without the operation confirms none. -/
def own : Record := ⟨fun b => decide (b.name = 0), 100⟩
def undeclared : Record := ⟨fun _ => false, 100⟩
def first : Backing := ⟨1, 0⟩
def rebound : Backing := ⟨2, 0⟩

/-- (record, backing) steps; the records keep separate memos. -/
def run (probe : Nat) : List (Bool × Bool × Nat) :=
  let s1 := fastM probe own fresh first
  let s2 := fastM probe own s1.val.2 first
  let u1 := fastM probe undeclared fresh first
  let u2 := fastM probe undeclared u1.val.2 first
  let s3 := fastM probe own s2.val.2 rebound
  let s4 := fastM probe own s3.val.2 first
  [ (s1.val.1, confirms s1.val.2 first, s1.steps),
    (s2.val.1, confirms s2.val.2 first, s2.steps),
    (u1.val.1, confirms u1.val.2 first, u1.steps),
    (u2.val.1, confirms u2.val.2 first, u2.steps),
    (s3.val.1, confirms s3.val.2 rebound, s3.steps),
    (s4.val.1, confirms s4.val.2 first, s4.steps) ]

theorem vector_outcomes : (run 1).map (·.1) = [true, true, false, false, true, true] := by
  decide

theorem vector_confirms :
    (run 1).map (·.2.1) = [true, true, false, false, true, true] := by
  decide

/-- A full check pays the record's cost; a hit pays one probe. -/
theorem vector_steps : (run 1).map (·.2.2) = [102, 1, 101, 101, 102, 102] := by
  decide

/-- After the rebound backing, the first backing has lost the name's slot. -/
theorem vector_eviction :
    confirms (fastM 1 own (fastM 1 own (fastM 1 own fresh first).val.2 first).val.2
      rebound).val.2 first = false := by
  decide

def catalogAdmission (catalog : Array (Option Backing)) (slot : Nat) (backing : Backing) : Bool :=
  decide (catalog[slot]?.join = some backing)

theorem exact_slot_entails_meaning (record : Record) (catalog : Array (Option Backing))
    (owned : ∀ (slot : Nat) (backing : Backing),
      catalog[slot]?.join = some backing → record.meaning backing = true)
    (slot : Nat) (backing : Backing)
    (hit : catalogAdmission catalog slot backing = true) : record.meaning backing = true := by
  exact owned slot backing (of_decide_eq_true hit)

end ConfirmedOperationMeanings
