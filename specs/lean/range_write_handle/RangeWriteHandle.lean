/-
Cached range write handle beside the WAL append handle, and the executor's
memo of extent arenas on media.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/
    artifact_tree/range_write/handle_reuse.rs `range_slot`, `reuses_handle`,
                                     `write_exact_reusing_handle`,
                                     `write_open`                     -> `stepC` (`range`, `rangeFail`)
    artifact_tree/range_write.rs     `write_exact` (routes to the slot unless a fault
                                     schedule is installed), `position_write_target`
                                                                      -> `stepC`, `fits`
    artifact_tree/read_handle.rs     `ArtifactHandleCaches`: `take_range`, `restore_range`,
                                     `invalidate`, `invalidate_related`,
                                     `invalidate_for_range_write`, `seal` -> `admission`, `closeRelated`
    media_owner.rs                   `begin_artifact_range_write_mutation` -> `closeRelated`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/
    arena_presence.rs                `ExtentArenaPresence::exists`, `forget` -> `classify`, `forget`
    publication.rs                   `writes_existing_allocated_range`,
                                     `dispatch_publication_effect` (forget before removal)
                                                                      -> `classify`, `pstep` (`remove`)
    range_write.rs                   `dispatch_range_write` (forget after a denial)
                                                                      -> `pstep` (`write`)

Handles. The media model is `WalAppendHandle.lean`'s: a path is the list of
components of a coordination key, it names a file identity, and a remove or
rename of a path moves every name below it. The owner now keeps two slots of
the same kind: the append slot (WAL appends) and the range slot (range writes
into an existing artifact: `ExistingRange`, `AppendAtEof`, `ArenaRange`).
The uncached reference (`stepR`) opens the directory and the file on every
append and range write. The cached step (`stepC`) keeps the handle each kind
of write last completed with. A range write is admitted by
`begin_artifact_range_write_mutation`: it closes an append handle related to
its path (`invalidate_for_range_write`) and keeps the range slot for itself to
take. An append is admitted by `begin_artifact_append_mutation` and closes
nothing. A denied or indeterminate range write closes the handle it took. A
mutation that names paths closes the handles of either slot related to one of
them before its effect; a mutation admitted without paths, lost ownership and
close close both. The read cache closes on every write and is not modelled.

  * `stepC_inv`: both slots only ever hold the file their path names now;
  * `run_equiv`, `cold_run_equiv`: cached and uncached runs write the same
    bytes to the same file identities at the same offsets and leave the same
    filesystem;
  * `range_write_targets_current_file`: a range write lands in the file its
    path names at that step;
  * `mutation_sees_no_open_handle`, `related_mutation_empties_range_slot`,
    `unscoped_ops_empty_slots`: every effect reaches the filesystem with no
    handle of either slot open on a path related to one it names, so no stale
    handle is written and no open handle blocks a delete or rename;
  * `range_write_closes_related_append`, `range_write_keeps_unrelated_append`,
    `append_keeps_range_slot`: the two slots never block each other's writes
    and a range write leaves no append handle open on a related path;
  * `failed_range_write_closes_taken_handle`: a denied range write keeps
    nothing it took;
  * `warm_range_cost`, `warm_run_cost`, `cold_then_warm_cost`: a warm range
    write opens nothing; one cold range write then any number of warm arena
    range writes of the same artifact open it exactly once.

Arenas. The executor remembers the extent arenas it has seen on media
(`known`). An allocated extent write asks whether its arena exists: a
remembered arena answers yes without a probe; otherwise the probe answers and
a present arena is remembered. The executor forgets an arena before removing
it and after a range write into it is denied before its effect.

  * `pstep_inv`: while every arena removal goes through the executor, every
    remembered arena is on media;
  * `classify_equiv`: then the memo answers exactly as probing every time;
  * `remembered_arena_skips_probe`, `present_arena_remembered`: a probe runs
    at most once per arena between its removals;
  * `stale_write_lands_nowhere`, `stale_write_forgets`: an arena removed
    behind the executor's back is never written through the memo, and the
    denied write makes the next classification probe again.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/range_write/handle_reuse.rs:26-89 sha256:2d2f687b42e7f1a73a9e829506815ca445c6215e590bae2a4a5c765368faab2c
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/range_write.rs:180-191 sha256:fe74fd4d6073148c4dc68d874d3808202cb30d7b7ec978fe2dfee9452e1b5772
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/range_write.rs:242-263 sha256:3d3f80fd68be579c3c752def5a8d8d4b670b6b88c61b8ac214ba61f398622555
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/read_handle.rs:105-194 sha256:80592e97025aacd1da5d5d10bbdf1f245b39252343d0b4c50c0d24ea8f02c8f3
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner/artifact_reservations.rs:59-72 sha256:7c7c1bdf1f83618ae5d4fb27b86e3c94a23bcd45691613f301d8a0b562564844
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/arena_presence.rs:24-64 sha256:9137a09a7d1f5cc8b6ff2d798d0dd3d532a7294f81c008648d5df4f149bd302d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/publication.rs:108-110 sha256:d28ab83e209abbbae41309530b08cde78661eb5410f9f6adf2e3876b20fc32a8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/publication.rs:167-177 sha256:89bf2e7868555076848234ebab262fa2672a8c11d1757f88247b34764248b85d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/range_write.rs:133-139 sha256:6cb84a141ce9c516c04bf270dde3a54933b80eeac272dbbe81ad4cbe88d6b90a

