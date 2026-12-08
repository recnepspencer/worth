-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:47-119 sha256:df0b12ae51e0f97483cea38276ae9d905e3868bbdcaf6138078f2ab19f33f299
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:317-326 sha256:6bb17000a70dff5e16b0785cdb0b5cbe3cfaca7d243f0b501ed22a8773e76ea3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay.rs:94-103 sha256:981a575257c1c14a8a905c101b682e181855e2851ad7802ad8e46e8f42311333
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay.rs:200-226 sha256:f2e0bf59a93ca43dd0a91d243582ca3e4f2816714467096ae5dab1f79bbd4899
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay.rs:234-285 sha256:7bcabf6c7378a9ed0a79a86f983518c42c8e6ecf5051518c59e2d591b103f554
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture.rs:147-172 sha256:a5e0d7063310fe49f2ebec4e7aa81f3c88d497d84af294723ec1d2bfb254cedf
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/checkpoint/selected_manifest_pins.rs:120-130 sha256:9f114a39db071dd183f5aaf6295833f7b6f168cc24d9e997241ce03bc17d6d33
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture/publication_cutover.rs:101-131 sha256:70ae22591f37af853525a1ef42801597b14ca4350f2f5c8966e35ff076a6c960
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/checkpoint/capture/execution.rs:27-60 sha256:86dd58dd732032f8e25bb9e8d74728923257d256d03f4ffaafef5143b49ca3cd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first.rs:140-215 sha256:fd46c0b0479df1b6abb3280467708ff8f333b41eb345a2045d0193a1a495e2f1
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:45-79 sha256:818b4ae1509ae756cc5a1890983eb630da6c2d42630cfb71ff4b1c0de6b65f1d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:116-167 sha256:9a30a9bed70938592439afa3bcde0df02513042eff6836a26a1ce3d5649488a9
/-
Fuzzy Store checkpoint admission: the committed WAL-first chain is pre-drained
before the install fence, so only the delta installed during the last
pre-drain is published while foreground commits are fenced.

Mirrors (worth-store `physical_runtime/`)
  record_serving/publication/director/committed_publication.rs
    `publish_committed_chain`, `publish_holding_serial`     -> `Action.otherTake/otherFinish/otherRestore`,
                                                              `predrainTake/predrainFinish/predrainFail`
    `fence_and_publish_committed_chain`                     -> `predrain*`, `fence`, `fencedTake/fencedFinish/fencedFail`
  durability/publication/current_root_owner/committed_overlay.rs
    `install_committed_root` waits out the fence             -> `Action.install`
    `take_committed_chain`, `restore_committed_chain`,
    `advance_durable_root`, `fence_committed_installs`,
    `CommittedInstallFence::drop`                            -> `take`, `restore`, `finish`, `fence`, `release`
  durability/checkpoint/capture.rs `admit` pre-drains, then
    fences and captures the root                            -> `predrain*`, `fence`, `fencedFinish` (`Pc.captured`)
  durability/checkpoint/capture/publication_cutover.rs
    `begin_binding_compaction` + `finish_capture_candidate`
    write the binding records                               -> `Action.compact`
  durability/checkpoint/capture/execution.rs drops the fence
    when `execute` returns                                  -> `Action.release`
  record_serving/publication/director/managed_mutation/wal_first.rs
    a binding is recorded completed only after install      -> `Action.complete`
  worth-store-application checkpoint/reclaim.rs
    `Slice::RepackCheckpoint`, and a repack slice's covering
    checkpoint in `prepare_slice`, run this same checkpoint
    without the Home journal writer: no step here reads it  -> `install_enabled_while_unfenced`

