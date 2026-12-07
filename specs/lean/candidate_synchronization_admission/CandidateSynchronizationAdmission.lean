-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/mod.rs:22-37 sha256:dba48a30b5618cc163c70b8a3a8d1fc8f441192ed5e2d171d1d9d3412d732e45
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/intersection.rs:5-27 sha256:68e2fbcbbc9808948b08f4807810b77a7d7fcb56560b5d8744aaf561efd59bc1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/intersection.rs:42-137 sha256:ace19475eeb1e0fed07dfc2e40c99c393dc1b7aad2062d7bb52bfc8ec1af6c1b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/intersection.rs:165-190 sha256:3ba540e9ef31e30b9aeadd817bfc55cd6f61bec4a3d318af48269b1c40dac518
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/intersection.rs:211-220 sha256:1720f759c51ad081d7de50435d5f73241950d1a75adce9a010274bd75765ba7b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/admission.rs:45-69 sha256:f138ec218e067bb90d9ac8de8c9fad6bd22c443154abb79c5592765cf9e68ebc
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/lowering.rs:150-185 sha256:d517519c9d7ee7f47b27b6ec208c566febd3fd66435734f0239ccddf475acad0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/committed_publication.rs:260-278 sha256:38847688b686232a8dd3fa2270930b452e0de52f971814848916ff50b1e42347
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/effect_footprint/candidate_synchronization_tests.rs:72-178 sha256:f72ca3f726a19161205c0cf7e719a9a87322e630bb525d568f4090cb4a9f38e1
/-
Physical effect admission of a committed-chain publication's candidate
synchronization beside cold committed reads.

Mirrors (worth-store `physical_runtime/work/effect_footprint/`)
  mod.rs           `PhysicalEffectAccess`, `mutates`        -> `Access`, `Access.mutates`
  intersection.rs  `key_relation`, `artifact_relation`,
                   `contains`, `share_or_conflict`          -> `keyRelationWith`, `shareOrConflict`
  intersection.rs  `effect_relation`                         -> `conflicts`
  admission.rs     `PhysicalEffectAdmission::admit`          -> `admitEffect`
  lowering.rs      `lower_root`                              -> `lowerRoot`
  (master `0fa3c9b44a`) `lower_root` synchronized a candidate
                   artifact as a whole-artifact `Write`      -> `lowerRootMaster`
  committed_publication.rs `publish_taken_chain` synchronizes
                   every touched artifact after its frames are
                   written; a refused step revokes serving   -> `publishChain`

A committed-chain publication writes its live frames, then synchronizes every
artifact it wrote into. An extent arena is shared: earlier ranges of the same
file serve committed records to cold readers, such as a background
checkpoint's journal reads. On master the synchronization declared a
whole-artifact write, so effect admission refused it beside any cold read of
that arena (`EffectConflict`); the candidate frames were already written, so
the publication revoked serving. A cold read arriving while the arena
synchronized was refused the same way (`SchedulerRejected`). Admission never
waits: a conflict is an immediate refusal.

A synchronization changes no byte a reader observes. It now declares the
`synchronize` access, which overlaps non-mutating effects and still conflicts
with every writer and removal of the artifact. Effect slot exhaustion is a
separate denial, unchanged and outside this model.

  * `sync_never_conflicts_with_reads`, `chain_publishes_beside_cold_reads`,
    `cold_read_admits_beside_syncs_and_reads`: candidate synchronization and
    cold reads of any artifact, the synchronized arena included, always admit
    beside each other, so the publication completes without revoking serving;
  * `sync_excludes_writers_of_its_artifact`, `sync_excludes_removal`,
    `mutating_overlap_conflicts`: every writer or removal of the synchronized
    artifact still conflicts with it; any overlap with a write still
    conflicts;
  * `candidate_syncs_share`, `publication_syncs_admit_together`,
    `catalog_and_namespace_exclude_every_root_step`: the root-publication key
    carries an access (`candidate_synchronization_fanout`). The candidate
    synchronizations of a publication declare `synchronize` on it and admit
    beside each other, so they may run concurrently; catalog replacement and
    namespace synchronization declare `write` and still exclude every
    root-publication step, each other included;
    `serial_lowering_serialized_every_root_step`: `8858806a1c` serialized
    every pair;
  * `relation_unchanged_without_synchronize`: on every pair of keys neither of
    which is a synchronization, the relation is exactly master's;
  * `mutant_master_sync_revokes_serving`: master's lowering refuses the
    synchronization beside a cold read of the arena and revokes serving;
    `mutant_write_write_only_is_caught`: treating only write pairs as
    conflicts lets a read overlap a write;
  * `vector_*`: the scenarios of `candidate_synchronization_tests.rs`.