namespace RangeWriteHandle

/-! ## Media -/

/-- The components of a coordination key below the artifact tree root. -/
abbrev Path := List Nat

/-- `isPrefix k q`: `k` is `q` or names a directory above it. -/
def isPrefix : Path → Path → Bool
  | [], _ => true
  | _ :: _, [] => false
  | a :: as, b :: bs => a == b && isPrefix as bs

/-- `keys_related`: one path is the other or names a directory above it. -/
def related (k q : Path) : Bool := isPrefix k q || isPrefix q k

theorem isPrefix_refl : ∀ p : Path, isPrefix p p = true
  | [] => rfl
  | a :: as => by simp [isPrefix, isPrefix_refl as]

theorem related_self (p : Path) : related p p = true := by simp [related, isPrefix_refl]

structure Fs where
  name : Path → Option Nat
  len : Nat → Nat

structure Cached where
  path : Path
  file : Nat
  deriving DecidableEq

/-- One write: file identity, offset, byte count. -/
abbrev Write := Nat × Nat × Nat

inductive Op where
  | append (path : Path) (offset bytes : Nat)
  /-- A range write into an existing artifact. `strict` (`ExistingRange`)
  requires the range inside the file; otherwise (`ArenaRange`) it may extend it. -/
  | range (path : Path) (offset bytes : Nat) (strict : Bool)
  /-- An indeterminate range write: `landed` bytes may extend the file. -/
  | rangeFail (path : Path) (landed : Nat)
  /-- Removes the file or directory `path` names, with every name below it. -/
  | remove (path : Path)
  /-- Moves the file or directory `src` names, with every name below it, over `dst`. -/
  | rename (src dst : Path)
  | truncate (path : Path) (keep : Nat)
  | create (path : Path) (file : Nat)
  /-- A mutation admitted without paths, with any effect. -/
  | unscoped (eff : Fs → Fs)
  | close

def setName (fs : Fs) (path : Path) (file : Option Nat) : Fs :=
  { fs with name := fun q => if q = path then file else fs.name q }

def setLen (fs : Fs) (file n : Nat) : Fs :=
  { fs with len := fun g => if g = file then n else fs.len g }

/-- Every name at or below `p` goes. -/
def removeTree (fs : Fs) (p : Path) : Fs :=
  { fs with name := fun q => if isPrefix p q then none else fs.name q }

/-- Names at or below `d` become those at or below `s`; those at or below `s` go. -/
def renameTree (fs : Fs) (s d : Path) : Fs :=
  { fs with name := fun q =>
    if isPrefix d q then fs.name (s ++ q.drop d.length)
    else if isPrefix s q then none
    else fs.name q }

/-- `landed` bytes of an indeterminate write may extend the file `p` names. -/
def grow (fs : Fs) (p : Path) (landed : Nat) : Fs :=
  match fs.name p with
  | some f => setLen fs f (fs.len f + landed)
  | none => fs

/-- The filesystem effect of every mutation. -/
def effect (fs : Fs) : Op → Fs
  | .remove p => removeTree fs p
  | .rename s d => renameTree fs s d
  | .truncate p k => match fs.name p with
    | some f => setLen fs f (min k (fs.len f))
    | none => fs
  | .create p f => setLen (setName fs p (some f)) f 0
  | .unscoped eff => eff fs
  | _ => fs

/-- The paths a mutation is admitted with; `none` closes whatever is cached. -/
def scope : Op → Option (List Path)
  | .remove p => some [p]
  | .rename s d => some [s, d]
  | .truncate p _ => some [p]
  | .create p _ => some [p]
  | _ => none

/-! ## Two slots -/