A commit installs into the committed chain (`chain`) once its WAL frame is
durable, and only then records its binding completed. Any publisher (the
background drainer, a commit at a backlog bound, or the checkpoint) holds the
single publication serial (`holder`), takes the whole chain, writes it and
advances the durable root, or restores it untouched when its WAL flush fails.
The checkpoint now runs `R` pre-drain publications with no fence (production:
`R = 1`, one `publish_committed_chain` in `admit`), then fences installs,
publishes what was installed meanwhile, captures the published root, writes
its binding records, and only then releases the fence. `admit` also carries
the selected blob manifest roster forward before fencing; that is a cache the
fenced derivation advances from, so it adds no step to this model.

  * `compacted_in_root`, `captured_root_published`: every binding a checkpoint
    compacts as completed names a commit inside the root it certifies, and that
    root is on media (Arch Law 23);
  * `no_installed_commit_lost`: every installed commit stays in the chain, a
    publication's taken chain, or the durable root, across failed and
    restored publications;
  * `predrain_runs_unfenced`, `install_enabled_while_unfenced`: pre-drain
    writeback never holds the fence, and a commit may install beside it (or
    beside any unfenced phase, writer or no writer);
  * `fenced_publication_after_mark`: the fenced publication writes only commits
    installed after the last pre-drain took its chain (the hold bound);
  * `fence_only_in_window`, `rounds_bounded`, `fence_follows_predrain`: the
    fence is held only from `fence` to `release`, after 1..`R` pre-drains;
  * mutants: `mutant_master_writes_backlog_fenced` (master fenced first and
    wrote the whole backlog under it), `mutant_early_release_*`,
    `mutant_no_fenced_publish_*`, `mutant_unfenced_install_*` each certify a
    completed binding outside the root.
-/

namespace UnfencedCheckpointPredrain

inductive Publisher
  | checkpoint
  | other
  deriving DecidableEq, Repr

inductive Pc
  | idle
  | predrain (round : Nat)
  | predrainTaken (round : Nat)
  | fenced
  | fencedTaken
  | captured (root : List Nat)
  | compacted (root records : List Nat)
  | certified (root records : List Nat)
  deriving DecidableEq, Repr

structure St where
  next : Nat
  chain : List Nat
  taken : List Nat
  holder : Option Publisher
  durable : List Nat
  completed : List Nat
  fenced : Bool
  pc : Pc
  mark : Nat
  deriving DecidableEq, Repr

def init : St := ⟨0, [], [], none, [], [], false, .idle, 0⟩

inductive Action
  | install
  | complete (n : Nat)
  | otherTake
  | otherFinish
  | otherRestore
  | start
  | predrainTake
  | predrainFinish
  | predrainFail
  | fence
  | fencedTake
  | fencedFinish
  | fencedFail
  | compact
  | release
  | finish
  deriving DecidableEq, Repr

/-- Production is `prod`; each flag off is a mutant. -/
structure Variant where
  /-- Pre-drain before fencing (master: fence first). -/
  predrain : Bool
  /-- Publish the chain under the fence before capture. -/
  fencedPublish : Bool
  /-- Release the fence only after compaction. -/
  releaseAfterCompact : Bool
  /-- Installs wait out the fence. -/
  fenceBlocksInstall : Bool

def prod : Variant := ⟨true, true, true, true⟩