-/

namespace CandidateSynchronizationAdmission

inductive Access
  | read
  | synchronize
  | write
  deriving DecidableEq, Repr

def Access.mutates : Access → Bool
  | .write => true
  | _ => false

inductive Relation
  | disjoint
  | sharedRead
  | conflict
  deriving DecidableEq, Repr

def shareOrConflict (left right : Access) : Relation :=
  if left.mutates || right.mutates then .conflict else .sharedRead

/-- Master: only two reads share. -/
def shareOrConflictMaster (left right : Access) : Relation :=
  if left = .read && right = .read then .sharedRead else .conflict

/-- Record artifacts are numbered; `0` is the bootstrap catalog. -/
inductive Key
  | range (artifact start stop : Nat) (access : Access)
  | whole (artifact : Nat) (access : Access)
  | delete (artifact : Nat)
  | rootPublication (access : Access)
  | nameSpace
  deriving DecidableEq, Repr

def Key.artifact : Key → Option Nat
  | .range artifact _ _ _ | .whole artifact _ | .delete artifact => some artifact
  | _ => none

def Key.access : Key → Access
  | .range _ _ _ access | .whole _ access | .rootPublication access => access
  | _ => .write

def Key.isDelete : Key → Bool
  | .delete _ => true
  | _ => false

/-- `(start, end, whole)` of an artifact key. -/
def Key.interval : Key → Nat × Nat × Bool
  | .range _ start stop _ => (start, stop, false)
  | _ => (0, 0, true)

def overlaps (left right : Key) : Bool :=
  let (ls, le, lw) := left.interval
  let (rs, re, rw) := right.interval
  lw || rw || (decide (ls < re) && decide (rs < le))

def keyRelationWith (share : Access → Access → Relation) (left right : Key) : Relation :=
  match left.artifact, right.artifact with
  | some l, some r =>
    if l = r then
      if left.isDelete || right.isDelete then .conflict
      else if overlaps left right then share left.access right.access
      else .disjoint
    else .disjoint
  | _, _ =>
    match left, right with
    | .rootPublication l, .rootPublication r => share l r
    | .nameSpace, .nameSpace => .conflict
    | _, _ => .disjoint

def keyRelation := keyRelationWith shareOrConflict

abbrev Footprint := List Key

def conflicts (left right : Footprint) : Bool :=
  left.any fun l => right.any fun r => keyRelation l r == .conflict

/-- Admission refuses at once on any conflict with an active effect. -/
def admitEffect (active : List Footprint) (next : Footprint) : Option (List Footprint) :=
  if active.any (fun held => conflicts held next) then none else some (next :: active)

inductive RootAction
  | synchronizeCandidate (artifact : Nat)
  | replaceCatalog
  | synchronizeNamespace
  deriving DecidableEq, Repr

def lowerRoot : RootAction → Footprint
  | .synchronizeCandidate artifact =>
    [.whole artifact .synchronize, .rootPublication .synchronize]
  | .replaceCatalog => [.whole 0 .write, .rootPublication .write]
  | .synchronizeNamespace => [.nameSpace, .rootPublication .write]

def lowerRootMaster : RootAction → Footprint
  | .synchronizeCandidate artifact => [.whole artifact .write, .rootPublication .write]
  | action => lowerRoot action

/-- `8858806a1c`: every root step declared the root-publication key as a
    plain write, so no two root steps ever overlapped. -/
def lowerRootSerial : RootAction → Footprint
  | .synchronizeCandidate artifact => [.whole artifact .synchronize, .rootPublication .write]
  | action => lowerRoot action

def coldRead (artifact offset length : Nat) : Footprint :=
  [.range artifact offset (offset + length) .read]

def metadataRead (artifact : Nat) : Footprint := [.whole artifact .read]

def rangeWrite (artifact offset length : Nat) : Footprint :=
  [.range artifact offset (offset + length) .write]

def removal (artifact : Nat) : Footprint := [.delete artifact]

/-- A key a cold committed read declares. -/
def ReadKey (key : Key) : Prop :=
  (∃ a s e, key = .range a s e .read) ∨ (∃ a, key = .whole a .read)

/-- A cold committed read: every key reads a record artifact. -/
def ReadOnly (footprint : Footprint) : Prop := ∀ key ∈ footprint, ReadKey key

inductive Outcome
  | published
  | revoked
  deriving DecidableEq, Repr

/-- The synchronization steps of one chain publication, after its frames are
    written. Each step's lease ends before the next, so each admits against
    the effects other workers hold; any refusal revokes serving. -/