structure St where
  fs : Fs
  append : Option Cached
  range : Option Cached
  opens : Nat
  writes : List Write

/-- A cached handle survives a mutation's admission only when every path it
names is unrelated to it. -/
def keeps (slot : Option Cached) (op : Op) : Bool :=
  match slot, scope op with
  | some c, some ks => ks.all (fun k => !related k c.path)
  | _, _ => false

def survive (slot : Option Cached) (op : Op) : Option Cached :=
  if keeps slot op then slot else none

/-- `begin_artifact_mutation` / `begin_namespace_mutation` close the related
handles of both slots (`invalidate_related`), or both handles (`invalidate`). -/
def admission (s : St) (op : Op) : St :=
  { s with append := survive s.append op, range := survive s.range op }

def mutate (s : St) (op : Op) : St :=
  let s' := admission s op
  { s' with fs := effect s'.fs op }

/-- `invalidate_for_range_write`: the append handle closes when related to `p`. -/
def closeRelated (slot : Option Cached) (p : Path) : Option Cached :=
  match slot with
  | some c => if related p c.path then none else some c
  | none => none

/-- `take` + cold open: a hit opens nothing; a miss opens. -/
def lookup (slot : Option Cached) (fs : Fs) (opens : Nat) (p : Path) : Option Nat × Nat :=
  match slot with
  | some c => if c.path = p then (some c.file, opens) else (fs.name p, opens + 1)
  | none => (fs.name p, opens + 1)

/-- The handle left cached when `p`'s is taken and not returned. -/
def untaken (slot : Option Cached) (p : Path) : Option Cached :=
  match slot with
  | some c => if c.path = p then none else some c
  | none => none

/-- `accepts_file_length`. -/
def fits (strict : Bool) (len o b : Nat) : Bool := !strict || decide (o + b ≤ len)

/-- The range write's admission: related append handles close, the range slot stays. -/
def admitRange (s : St) (p : Path) : St := { s with append := closeRelated s.append p }

def stepC (s : St) : Op → St
  | .append p o b =>
    match lookup s.append s.fs s.opens p with
    | (some f, n) =>
      if s.fs.len f = o then
        { s with fs := setLen s.fs f (o + b), append := some ⟨p, f⟩, opens := n,
                 writes := s.writes ++ [(f, o, b)] }
      else { s with append := untaken s.append p, opens := n }
    | (none, n) => { s with append := untaken s.append p, opens := n }
  | .range p o b strict =>
    let a := admitRange s p
    match lookup a.range a.fs a.opens p with
    | (some f, n) =>
      if fits strict (a.fs.len f) o b then
        { a with fs := setLen a.fs f (max (a.fs.len f) (o + b)), range := some ⟨p, f⟩,
                 opens := n, writes := a.writes ++ [(f, o, b)] }
      else { a with range := untaken a.range p, opens := n }
    | (none, n) => { a with range := untaken a.range p, opens := n }
  | .rangeFail p k =>
    let a := admitRange s p
    { a with fs := grow a.fs p k, range := untaken a.range p,
             opens := (lookup a.range a.fs a.opens p).2 }
  | op => mutate s op

/-- Open per operation: the behaviour before the slots. -/
structure RSt where
  fs : Fs
  writes : List Write

def stepR (r : RSt) : Op → RSt
  | .append p o b =>
    match r.fs.name p with
    | some f =>
      if r.fs.len f = o then { fs := setLen r.fs f (o + b), writes := r.writes ++ [(f, o, b)] }
      else r
    | none => r
  | .range p o b strict =>
    match r.fs.name p with
    | some f =>
      if fits strict (r.fs.len f) o b then
        { fs := setLen r.fs f (max (r.fs.len f) (o + b)), writes := r.writes ++ [(f, o, b)] }
      else r
    | none => r
  | .rangeFail p k => { r with fs := grow r.fs p k }
  | op => { r with fs := effect r.fs op }

def runC (s : St) : List Op → St
  | [] => s
  | op :: ops => runC (stepC s op) ops

def runR (r : RSt) : List Op → RSt
  | [] => r
  | op :: ops => runR (stepR r op) ops

/-! ## Invariant -/

/-- A slot holds only the file its path names now. -/
def Holds (fs : Fs) (slot : Option Cached) : Prop :=
  ∀ c, slot = some c → fs.name c.path = some c.file

def Inv (s : St) : Prop := Holds s.fs s.append ∧ Holds s.fs s.range

theorem holds_none (fs : Fs) : Holds fs none := fun _ h => by simp at h

