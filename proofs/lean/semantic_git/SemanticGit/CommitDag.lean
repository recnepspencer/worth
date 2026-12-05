/-!
# Commit history as a graph of parents

proof-mirror: crates/worth-runtime-world-history-dag/src/dag/mod.rs:40-46 sha256:fe6e6fced98456b31abb068e0ec79eae231d4b46abb92d3b10580a1b14284533
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/mod.rs:62-64 sha256:65fb05218822c44cc1bea19b9502899f94ce16bcbe0151b97541ed46c3e7667a

Models `RetainedCommit` and `RetainedHistory`
(`crates/worth-runtime-world-history-dag/src/dag/mod.rs`). `History` is every commit
that ever existed; `read` answers only for the commits a caller still retains.
-/
namespace SemanticGit.CommitDag

/-- Rust `RetainedCommit`. -/
structure Commit where
  generation : Nat
  mainline : Option Nat
  source : Option Nat
deriving DecidableEq, Repr

abbrev History := Nat → Option Commit

/-- Rust `RetainedHistory::read`. -/
def read (h : History) (retained : Nat → Bool) (c : Nat) : Option Commit :=
  if retained c then h c else none

def gen (h : History) (c : Nat) : Nat := ((h c).map Commit.generation).getD 0

def Parent (h : History) (c p : Nat) : Prop :=
  ∃ r, h c = some r ∧ (r.mainline = some p ∨ r.source = some p)

/-- What a topological generation means. -/
def Topological (h : History) : Prop := ∀ c p, Parent h c p → gen h p < gen h c

inductive Reaches (h : History) : Nat → Nat → Prop where
  | refl (c : Nat) : Reaches h c c
  | step {c p a : Nat} : Parent h c p → Reaches h p a → Reaches h c a

def Common (h : History) (t s c : Nat) : Prop := Reaches h t c ∧ Reaches h s c

/-- `{ a ∈ Anc(t) ∩ Anc(s) | ∄ b ∈ Anc(t) ∩ Anc(s) with a ≺ b }`. -/
def MaximalCommon (h : History) (t s c : Nat) : Prop :=
  Common h t s c ∧ ∀ d, Common h t s d → Reaches h d c → d = c

variable {h : History}

theorem Reaches.trans {a b c : Nat} (ab : Reaches h a b) (bc : Reaches h b c) :
    Reaches h a c := by
  induction ab with
  | refl => exact bc
  | step parent _ ih => exact .step parent (ih bc)

theorem Reaches.older (topo : Topological h) {c a : Nat} (reach : Reaches h c a) :
    c = a ∨ gen h a < gen h c := by
  induction reach with
  | refl => exact .inl rfl
  | step parent _ ih =>
    have below := topo _ _ parent
    rcases ih with rfl | older
    · exact .inr below
    · exact .inr (Nat.lt_trans older below)

theorem Reaches.parent {c p : Nat} (parent : Parent h c p) : Reaches h c p :=
  .step parent (.refl p)

theorem read_some {retained : Nat → Bool} {c : Nat} {r : Commit}
    (found : read h retained c = some r) : retained c = true ∧ h c = some r := by
  unfold read at found
  split at found
  · exact ⟨by assumption, found⟩
  · cases found

theorem read_gen {retained : Nat → Bool} {c : Nat} {r : Commit}
    (found : read h retained c = some r) : r.generation = gen h c := by
  simp [gen, (read_some found).2]

end SemanticGit.CommitDag