def publishChain (lower : RootAction → Footprint) (active : List Footprint)
    (touched : List Nat) : Outcome :=
  if touched.all fun artifact => (admitEffect active (lower (.synchronizeCandidate artifact))).isSome
  then .published else .revoked

/-! ## Non-interference and progress -/

theorem conflicts_false_of (left right : Footprint)
    (h : ∀ l ∈ left, ∀ r ∈ right, keyRelation l r ≠ .conflict) :
    conflicts left right = false := by
  simp only [conflicts, List.any_eq_false]
  intro l hl hAny
  obtain ⟨r, hr, hEq⟩ := List.any_eq_true.1 hAny
  exact h l hl r hr (by simpa using hEq)

/-- Two record reads never conflict. -/
theorem read_keys_never_conflict (left right : Key) (hl : ReadKey left) (hr : ReadKey right) :
    keyRelation left right ≠ .conflict := by
  rcases hl with ⟨a, s, e, rfl⟩ | ⟨a, rfl⟩ <;> rcases hr with ⟨b, t, f, rfl⟩ | ⟨b, rfl⟩ <;>
    simp only [keyRelation, keyRelationWith, Key.artifact, Key.isDelete, Key.access,
      shareOrConflict, Access.mutates] <;>
    split <;> simp <;> split <;> simp

/-- A record read never conflicts with a candidate synchronization's keys. -/
theorem read_key_never_conflicts_with_sync (key : Key) (artifact : Nat) (h : ReadKey key) :
    ∀ sync ∈ lowerRoot (.synchronizeCandidate artifact),
      keyRelation key sync ≠ .conflict ∧ keyRelation sync key ≠ .conflict := by
  intro sync hSync
  simp only [lowerRoot, List.mem_cons, List.not_mem_nil, or_false] at hSync
  rcases h with ⟨a, s, e, rfl⟩ | ⟨a, rfl⟩ <;> rcases hSync with rfl | rfl <;>
    simp only [keyRelation, keyRelationWith, Key.artifact, Key.isDelete, Key.access,
      shareOrConflict, Access.mutates] <;>
    refine ⟨?_, ?_⟩ <;> (try split) <;> simp <;> (try split) <;> simp

theorem sync_never_conflicts_with_reads (footprint : Footprint) (artifact : Nat)
    (h : ReadOnly footprint) :
    conflicts footprint (lowerRoot (.synchronizeCandidate artifact)) = false ∧
      conflicts (lowerRoot (.synchronizeCandidate artifact)) footprint = false :=
  ⟨conflicts_false_of _ _ fun l hl r hr =>
      (read_key_never_conflicts_with_sync l artifact (h l hl) r hr).1,
    conflicts_false_of _ _ fun l hl r hr =>
      (read_key_never_conflicts_with_sync r artifact (h r hr) l hl).2⟩

theorem admitEffect_some_iff (active : List Footprint) (next : Footprint) :
    (admitEffect active next).isSome ↔ ∀ held ∈ active, conflicts held next = false := by
  unfold admitEffect
  by_cases h : active.any (fun held => conflicts held next) <;> simp_all

/-- With only cold reads held, every synchronization of a chain publication
    admits: the publication completes and serving is not revoked. -/
theorem chain_publishes_beside_cold_reads (active : List Footprint) (touched : List Nat)
    (h : ∀ held ∈ active, ReadOnly held) :
    publishChain lowerRoot active touched = .published := by
  unfold publishChain
  have : touched.all (fun artifact =>
      (admitEffect active (lowerRoot (.synchronizeCandidate artifact))).isSome) = true := by
    simp only [List.all_eq_true]
    intro artifact _
    exact (admitEffect_some_iff _ _).2 fun held hHeld =>
      (sync_never_conflicts_with_reads held artifact (h held hHeld)).1
  simp [this]

/-- A cold read admits while any candidate synchronizations and other cold
    reads are held, the synchronized arena included. -/
theorem cold_read_admits_beside_syncs_and_reads (active : List Footprint)
    (artifact offset length : Nat)
    (h : ∀ held ∈ active, ReadOnly held ∨ ∃ a, held = lowerRoot (.synchronizeCandidate a)) :
    (admitEffect active (coldRead artifact offset length)).isSome := by
  have read : ReadOnly (coldRead artifact offset length) := by
    intro key hKey
    simp only [coldRead, List.mem_cons, List.not_mem_nil, or_false] at hKey
    exact Or.inl ⟨artifact, offset, offset + length, hKey⟩
  refine (admitEffect_some_iff _ _).2 fun held hHeld => ?_
  rcases h held hHeld with hRead | ⟨a, rfl⟩
  · exact conflicts_false_of _ _ fun l hl r hr => read_keys_never_conflict l r (hRead l hl) (read r hr)
  · exact (sync_never_conflicts_with_reads _ a read).2