theorem holds_setLen (fs : Fs) (f n : Nat) (slot : Option Cached) (h : Holds fs slot) :
    Holds (setLen fs f n) slot := h

theorem grow_name (fs : Fs) (p : Path) (k : Nat) : (grow fs p k).name = fs.name := by
  unfold grow; cases fs.name p <;> rfl

theorem holds_grow (fs : Fs) (p : Path) (k : Nat) (slot : Option Cached) (h : Holds fs slot) :
    Holds (grow fs p k) slot := by
  intro c hc; rw [grow_name]; exact h c hc

theorem lookup_file (slot : Option Cached) (fs : Fs) (n : Nat) (p : Path) (h : Holds fs slot) :
    (lookup slot fs n p).1 = fs.name p := by
  unfold lookup
  cases hs : slot with
  | none => rfl
  | some c =>
    by_cases hp : c.path = p
    · simp only [hp, ↓reduceIte]; rw [← hp]; exact (h c hs).symm
    · simp [hp]

theorem untaken_sub (slot : Option Cached) (p : Path) (c : Cached) (h : untaken slot p = some c) :
    slot = some c := by
  unfold untaken at h
  cases hs : slot with
  | none => rw [hs] at h; simp at h
  | some d =>
    rw [hs] at h
    by_cases hp : d.path = p
    · simp [hp] at h
    · simpa [hp] using h

theorem holds_untaken (fs : Fs) (slot : Option Cached) (p : Path) (h : Holds fs slot) :
    Holds fs (untaken slot p) := fun c hc => h c (untaken_sub slot p c hc)

theorem closeRelated_sub (slot : Option Cached) (p : Path) (c : Cached)
    (h : closeRelated slot p = some c) : slot = some c ∧ related p c.path = false := by
  unfold closeRelated at h
  cases hs : slot with
  | none => rw [hs] at h; simp at h
  | some d =>
    rw [hs] at h
    by_cases hr : related p d.path
    · simp [hr] at h
    · simp only [hr, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
      subst h; exact ⟨rfl, by simpa using hr⟩

theorem holds_closeRelated (fs : Fs) (slot : Option Cached) (p : Path) (h : Holds fs slot) :
    Holds fs (closeRelated slot p) := fun c hc => h c (closeRelated_sub slot p c hc).1

/-- A mutation leaves the name of every path unrelated to all its paths unchanged. -/
theorem effect_frame (fs : Fs) (op : Op) (ks : List Path) (q : Path)
    (hs : scope op = some ks) (hq : ks.all (fun k => !related k q) = true) :
    (effect fs op).name q = fs.name q := by
  cases op with
  | remove p =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.not_eq_true', related,
      Bool.or_eq_false_iff] at hq
    simp [effect, removeTree, hq.1]
  | rename src dst =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true, Bool.not_eq_true',
      related, Bool.or_eq_false_iff] at hq
    simp [effect, renameTree, hq.1.1, hq.2.1]
  | truncate p k =>
    simp only [effect]
    cases fs.name p <;> rfl
  | create p f =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.not_eq_true'] at hq
    have hne : q ≠ p := by
      intro he; subst he; rw [related_self] at hq; exact absurd hq (by decide)
    simp [effect, setLen, setName, hne]
  | append _ _ _ | range _ _ _ _ | rangeFail _ _ | unscoped _ | close => simp [scope] at hs

/-- A handle open when an effect lands is unrelated to every path it names;
a mutation without paths lands with nothing open. -/
theorem survive_unrelated (slot : Option Cached) (op : Op) (c : Cached)
    (hc : survive slot op = some c) :
    ∃ ks, scope op = some ks ∧ ks.all (fun k => !related k c.path) = true := by
  unfold survive at hc
  by_cases hk : keeps slot op
  · simp only [hk, ↓reduceIte] at hc
    unfold keeps at hk
    rw [hc] at hk
    cases hsc : scope op with
    | none => rw [hsc] at hk; simp at hk
    | some ks => rw [hsc] at hk; exact ⟨ks, rfl, hk⟩
  · simp [hk] at hc

theorem survive_sub (slot : Option Cached) (op : Op) (c : Cached)
    (hc : survive slot op = some c) : slot = some c := by
  unfold survive at hc; split at hc
  · exact hc
  · simp at hc

theorem holds_survive (fs : Fs) (slot : Option Cached) (op : Op) (h : Holds fs slot) :
    Holds (effect fs op) (survive slot op) := by
  intro c hc
  obtain ⟨ks, hsc, hu⟩ := survive_unrelated slot op c hc
  rw [effect_frame fs op ks c.path hsc hu]
  exact h c (survive_sub slot op c hc)

