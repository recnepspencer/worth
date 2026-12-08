-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/ledger.rs:217-235 sha256:f52afa1592d769c8eafe0e4258e554c002f7dcbb559bbb100018eab3a227239c
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/ledger/checkpoint.rs:53-82 sha256:7472b5e5d233551648b6a6e2b19cc2ad054255e1ec245be820623d79cc21e682
import Std

namespace ForkCheckpoint

inductive Phase
  | declared | published | retiring | retired
  deriving DecidableEq

structure ForkRow where
  phase : Phase
  children : Nat
  clock : Nat
  candidate : Option Nat

-- Retired parents are needed while they still have a child. The terminal
-- retired leaf is the only state the catalog drops.
def retained (row : ForkRow) : Bool :=
  row.phase != .retired || row.children != 0

def compact (rows : Nat → Option ForkRow) : Nat → Option ForkRow :=
  fun fork => (rows fork).filter retained

def visible (row : Option ForkRow) : Option ForkRow :=
  row.filter (fun row => row.phase == .published)

theorem published_after_compaction (rows : Nat → Option ForkRow) (fork : Nat) :
    visible (compact rows fork) = visible (rows fork) := by
  unfold compact visible
  cases rows fork with
  | none => rfl
  | some row =>
    cases row.phase <;> simp [retained, Option.filter] <;>
      split <;> simp_all

def install (rows : Nat → Option ForkRow) (fork : Nat) (row : ForkRow) :=
  fun atFork => if atFork = fork then some row else rows atFork

-- A journal successor rewrites its designated row under the owner lock.
-- Compacting that fold may change the stored row set, but it cannot change
-- the outcome of applying the same recorded successor to a selected cut.
theorem fold_successor_from_compacted_cut
    (rows : Nat → Option ForkRow) (fork : Nat) (row : ForkRow) :
    compact (install (compact rows) fork row) = compact (install rows fork row) := by
  funext atFork
  unfold compact install
  split
  · rfl
  change ((rows atFork).filter retained).filter retained = (rows atFork).filter retained
  cases rows atFork with
  | none => rfl
  | some current =>
    cases h : retained current <;> simp [Option.filter, h]

theorem terminal_leaf_is_released (row : ForkRow)
    (terminal : row.phase = .retired) (leaf : row.children = 0) :
    (some row).filter retained = none := by
  simp [Option.filter, retained, terminal, leaf]

theorem retired_parent_is_kept (row : ForkRow)
    (children : row.children ≠ 0) :
    (some row).filter retained = some row := by
  simp [Option.filter, retained, children]

end ForkCheckpoint