/-! ## Safety: genuine conflicts remain -/

theorem sync_excludes_writers_of_its_artifact (artifact offset length : Nat) :
    conflicts (lowerRoot (.synchronizeCandidate artifact)) (rangeWrite artifact offset length)
        = true ∧
      conflicts (rangeWrite artifact offset length) (lowerRoot (.synchronizeCandidate artifact))
        = true := by
  simp [conflicts, lowerRoot, rangeWrite, keyRelation, keyRelationWith, Key.artifact,
    Key.isDelete, Key.access, overlaps, Key.interval, shareOrConflict, Access.mutates]

theorem sync_excludes_removal (artifact : Nat) :
    conflicts (lowerRoot (.synchronizeCandidate artifact)) (removal artifact) = true ∧
      conflicts (removal artifact) (lowerRoot (.synchronizeCandidate artifact)) = true := by
  simp [conflicts, lowerRoot, removal, keyRelation, keyRelationWith, Key.artifact,
    Key.isDelete]

/-- Two candidate synchronizations never conflict, the same artifact's
    included: neither changes a byte. -/
theorem candidate_syncs_share (left right : Nat) :
    conflicts (lowerRoot (.synchronizeCandidate left))
      (lowerRoot (.synchronizeCandidate right)) = false := by
  by_cases h : left = right <;>
    simp [conflicts, lowerRoot, keyRelation, keyRelationWith, Key.artifact, Key.isDelete,
      Key.access, overlaps, Key.interval, shareOrConflict, Access.mutates, h]

/-- All of one publication's candidate synchronizations admit together,
    beside any cold reads. -/
theorem publication_syncs_admit_together (active : List Footprint) (artifact : Nat)
    (h : ∀ held ∈ active, ReadOnly held ∨ ∃ a, held = lowerRoot (.synchronizeCandidate a)) :
    (admitEffect active (lowerRoot (.synchronizeCandidate artifact))).isSome := by
  refine (admitEffect_some_iff _ _).2 fun held hHeld => ?_
  rcases h held hHeld with hRead | ⟨a, rfl⟩
  · exact (sync_never_conflicts_with_reads held artifact hRead).1
  · exact candidate_syncs_share a artifact

/-- Catalog replacement and namespace synchronization exclude every root
    step, in both orders, and each other. -/
theorem catalog_and_namespace_exclude_every_root_step (step other : RootAction)
    (h : step = .replaceCatalog ∨ step = .synchronizeNamespace) :
    conflicts (lowerRoot step) (lowerRoot other) = true ∧
      conflicts (lowerRoot other) (lowerRoot step) = true := by
  rcases h with rfl | rfl <;> cases other <;>
    simp [conflicts, lowerRoot, keyRelation, keyRelationWith, Key.artifact, Key.isDelete,
      Key.access, overlaps, Key.interval, shareOrConflict, Access.mutates]

/-- Under `8858806a1c`'s lowering every root step excluded every other, so
    no two candidate synchronizations could ever be in flight together. -/
theorem serial_lowering_serialized_every_root_step (left right : RootAction) :
    conflicts (lowerRootSerial left) (lowerRootSerial right) = true := by
  cases left <;> cases right <;>
    simp [conflicts, lowerRootSerial, lowerRoot, keyRelation, keyRelationWith, Key.artifact,
      Key.isDelete, Key.access, overlaps, Key.interval, shareOrConflict, Access.mutates]

/-- Any overlap of one artifact with a write conflicts. -/
theorem mutating_overlap_conflicts (left right : Key) (artifact : Nat)
    (hl : left.artifact = some artifact) (hr : right.artifact = some artifact)
    (hOverlap : overlaps left right = true)
    (hWrite : left.access.mutates = true ∨ right.access.mutates = true) :
    keyRelation left right = .conflict := by
  simp only [keyRelation, keyRelationWith, hl, hr, ite_true, hOverlap]
  by_cases hDelete : (left.isDelete || right.isDelete) = true
  · simp [hDelete]
  · simp only [hDelete, Bool.false_eq_true, ite_false, shareOrConflict]
    rcases hWrite with h | h <;> simp [h]

theorem share_eq_master_off_sync (left right : Access) (hl : left ≠ .synchronize)
    (hr : right ≠ .synchronize) : shareOrConflict left right = shareOrConflictMaster left right := by
  cases left <;> cases right <;> simp_all [shareOrConflict, shareOrConflictMaster, Access.mutates]