theorem mutation_sees_no_open_handle (s : St) (op : Op) (c : Cached)
    (hc : (admission s op).append = some c ∨ (admission s op).range = some c) :
    ∃ ks, scope op = some ks ∧ ks.all (fun k => !related k c.path) = true := by
  rcases hc with hc | hc
  · exact survive_unrelated s.append op c hc
  · exact survive_unrelated s.range op c hc

theorem mutate_inv (s : St) (op : Op) (h : Inv s) : Inv (mutate s op) :=
  ⟨holds_survive s.fs s.append op h.1, holds_survive s.fs s.range op h.2⟩

theorem stepC_inv (s : St) (op : Op) (h : Inv s) : Inv (stepC s op) := by
  cases op with
  | append p o b =>
    have hl := lookup_file s.append s.fs s.opens p h.1
    simp only [stepC]
    revert hl
    cases lookup s.append s.fs s.opens p with
    | mk file n =>
      cases file with
      | none => intro _; exact ⟨holds_untaken _ _ p h.1, h.2⟩
      | some f =>
        intro hl
        by_cases ho : s.fs.len f = o
        · simp only [ho, ↓reduceIte]
          refine ⟨?_, holds_setLen _ _ _ _ h.2⟩
          intro c hc
          simp only [Option.some.injEq] at hc
          subst hc
          simpa [setLen] using hl.symm
        · simp only [ho, ↓reduceIte]; exact ⟨holds_untaken _ _ p h.1, h.2⟩
  | range p o b strict =>
    have ha : Inv (admitRange s p) := ⟨holds_closeRelated _ _ p h.1, h.2⟩
    have hl := lookup_file (admitRange s p).range (admitRange s p).fs (admitRange s p).opens p ha.2
    simp only [stepC]
    revert hl
    cases lookup (admitRange s p).range (admitRange s p).fs (admitRange s p).opens p with
    | mk file n =>
      cases file with
      | none => intro _; exact ⟨ha.1, holds_untaken _ _ p ha.2⟩
      | some f =>
        intro hl
        by_cases ho : fits strict ((admitRange s p).fs.len f) o b
        · simp only [ho, ↓reduceIte]
          refine ⟨holds_setLen _ _ _ _ ha.1, ?_⟩
          intro c hc
          simp only [Option.some.injEq] at hc
          subst hc
          simpa [setLen] using hl.symm
        · simp only [ho, Bool.false_eq_true, ↓reduceIte]
          exact ⟨ha.1, holds_untaken _ _ p ha.2⟩
  | rangeFail p k =>
    exact ⟨holds_grow _ p k _ (holds_closeRelated _ _ p h.1),
      holds_grow _ p k _ (holds_untaken _ _ p h.2)⟩
  | remove _ | rename _ _ | truncate _ _ | create _ _ | unscoped _ | close =>
    exact mutate_inv s _ h

/-! ## Equivalence with opening per write -/

theorem step_equiv (s : St) (op : Op) (h : Inv s) :
    (stepC s op).fs = (stepR ⟨s.fs, s.writes⟩ op).fs ∧
    (stepC s op).writes = (stepR ⟨s.fs, s.writes⟩ op).writes := by
  cases op with
  | append p o b =>
    have hl := lookup_file s.append s.fs s.opens p h.1
    simp only [stepC, stepR]
    revert hl
    cases lookup s.append s.fs s.opens p with
    | mk file n =>
      intro hl
      simp only at hl
      rw [← hl]
      cases file with
      | none => exact ⟨rfl, rfl⟩
      | some f => by_cases ho : s.fs.len f = o <;> simp [ho]
  | range p o b strict =>
    have hl := lookup_file s.range s.fs s.opens p h.2
    simp only [stepC, stepR, admitRange]
    revert hl
    cases lookup s.range s.fs s.opens p with
    | mk file n =>
      intro hl
      simp only at hl
      rw [← hl]
      cases file with
      | none => exact ⟨rfl, rfl⟩
      | some f => by_cases ho : fits strict (s.fs.len f) o b <;> simp [ho]
  | rangeFail p k => exact ⟨rfl, rfl⟩
  | remove _ | rename _ _ | truncate _ _ | create _ _ | unscoped _ | close =>
    exact ⟨rfl, rfl⟩