def step (R : Nat) (v : Variant) : Action → St → Option St
  | .install, s =>
    if v.fenceBlocksInstall && s.fenced then none
    else some { s with chain := s.chain ++ [s.next], next := s.next + 1 }
  | .complete n, s =>
    if n ∈ s.chain ∨ n ∈ s.taken ∨ n ∈ s.durable then
      some { s with completed := n :: s.completed }
    else none
  | .otherTake, s =>
    if s.holder = none ∧ s.chain ≠ [] then
      some { s with taken := s.chain, chain := [], holder := some .other }
    else none
  | .otherFinish, s =>
    if s.holder = some .other then
      some { s with durable := s.durable ++ s.taken, taken := [], holder := none }
    else none
  | .otherRestore, s =>
    if s.holder = some .other then
      some { s with chain := s.taken ++ s.chain, taken := [], holder := none }
    else none
  | .start, s =>
    match s.pc with
    | .idle => some { s with pc := if v.predrain then .predrain 0 else .predrain 1 }
    | _ => none
  | .predrainTake, s =>
    match s.pc with
    | .predrain r =>
      if v.predrain ∧ r < R ∧ s.holder = none then
        some { s with taken := s.chain, chain := [], holder := some .checkpoint,
                      mark := s.next, pc := .predrainTaken r }
      else none
    | _ => none
  | .predrainFinish, s =>
    match s.pc with
    | .predrainTaken r =>
      some { s with durable := s.durable ++ s.taken, taken := [], holder := none,
                    pc := .predrain (r + 1) }
    | _ => none
  | .predrainFail, s =>
    match s.pc with
    | .predrainTaken _ =>
      some { s with chain := s.taken ++ s.chain, taken := [], holder := none, pc := .idle }
    | _ => none
  | .fence, s =>
    match s.pc with
    | .predrain r =>
      if 1 ≤ r ∧ s.fenced = false then some { s with fenced := true, pc := .fenced } else none
    | _ => none
  | .fencedTake, s =>
    match s.pc with
    | .fenced =>
      if !v.fencedPublish then
        some { s with pc := .captured s.durable }
      else if s.holder = none then
        some { s with taken := s.chain, chain := [], holder := some .checkpoint,
                      pc := .fencedTaken }
      else none
    | _ => none
  | .fencedFinish, s =>
    match s.pc with
    | .fencedTaken =>
      some { s with durable := s.durable ++ s.taken, taken := [], holder := none,
                    pc := .captured (s.durable ++ s.taken ++ s.chain) }
    | _ => none
  | .fencedFail, s =>
    match s.pc with
    | .fencedTaken =>
      some { s with chain := s.taken ++ s.chain, taken := [], holder := none,
                    fenced := false, pc := .idle }
    | _ => none
  | .compact, s =>
    match s.pc with
    | .captured root => some { s with pc := .compacted root s.completed }
    | _ => none
  | .release, s =>
    match s.pc with
    | .compacted root c => if v.releaseAfterCompact then
        some { s with fenced := false, pc := .certified root c } else none
    | .captured root => if v.releaseAfterCompact then none else
        some { s with fenced := false, pc := .captured root }
    | _ => none
  | .finish, s =>
    match s.pc with
    | .certified _ _ => some { s with pc := .idle }
    | .compacted root c => if v.releaseAfterCompact then none else
        some { s with pc := .certified root c }
    | _ => none