/-- On every pair of keys neither of which synchronizes, the relation is
    exactly master's: only synchronization changed. -/
theorem relation_unchanged_without_synchronize (left right : Key)
    (hl : left.access ≠ .synchronize) (hr : right.access ≠ .synchronize) :
    keyRelation left right = keyRelationWith shareOrConflictMaster left right := by
  unfold keyRelation keyRelationWith
  split
  · split
    · split
      · rfl
      · split
        · cases hla : left.access <;> cases hra : right.access <;>
            simp_all [shareOrConflict, shareOrConflictMaster, Access.mutates]
        · rfl
    · rfl
  · split
    · exact share_eq_master_off_sync _ _ (by simpa [Key.access] using hl)
        (by simpa [Key.access] using hr)
    · rfl
    · rfl

/-! ## Mutants -/

/-- Master's lowering refuses the synchronization beside a cold read of the
    arena it wrote into, and the publication revokes serving. -/
theorem mutant_master_sync_revokes_serving :
    publishChain lowerRootMaster [coldRead 3 0 12288] [3] = .revoked := by decide

/-- Sharing everything but write pairs lets a read overlap a write. -/
def shareOrConflictWriteWriteOnly (left right : Access) : Relation :=
  if left.mutates && right.mutates then .conflict else .sharedRead

theorem mutant_write_write_only_is_caught :
    keyRelationWith shareOrConflictWriteWriteOnly (.range 3 0 10 .read) (.range 3 5 15 .write)
        = .sharedRead ∧
      keyRelation (.range 3 0 10 .read) (.range 3 5 15 .write) = .conflict := by decide

/-! ## Conformance vectors (`candidate_synchronization_tests.rs`) -/

/-- `ARENA` and `OTHER_ARENA`. -/
abbrev arena : Nat := 3
abbrev otherArena : Nat := 4

def admitsBeside (held next : Footprint) : Bool := (admitEffect [held] next).isSome

def candidateSync (artifact : Nat) : Footprint := lowerRoot (.synchronizeCandidate artifact)

theorem vector_candidate_arena_synchronization_admits_beside_a_cold_committed_read :
    admitsBeside (coldRead arena 0 12288) (candidateSync arena) = true ∧
      admitsBeside (metadataRead arena) (candidateSync arena) = true := by decide

theorem vector_cold_committed_read_admits_while_its_arena_synchronizes :
    admitsBeside (candidateSync arena) (coldRead arena 0 12288) = true ∧
      admitsBeside (candidateSync arena) (metadataRead arena) = true := by decide

theorem vector_candidate_synchronization_still_excludes_writers_and_removal :
    admitsBeside (candidateSync arena) (rangeWrite arena 1048576 4096) = false ∧
      admitsBeside (rangeWrite arena 1048576 4096) (candidateSync arena) = false ∧
      admitsBeside (candidateSync arena) (removal arena) = false ∧
      admitsBeside (removal arena) (candidateSync arena) = false ∧
      admitsBeside (candidateSync arena) (rangeWrite otherArena 0 4096) = true := by decide

theorem vector_candidate_synchronizations_of_distinct_artifacts_admit_beside_each_other :
    admitsBeside (candidateSync arena) (candidateSync otherArena) = true ∧
      admitsBeside (candidateSync otherArena) (candidateSync arena) = true := by decide

theorem vector_catalog_replacement_and_namespace_synchronization_exclude_candidate_sync :
    [lowerRoot .replaceCatalog, lowerRoot .synchronizeNamespace].all (fun step =>
        !admitsBeside (candidateSync arena) step && !admitsBeside step (candidateSync arena) &&
          !admitsBeside step step)
      = true := by decide

theorem vector_overlapping_committed_reads_and_writes_keep_their_relation :
    admitsBeside (coldRead arena 0 12288) (coldRead arena 4096 12288) = true ∧
      admitsBeside (coldRead arena 0 12288) (rangeWrite arena 4096 4096) = false ∧
      admitsBeside (metadataRead arena) (rangeWrite arena 1048576 4096) = false ∧
      admitsBeside (coldRead arena 0 12288) (rangeWrite arena 1048576 4096) = true := by decide

/-- The same vectors fail under master's lowering exactly where the Rust tests
    fail on master. -/
theorem vector_master_refuses_both_directions :
    admitsBeside (coldRead arena 0 12288) (lowerRootMaster (.synchronizeCandidate arena)) = false ∧
      admitsBeside (lowerRootMaster (.synchronizeCandidate arena)) (coldRead arena 0 12288)
        = false := by decide

end CandidateSynchronizationAdmission