theorem run_equiv (ops : List Op) (s : St) (h : Inv s) :
    (runC s ops).fs = (runR ⟨s.fs, s.writes⟩ ops).fs ∧
    (runC s ops).writes = (runR ⟨s.fs, s.writes⟩ ops).writes := by
  induction ops generalizing s with
  | nil => exact ⟨rfl, rfl⟩
  | cons op ops ih =>
    have ⟨hf, hw⟩ := step_equiv s op h
    have := ih (stepC s op) (stepC_inv s op h)
    simp only [runC, runR]
    rw [hf, hw] at this
    exact this

/-- From empty slots (open, recovery, reopen) the runs agree. -/
theorem cold_run_equiv (ops : List Op) (fs : Fs) (n : Nat) (w : List Write) :
    (runC ⟨fs, none, none, n, w⟩ ops).fs = (runR ⟨fs, w⟩ ops).fs ∧
    (runC ⟨fs, none, none, n, w⟩ ops).writes = (runR ⟨fs, w⟩ ops).writes :=
  run_equiv ops _ ⟨holds_none fs, holds_none fs⟩

/-- A range write lands in the file its path names at that step. -/
theorem range_write_targets_current_file (s : St) (p : Path) (o b : Nat) (strict : Bool)
    (h : Inv s) (w : Write) (hw : (stepC s (.range p o b strict)).writes = s.writes ++ [w]) :
    s.fs.name p = some w.1 := by
  have hl := lookup_file s.range s.fs s.opens p h.2
  simp only [stepC, admitRange] at hw
  revert hw hl
  cases lookup s.range s.fs s.opens p with
  | mk file n =>
    cases file with
    | none => intro hw; simp at hw
    | some f =>
      intro hw hl
      by_cases ho : fits strict (s.fs.len f) o b
      · simp only [ho, ↓reduceIte, List.append_cancel_left_eq, List.cons.injEq, and_true] at hw
        subst hw; exact hl.symm
      · simp [ho] at hw

/-! ## Admission -/

/-- A mutation naming a path related to the cached range handle closes it first. -/
theorem related_mutation_empties_range_slot (s : St) (op : Op) (c : Cached) (ks : List Path)
    (k : Path) (hs : s.range = some c) (hsc : scope op = some ks) (hk : k ∈ ks)
    (hr : related k c.path = true) : (admission s op).range = none := by
  have hnk : keeps s.range op = false := by
    simp only [keeps, hs, hsc]
    cases hall : ks.all (fun k => !related k c.path) with
    | false => rfl
    | true =>
      have := List.all_eq_true.mp hall k hk
      simp [hr] at this
  simp [admission, survive, hnk]

/-- Mutations admitted without paths, lost ownership and close close both handles. -/
theorem unscoped_ops_empty_slots (s : St) (op : Op) (h : scope op = none) :
    (admission s op).append = none ∧ (admission s op).range = none := by
  have hk : ∀ slot : Option Cached, keeps slot op = false := by
    intro slot; unfold keeps; cases slot <;> simp [h]
  simp [admission, survive, hk]

/-- After a range write no append handle is open on a path related to it. -/
theorem range_write_closes_related_append (s : St) (p : Path) (o b : Nat) (strict : Bool)
    (c : Cached) (hc : (stepC s (.range p o b strict)).append = some c) :
    related p c.path = false := by
  have hk : (stepC s (.range p o b strict)).append = closeRelated s.append p := by
    simp only [stepC, admitRange]
    cases lookup s.range s.fs s.opens p with
    | mk file n =>
      cases file with
      | none => rfl
      | some f => by_cases ho : fits strict (s.fs.len f) o b <;> simp [ho]
  rw [hk] at hc
  exact (closeRelated_sub _ _ c hc).2

/-- A range write keeps an append handle of an unrelated path. -/
theorem range_write_keeps_unrelated_append (s : St) (p : Path) (o b : Nat) (strict : Bool)
    (c : Cached) (hs : s.append = some c) (hr : related p c.path = false) :
    (stepC s (.range p o b strict)).append = some c := by
  have hk : (stepC s (.range p o b strict)).append = closeRelated s.append p := by
    simp only [stepC, admitRange]
    cases lookup s.range s.fs s.opens p with
    | mk file n =>
      cases file with
      | none => rfl
      | some f => by_cases ho : fits strict (s.fs.len f) o b <;> simp [ho]
  rw [hk, hs]; simp [closeRelated, hr]

/-- An append never touches the range slot. -/
theorem append_keeps_range_slot (s : St) (p : Path) (o b : Nat) :
    (stepC s (.append p o b)).range = s.range := by
  simp only [stepC]
  cases lookup s.append s.fs s.opens p with
  | mk file n =>
    cases file with
    | none => rfl
    | some f => by_cases ho : s.fs.len f = o <;> simp [ho]