inductive Reachable (R : Nat) (v : Variant) : St → Prop
  | init : Reachable R v init
  | step {s s' : St} (a : Action) : Reachable R v s → step R v a s = some s' → Reachable R v s'

def run (R : Nat) (v : Variant) : List Action → St → Option St
  | [], s => some s
  | a :: rest, s => (step R v a s).bind (run R v rest)

/-! ## The production invariant -/

def Present (s : St) (n : Nat) : Prop := n ∈ s.chain ∨ n ∈ s.taken ∨ n ∈ s.durable

def PcInv (R : Nat) (s : St) : Prop :=
  match s.pc with
  | .idle => s.fenced = false ∧ s.holder ≠ some .checkpoint
  | .predrain r => r ≤ R ∧ s.fenced = false ∧ s.holder ≠ some .checkpoint ∧
      (1 ≤ r → ∀ n, n ∈ s.chain ∨ n ∈ s.taken → s.mark ≤ n)
  | .predrainTaken r => r < R ∧ s.fenced = false ∧ s.holder = some .checkpoint ∧
      ∀ n, n ∈ s.chain → s.mark ≤ n
  | .fenced => s.fenced = true ∧ s.holder ≠ some .checkpoint ∧
      ∀ n, n ∈ s.chain ∨ n ∈ s.taken → s.mark ≤ n
  | .fencedTaken => s.fenced = true ∧ s.holder = some .checkpoint ∧ s.chain = [] ∧
      ∀ n, n ∈ s.taken → s.mark ≤ n
  | .captured root => s.fenced = true ∧ s.holder = none ∧ s.chain = [] ∧ s.taken = [] ∧
      root = s.durable
  | .compacted root c => s.fenced = true ∧ s.holder = none ∧ s.chain = [] ∧
      s.taken = [] ∧ root = s.durable ∧ ∀ n, n ∈ c → n ∈ root
  | .certified root c => s.fenced = false ∧ s.holder ≠ some .checkpoint ∧
      (∀ n, n ∈ c → n ∈ root) ∧ ∀ n, n ∈ root → n ∈ s.durable

structure Inv (R : Nat) (s : St) : Prop where
  completedPresent : ∀ n, n ∈ s.completed → Present s n
  noneLost : ∀ n, n < s.next → Present s n
  presentBelow : ∀ n, Present s n → n < s.next
  markBelow : s.mark ≤ s.next
  idleEmpty : s.holder = none → s.taken = []
  pc : PcInv R s

theorem inv_init (R : Nat) : Inv R init := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> simp [init, Present, PcInv]

theorem inv_step (R : Nat) {s s' : St} (a : Action) (hs : Inv R s)
    (h : step R prod a s = some s') : Inv R s' := by
  obtain ⟨hc, hl, hb, hm, hi, hp⟩ := hs
  cases a <;> cases hpc : s.pc <;> simp [step, prod, hpc] at h <;>
    simp only [PcInv, hpc] at hp <;>
    (try split at h) <;> (try simp at h) <;> (try obtain ⟨_, rfl⟩ := h) <;> (try subst h) <;>
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> simp_all [Present, PcInv] <;> grind

theorem inv_reachable {R : Nat} {s : St} (h : Reachable R prod s) : Inv R s := by
  induction h with
  | init => exact inv_init R
  | step a _ hstep ih => exact inv_step R a ih hstep

/-! ## Safety: what the checkpoint certifies -/

/-- Every binding a checkpoint compacts as completed names a commit inside the
root it certifies. -/
theorem compacted_in_root {R : Nat} {s : St} {root c : List Nat} (h : Reachable R prod s)
    (hpc : s.pc = .compacted root c ∨ s.pc = .certified root c) : ∀ n, n ∈ c → n ∈ root := by
  have hp := (inv_reachable h).pc
  rcases hpc with hpc | hpc <;> simp only [PcInv, hpc] at hp <;> grind

/-- The certified root is the published root, on media. -/
theorem captured_root_published {R : Nat} {s : St} {root c : List Nat} (h : Reachable R prod s)
    (hpc : s.pc = .captured root ∨ s.pc = .compacted root c ∨ s.pc = .certified root c) :
    ∀ n, n ∈ root → n ∈ s.durable := by
  have hp := (inv_reachable h).pc
  rcases hpc with hpc | hpc | hpc <;> simp only [PcInv, hpc] at hp <;> grind

/-- No installed commit is lost, whichever publication failed or restored. -/
theorem no_installed_commit_lost {R : Nat} {s : St} (h : Reachable R prod s) :
    ∀ n, n < s.next → n ∈ s.chain ∨ n ∈ s.taken ∨ n ∈ s.durable :=
  (inv_reachable h).noneLost

/-! ## Liveness of foreground commits beside the checkpoint -/

/-- Pre-drain writeback never runs under the fence. -/
theorem predrain_runs_unfenced {R r : Nat} {s : St} (h : Reachable R prod s)
    (hpc : s.pc = .predrainTaken r) : s.fenced = false := by
  have hp := (inv_reachable h).pc
  simp only [PcInv, hpc] at hp
  exact hp.2.1

/-- A commit installs beside every unfenced phase. No step reads the Home
journal writer, so this holds for `Slice::RepackCheckpoint` run without it. -/
theorem install_enabled_while_unfenced {R : Nat} {s : St} (hf : s.fenced = false) :
    (step R prod .install s).isSome := by
  simp [step, prod, hf]

/-- The fence is held only between `fence` and `release`. -/
theorem fence_only_in_window {R : Nat} {s : St} (h : Reachable R prod s) (hf : s.fenced = true) :
    s.pc = .fenced ∨ s.pc = .fencedTaken ∨ (∃ root, s.pc = .captured root) ∨
      (∃ root c, s.pc = .compacted root c) := by
  have hp := (inv_reachable h).pc
  cases hpc : s.pc <;> simp only [PcInv, hpc] at hp <;> simp_all

/-- The hold bound: the fenced publication writes only commits installed after
the last pre-drain took its chain. -/
theorem fenced_publication_after_mark {R : Nat} {s : St} (h : Reachable R prod s)
    (hpc : s.pc = .fencedTaken) : ∀ n, n ∈ s.taken → s.mark ≤ n := by
  have hp := (inv_reachable h).pc
  simp only [PcInv, hpc] at hp
  exact hp.2.2.2

/-- At most `R` pre-drain publications precede the fence. -/
theorem rounds_bounded {R r : Nat} {s : St} (h : Reachable R prod s)
    (hpc : s.pc = .predrain r ∨ s.pc = .predrainTaken r) : r ≤ R := by
  have hp := (inv_reachable h).pc
  rcases hpc with hpc | hpc <;> simp only [PcInv, hpc] at hp <;> omega

/-- The fence follows at least one completed pre-drain publication. -/
theorem fence_follows_predrain {R : Nat} {s s' : St} (h : step R prod .fence s = some s') :
    ∃ r, s.pc = .predrain r ∧ 1 ≤ r := by
  cases hpc : s.pc <;> simp [step, hpc] at h
  rename_i r
  exact ⟨r, rfl, h.1.1⟩

/-! ## Vectors and mutants (concrete traces, kernel-evaluated) -/

/-- Two commits wait in the backlog when the checkpoint starts; a third
installs while the pre-drain writes them. -/
def backlogTrace : List Action :=
  [.install, .install, .start, .predrainTake, .install, .predrainFinish, .fence, .fencedTake]

/-- Production: the fenced publication writes only the commit installed during
the pre-drain; the two backlog commits were written unfenced. -/
theorem vector_fenced_publication_is_the_delta :
    (run 1 prod backlogTrace init).map (fun s => (s.taken, s.durable, s.fenced)) =
      some ([2], [0, 1], true) := by decide

/-- A commit installs while the pre-drain writes the backlog. -/
theorem vector_install_beside_predrain :
    ((run 1 prod [.install, .install, .start, .predrainTake] init).bind
      (step 1 prod .install)).isSome = true := by decide

def master : Variant := { prod with predrain := false }

/-- Master fenced first: the whole backlog is written under the fence, and an
install beside that writeback is refused (waits). -/
theorem mutant_master_writes_backlog_fenced :
    (run 1 master [.install, .install, .start, .fence, .fencedTake] init).map
        (fun s => (s.taken, s.fenced)) = some ([0, 1], true) ∧
      ((run 1 master [.install, .install, .start, .fence, .fencedTake] init).bind
        (step 1 master .install)) = none := by decide

/-- Compacts a completed binding outside the certified root. -/
def violates (s : St) : Bool :=
  match s.pc with
  | .compacted root c | .certified root c => c.any (fun n => !root.contains n)
  | _ => false

def earlyRelease : Variant := { prod with releaseAfterCompact := false }

theorem mutant_early_release_compacts_outside_root :
    (run 1 earlyRelease
      [.start, .predrainTake, .predrainFinish, .fence, .fencedTake, .fencedFinish, .release,
        .install, .complete 0, .compact] init).map violates = some true := by decide

def noFencedPublish : Variant := { prod with fencedPublish := false }

theorem mutant_no_fenced_publish_compacts_outside_root :
    (run 1 noFencedPublish
      [.start, .predrainTake, .install, .predrainFinish, .complete 0, .fence, .fencedTake,
        .compact] init).map violates = some true := by decide

def unfencedInstall : Variant := { prod with fenceBlocksInstall := false }

theorem mutant_unfenced_install_compacts_outside_root :
    (run 1 unfencedInstall
      [.start, .predrainTake, .predrainFinish, .fence, .fencedTake, .fencedFinish, .install,
        .complete 0, .compact] init).map violates = some true := by decide

/-- The production model refuses each mutant trace's violating step. -/
theorem prod_refuses_mutant_traces :
    run 1 prod [.start, .predrainTake, .predrainFinish, .fence, .fencedTake, .fencedFinish,
      .release] init = none ∧
    run 1 prod [.start, .predrainTake, .predrainFinish, .fence, .fencedTake, .fencedFinish,
      .install] init = none := by decide

end UnfencedCheckpointPredrain