/-- A denied range write closes the handle it took and keeps any other. -/
theorem failed_range_write_closes_taken_handle (s : St) (p : Path) (o b : Nat) (strict : Bool)
    (h : (stepC s (.range p o b strict)).writes = s.writes) :
    (stepC s (.range p o b strict)).range = untaken s.range p := by
  simp only [stepC, admitRange] at h ⊢
  revert h
  cases lookup s.range s.fs s.opens p with
  | mk file n =>
    cases file with
    | none => intro _; rfl
    | some f =>
      by_cases ho : fits strict (s.fs.len f) o b
      · simp [ho]
      · simp [ho]

/-! ## Cost -/

/-- A warm range write opens nothing and keeps the handle. -/
theorem warm_range_cost (s : St) (p : Path) (f o b : Nat) (hs : s.range = some ⟨p, f⟩) :
    (stepC s (.range p o b false)).opens = s.opens ∧
      (stepC s (.range p o b false)).range = some ⟨p, f⟩ := by
  simp [stepC, admitRange, lookup, hs, fits]

/-- Sequential arena range writes of one artifact. -/
def seqRanges (p : Path) : List (Nat × Nat) → List Op
  | [] => []
  | (o, b) :: rest => .range p o b false :: seqRanges p rest

theorem warm_run_cost (xs : List (Nat × Nat)) (s : St) (p : Path) (f : Nat)
    (hs : s.range = some ⟨p, f⟩) :
    (runC s (seqRanges p xs)).opens = s.opens ∧ (runC s (seqRanges p xs)).range = some ⟨p, f⟩ := by
  induction xs generalizing s with
  | nil => exact ⟨rfl, hs⟩
  | cons x rest ih =>
    obtain ⟨o, b⟩ := x
    have ⟨hc, hr⟩ := warm_range_cost s p f o b hs
    have := ih (stepC s (.range p o b false)) hr
    simp only [seqRanges, runC]
    rw [this.1, hc]
    exact ⟨rfl, this.2⟩

/-- One cold range write, then any number of warm ones, open the artifact once. -/
theorem cold_then_warm_cost (xs : List (Nat × Nat)) (s : St) (p : Path) (f o b : Nat)
    (hn : s.fs.name p = some f) (hm : ∀ c, s.range = some c → c.path ≠ p) :
    (runC s (seqRanges p ((o, b) :: xs))).opens = s.opens + 1 := by
  have hl : lookup s.range s.fs s.opens p = (some f, s.opens + 1) := by
    unfold lookup
    cases hs : s.range with
    | none => simp [hn]
    | some c => simp [hm c hs, hn]
  have hr : (stepC s (.range p o b false)).range = some ⟨p, f⟩ ∧
      (stepC s (.range p o b false)).opens = s.opens + 1 := by
    simp [stepC, admitRange, hl, fits]
  simp only [seqRanges, runC]
  rw [(warm_run_cost xs _ p f hr.1).1, hr.2]

/-! ## Arenas on media -/

structure Pres where
  /-- Whether arena `a`'s file is on media. -/
  present : Nat → Bool
  /-- `ExtentArenaPresence::present`. -/
  known : List Nat
  probes : Nat
  /-- Arenas written through an existing-range write. -/
  landed : List Nat

inductive POp where
  /-- The executor creates arena `a` with its first extent. -/
  | create (a : Nat)
  /-- The executor removes arena `a` (`RemoveArtifact`). -/
  | remove (a : Nat)
  /-- An extent write into arena `a`; `allocated` when an allocation admits it. -/
  | write (a : Nat) (allocated : Bool)
  /-- A removal that does not go through the executor. -/
  | external (a : Nat)

def forget (s : Pres) (a : Nat) : Pres := { s with known := s.known.filter (· != a) }

/-- `writes_existing_allocated_range`: an existing-range write, and the probe's cost. -/
def classify (s : Pres) (a : Nat) (allocated : Bool) : Bool × Pres :=
  if !allocated then (false, s)
  else if a ∈ s.known then (true, s)
  else if s.present a then (true, { s with probes := s.probes + 1, known := a :: s.known })
  else (false, { s with probes := s.probes + 1 })

def setPresent (s : Pres) (a : Nat) (v : Bool) : Pres :=
  { s with present := fun b => if b = a then v else s.present b }

/-- An existing-range write lands when its arena is on media, otherwise it is
denied before its effect and forgets the arena; any other write creates it. -/
def pstep (s : Pres) : POp → Pres
  | .create a => setPresent s a true
  | .remove a => setPresent (forget s a) a false
  | .write a allocated =>
    let (existing, t) := classify s a allocated
    if existing then
      if t.present a then { t with landed := t.landed ++ [a] } else forget t a
    else setPresent t a true
  | .external a => setPresent s a false

/-- Every remembered arena is on media. -/
def PInv (s : Pres) : Prop := ∀ a ∈ s.known, s.present a = true

theorem forget_inv (s : Pres) (a : Nat) (h : PInv s) : PInv (forget s a) := by
  intro b hb
  simp only [forget, List.mem_filter] at hb
  exact h b hb.1

theorem setPresent_true_inv (s : Pres) (a : Nat) (h : PInv s) : PInv (setPresent s a true) := by
  intro b hb
  simp only [setPresent]
  by_cases hab : b = a
  · simp [hab]
  · simp [hab]; exact h b hb

theorem classify_inv (s : Pres) (a : Nat) (allocated : Bool) (h : PInv s) :
    PInv (classify s a allocated).2 := by
  unfold classify
  by_cases hal : allocated
  · by_cases hk : a ∈ s.known
    · simp [hal, hk]; exact h
    · by_cases hp : s.present a
      · simp only [hal, Bool.not_true, Bool.false_eq_true, ↓reduceIte, hk, hp]
        intro b hb
        simp only [List.mem_cons] at hb
        rcases hb with hb | hb
        · subst hb; exact hp
        · exact h b hb
      · simp [hal, hk, hp]; exact h
  · simp [hal]; exact h

/-- While every arena removal goes through the executor, the memo stays sound. -/
theorem pstep_inv (s : Pres) (op : POp) (hop : ∀ a, op ≠ .external a) (h : PInv s) :
    PInv (pstep s op) := by
  cases op with
  | create a => exact setPresent_true_inv s a h
  | remove a =>
    intro b hb
    simp only [pstep, setPresent, forget, List.mem_filter, bne_iff_ne, ne_eq] at hb ⊢
    simp only [hb.2, ↓reduceIte]
    exact h b hb.1
  | write a allocated =>
    have hc := classify_inv s a allocated h
    simp only [pstep]
    cases hcl : classify s a allocated with
    | mk existing t =>
      rw [hcl] at hc
      simp only
      by_cases he : existing
      · by_cases hp : t.present a
        · simp only [he, hp, ↓reduceIte]; exact hc
        · simp only [he, hp, Bool.false_eq_true, ↓reduceIte]; exact forget_inv t a hc
      · simp only [he, Bool.false_eq_true, ↓reduceIte]; exact setPresent_true_inv t a hc
  | external a => exact absurd rfl (hop a)

/-- With the memo sound, it answers exactly as probing every time. -/
theorem classify_equiv (s : Pres) (a : Nat) (allocated : Bool) (h : PInv s) :
    (classify s a allocated).1 = (allocated && s.present a) := by
  unfold classify
  by_cases hal : allocated
  · by_cases hk : a ∈ s.known
    · simp [hal, hk, h a hk]
    · by_cases hp : s.present a <;> simp [hal, hk, hp]
  · simp [hal]

/-- A remembered arena is answered without a probe. -/
theorem remembered_arena_skips_probe (s : Pres) (a : Nat) (allocated : Bool) (hk : a ∈ s.known) :
    (classify s a allocated).2.probes = s.probes := by
  unfold classify
  by_cases hal : allocated <;> simp [hal, hk]

/-- An allocated write into an arena on media leaves it remembered, so later
writes into that arena probe nothing until it is removed. -/
theorem present_arena_remembered (s : Pres) (a : Nat) (hp : s.present a = true) :
    a ∈ (classify s a true).2.known := by
  unfold classify
  by_cases hk : a ∈ s.known
  · simp [hk]
  · simp [hk, hp]

/-- An arena removed behind the executor's back is never written through the memo. -/
theorem stale_write_lands_nowhere (s : Pres) (a : Nat) :
    (pstep (pstep s (.external a)) (.write a true)).landed = s.landed := by
  simp only [pstep, classify, setPresent]
  by_cases hk : a ∈ s.known <;> simp [hk, forget]

/-- The denied write forgets the arena, so the next classification probes. -/
theorem stale_write_forgets (s : Pres) (a : Nat) :
    a ∉ (pstep (pstep s (.external a)) (.write a true)).known := by
  simp only [pstep, classify, setPresent]
  by_cases hk : a ∈ s.known <;> simp [hk, forget]

end RangeWriteHandle
