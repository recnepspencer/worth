/-
A WAL-first commit stages no root-selection tail; checkpoint encodes the one
tail it writes, for the root it publishes, linked to the retained root.

Mirrors (worth-store `physical_runtime/record_serving/publication/`)
  root_candidate/selection_tail.rs   `RootSelectionTail::linked_to`    -> `linkedTo`
  director/committed_staging.rs      `stage_root_candidate`,
                                     `stage_root_frames`               -> `lazyStage`
  director/committed_publication.rs  `publish_taken_chain` frame loop  -> `lazyCheckpoint`
  director/committed_publication/frame_writes.rs
                                     `write_selection_tail`            -> `tailWrites`
  plan.rs                            `committed_root_frame_set`        -> `lazyStage`
  residency/candidate_frame_residency/stage_progression.rs
                                     `stage_frame` (no digest),
                                     `stage_wal_bound_frame`           -> `stageCommitM`

The superseded lane (`eagerStage`, `eagerCheckpoint`, `relink`) is master
`55ad3c3554`: every commit staged its successor's two selector candidates
and catalog candidate linked to its source root; checkpoint dropped every
tail but the published root's and, when an intermediate root stayed
unwritten, decoded the published selectors and re-encoded them linked to the
retained root (`relink_to_retained_root`).

A selector or catalog is modelled by the fields its encoding carries
(`Selector`, `Content.catalog`); both Rust encoders are fixed-width and the
round trip `decode (encode s) = s` is the physical-format codec's own
tested contract, so equal fields are equal bytes. Reader-reached frames
(manifests, root manifest) are opaque ids: both lanes stage and write them
unchanged, and liveness (`live`) is the same predicate in both.

  * `checkpoint_writes_match_eager`: for every well-formed chain and every
    retained root below the published one, the lazy checkpoint writes exactly
    the eager checkpoint's artifacts, bytes and order;
  * `lazy_checkpoint_refuses_unlinkable_retained`: a retained generation that
    is zero or not below the published root prevents publication;
  * `stage_steps_independent_of_chain`: a commit's staging work counts its
    own data and reader frames and digests none of them (a data frame's
    settlement carries its WAL basis digest, `RetainedCopyProof`), whatever
    the chain, roots or catalog below it;
  * `stage_saves_data_digests`: against staging that rehashed each data
    frame's resident payload, one digest per data frame is gone;
  * `vector_*`: decided vectors replayed in `selection_tail_tests.rs`
    (`tail_matches_lean_conformance_vectors`);
  * `mutant_*`: a checkpoint linking the tail to `published - 1`, one using a
    stale (first) delta's tail, and one that drops the tail all differ from
    the eager checkpoint on a concrete chain.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/root_candidate/selection_tail.rs:36-113 sha256:c615b8d40ef09c4ffff27739e0bf37a2427212858c06c60727a4b656c21dae6e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/rebased_root/assembly.rs:41-56 sha256:616b979524b191d3b63996d4f0fcdd637a556f73939ca32a22cd511a25df7496
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/plan.rs:59-124 sha256:a41b079be333f6fcc3ce23db7698fe2028be6d0b5e43808f81b97c0862553011
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_staging.rs:176-270 sha256:b99cc5fa5ddbf7bb3d4a97d50964a53dcb802928c2dbe22d386676af35999657
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/candidate_frame_residency/stage_progression.rs:34-105 sha256:7c402f8f4e2a81bb194a324140ba68523cf3dd518879960fe854cac6dffc6b4c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:121-179 sha256:766f27da028223e3005f7eeb5a3c8f1735b78bec105a3cb4c20a44a40d359c72
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication/frame_writes.rs:27-53 sha256:58ce70cf566642b2fc3a98e0eee8210f7193c73127b1cda73ea9ada203e9b188
namespace CommittedRootSelectionTail

inductive Role
  | previous
  | current
deriving DecidableEq, Repr

/-- `DurableRootSelector` fields: role, identity, root generation, linked
selector identity, linked root generation. -/
structure Selector where
  role : Role
  identity : Nat
  rootGen : Nat
  linkedId : Nat
  linkedGen : Nat
deriving DecidableEq, Repr

inductive Artifact
  | selector (role : Role) (publication : Nat)
  | catalog (publication : Nat)
deriving DecidableEq, Repr

inductive Content
  | selector (s : Selector)
  | catalog (generation : Nat)
deriving DecidableEq, Repr

/-- `RootSelectionTail`: what encodes the tail of the root at `generation`. -/
structure Tail where
  publication : Nat
  generation : Nat
deriving DecidableEq, Repr

/-- The tail's three artifacts in write order: previous selector, current
selector, catalog, linking `generation` reciprocally to `retained`. -/
def tailOf (t : Tail) (retained : Nat) : List (Artifact × Content) :=
  [ (.selector .previous t.publication,
      .selector ⟨.previous, retained, retained, t.generation, t.generation⟩),
    (.selector .current t.publication,
      .selector ⟨.current, t.generation, t.generation, retained, retained⟩),
    (.catalog t.publication, .catalog t.generation) ]

/-- `RootSelectionTail::linked_to`: refuses a retained generation that is zero
or not below the tail's root. -/
def linkedTo (t : Tail) (retained : Nat) : Option (List (Artifact × Content)) :=
  if retained = 0 ∨ t.generation ≤ retained then none else some (tailOf t retained)

/-- One committed delta: its source and successor generations, its catalog
candidate's publication, and the reader-reached frames it staged. -/
structure Delta where
  source : Nat
  gen : Nat
  publication : Nat
  frames : List Nat
deriving DecidableEq, Repr

def Delta.tail (d : Delta) : Tail := ⟨d.publication, d.gen⟩

/-- `take_committed_chain` admits a chain that starts at the durable root and
advances one generation per delta. -/
def wellFormed (durable : Nat) : List Delta → Prop
  | [] => False
  | [d] => d.source = durable ∧ d.gen = d.source + 1
  | d :: e :: rest => d.source = durable ∧ d.gen = d.source + 1 ∧ wellFormed d.gen (e :: rest)

/-- What a checkpoint writes: a reader frame by id, or a tail artifact with
its encoded content. -/
inductive Write
  | frame (id : Nat)
  | tail (artifact : Artifact) (content : Content)
deriving DecidableEq, Repr

def readerWrites (live : Nat → Bool) (frames : List Nat) : List Write :=
  frames.filterMap fun id => if live id then some (.frame id) else none

def tailWrites (tail : List (Artifact × Content)) : List Write :=
  tail.map fun entry => .tail entry.1 entry.2

/-! ## The superseded eager lane -/

inductive Staged
  | reader (id : Nat)
  | tail (artifact : Artifact) (content : Content)
deriving DecidableEq, Repr

/-- Master staging: reader frames, then the tail linked to the source root. -/
def eagerStage (d : Delta) : List Staged :=
  d.frames.map .reader ++ ((linkedTo d.tail d.source).getD []).map fun e => .tail e.1 e.2

/-- `relink_to_retained_root`. -/
def relink (retained : Nat) : Content → Content
  | .selector s =>
    match s.role with
    | .previous => .selector { s with identity := retained, rootGen := retained }
    | .current => .selector { s with linkedId := retained, linkedGen := retained }
  | other => other

/-- An intermediate delta: only reader frames that stay live are written. -/
def eagerWriteMid (live : Nat → Bool) : Staged → List Write
  | .reader id => if live id then [.frame id] else []
  | .tail _ _ => []

/-- The published delta: its tail is written, relinked when the retained root
is not its source. -/
def eagerWriteLast (live : Nat → Bool) (relinkTo : Option Nat) : Staged → List Write
  | .reader id => if live id then [.frame id] else []
  | .tail a c => [.tail a (match relinkTo with | some r => relink r c | none => c)]

def eagerCheckpoint (live : Nat → Bool) (retained : Nat) (chain : List Delta) :
    Option (List Write) :=
  match chain.getLast? with
  | none => none
  | some last =>
    let relinkTo := if retained = last.gen - 1 then none else some retained
    some ((chain.dropLast.flatMap fun d => (eagerStage d).flatMap (eagerWriteMid live))
      ++ (eagerStage last).flatMap (eagerWriteLast live relinkTo))

/-! ## The lazy lane -/

/-- A WAL-first commit stages only reader frames (`committed_root_frame_set`). -/
def lazyStage (d : Delta) : List Staged := d.frames.map .reader

/-- The write sequence for a completed checkpoint. Rust may already have
written reader frames when it encounters a tail-link refusal. -/
def lazyCheckpoint (live : Nat → Bool) (retained : Nat) (chain : List Delta) :
    Option (List Write) :=
  match chain.getLast? with
  | none => none
  | some last =>
    (linkedTo last.tail retained).map fun tail =>
      (chain.dropLast.flatMap fun d => readerWrites live d.frames)
        ++ readerWrites live last.frames ++ tailWrites tail

/-! ## Equivalence -/

theorem flatMap_mid (live : Nat → Bool) (d : Delta) :
    (eagerStage d).flatMap (eagerWriteMid live) = readerWrites live d.frames := by
  unfold eagerStage readerWrites
  induction d.frames with
  | nil =>
    simp only [List.map_nil, List.nil_append, List.filterMap_nil]
    induction ((linkedTo d.tail d.source).getD []) with
    | nil => rfl
    | cons e rest ih => simp [eagerWriteMid, ih]
  | cons id rest ih =>
    simp only [List.map_cons, List.cons_append, List.flatMap_cons, List.filterMap_cons]
    rw [ih]
    by_cases h : live id <;> simp [eagerWriteMid, h]

theorem readers_last (live : Nat → Bool) (relinkTo : Option Nat) (frames : List Nat) :
    (frames.map Staged.reader).flatMap (eagerWriteLast live relinkTo)
      = readerWrites live frames := by
  unfold readerWrites
  induction frames with
  | nil => rfl
  | cons id rest ih =>
    simp only [List.map_cons, List.flatMap_cons, List.filterMap_cons]
    rw [ih]
    by_cases h : live id <;> simp [eagerWriteLast, h]

/-- The published delta's eager tail, relinked, is the lazily linked tail. -/
theorem last_tail_matches (d : Delta) (retained : Nat)
    (hsrc : 1 ≤ d.source) (hgen : d.gen = d.source + 1)
    (hret : 1 ≤ retained) (hbelow : retained < d.gen) :
    ∃ tail, linkedTo d.tail retained = some tail ∧
      (eagerStage d).flatMap
          (eagerWriteLast live (if retained = d.gen - 1 then none else some retained))
        = readerWrites live d.frames ++ tailWrites tail := by
  have hs : ¬(d.source = 0 ∨ d.gen ≤ d.source) := by omega
  have hr : ¬(retained = 0 ∨ d.gen ≤ retained) := by omega
  refine ⟨tailOf d.tail retained, by simp [linkedTo, Delta.tail, hr], ?_⟩
  unfold eagerStage
  rw [List.flatMap_append, readers_last]
  congr 1
  simp only [linkedTo, Delta.tail, hs, ↓reduceIte, Option.getD_some, tailOf, List.map_cons,
    List.map_nil, List.flatMap_cons, List.flatMap_nil, tailWrites]
  by_cases heq : retained = d.gen - 1
  · have : retained = d.source := by omega
    subst this
    simp [eagerWriteLast, heq]
  · simp [eagerWriteLast, heq, relink]

theorem wellFormed_last (durable : Nat) (chain : List Delta) (h : wellFormed durable chain) :
    ∀ last, chain.getLast? = some last → durable ≤ last.source ∧ last.gen = last.source + 1 := by
  induction chain generalizing durable with
  | nil => simp [wellFormed] at h
  | cons d rest ih =>
    intro last hlast
    match rest, h with
    | [], h =>
      simp at hlast
      subst hlast
      obtain ⟨h1, h2⟩ := h
      exact ⟨by omega, h2⟩
    | e :: more, h =>
      have hlast' : (e :: more).getLast? = some last := by
        simpa [List.getLast?_cons_cons] using hlast
      obtain ⟨h1, h2, h3⟩ := h
      obtain ⟨a, b⟩ := ih d.gen h3 last hlast'
      exact ⟨by omega, b⟩

/-- Lazy checkpoint == eager checkpoint, for every well-formed chain over a
nonzero durable root and every retained root from the durable root up to
below the published one. -/
theorem checkpoint_writes_match_eager (live : Nat → Bool) (durable retained : Nat)
    (chain : List Delta) (hwf : wellFormed durable chain) (hdur : 1 ≤ durable)
    (hlow : durable ≤ retained)
    (hbelow : ∀ last, chain.getLast? = some last → retained < last.gen) :
    lazyCheckpoint live retained chain = eagerCheckpoint live retained chain
      ∧ (lazyCheckpoint live retained chain).isSome := by
  cases hl : chain.getLast? with
  | none =>
    cases chain with
    | nil => simp [wellFormed] at hwf
    | cons _ _ => simp at hl
  | some last =>
    have ⟨hsrc, hgen⟩ := wellFormed_last durable chain hwf last hl
    obtain ⟨tail, hlink, hwrites⟩ :=
      last_tail_matches (live := live) last retained (by omega) hgen (by omega) (hbelow last hl)
    simp only [lazyCheckpoint, eagerCheckpoint, hl, hlink, Option.map_some, Option.isSome_some,
      and_true, Option.some.injEq]
    rw [hwrites]
    have mid : (chain.dropLast.flatMap fun d => (eagerStage d).flatMap (eagerWriteMid live))
        = chain.dropLast.flatMap fun d => readerWrites live d.frames := by
      congr 1; funext d; exact flatMap_mid live d
    rw [mid, List.append_assoc]

/-- A retained generation that is zero or not below the published root
prevents the checkpoint from completing publication. -/
theorem lazy_checkpoint_refuses_unlinkable_retained (live : Nat → Bool) (retained : Nat)
    (chain : List Delta) (last : Delta) (hl : chain.getLast? = some last)
    (hbad : retained = 0 ∨ last.gen ≤ retained) :
    lazyCheckpoint live retained chain = none := by
  simp [lazyCheckpoint, hl, linkedTo, Delta.tail, hbad]

theorem empty_chain_writes_nothing (live : Nat → Bool) (retained : Nat) :
    lazyCheckpoint live retained [] = none := rfl

/-- A lazily staged delta holds no tail artifact. -/
theorem lazy_stage_has_no_tail (d : Delta) (a : Artifact) (c : Content) :
    Staged.tail a c ∉ lazyStage d := by
  simp [lazyStage]

/-! ## Step bounds (`TimeM`) -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- One WAL-first commit's staging: every frame is retained only; a data
frame's effect settlement carries the digest its WAL basis computed over the
same bytes. The chain, the total roots and the catalog below are not
inputs. -/
def stageCommitM (dataFrames : Nat) (d : Delta) : TimeM (List Staged) :=
  ⟨lazyStage d, dataFrames + d.frames.length⟩

/-- The preceding lane: each data frame's resident payload digested again. -/
def digestingStageCommitM (dataFrames : Nat) (d : Delta) : TimeM (List Staged) :=
  ⟨lazyStage d, 2 * dataFrames + d.frames.length⟩

/-- Master staging: three more retained tail frames, every frame digested. -/
def eagerStageCommitM (dataFrames : Nat) (d : Delta) : TimeM (List Staged) :=
  ⟨eagerStage d, 2 * dataFrames + 2 * (d.frames.length + 3)⟩

theorem stage_steps_independent_of_chain (dataFrames : Nat) (d : Delta)
    (_chain : List Delta) (_roots _catalogBytes : Nat) :
    (stageCommitM dataFrames d).steps = dataFrames + d.frames.length := rfl

theorem stage_saves_data_digests (dataFrames : Nat) (d : Delta) :
    (stageCommitM dataFrames d).steps + dataFrames
      = (digestingStageCommitM dataFrames d).steps ∧
      (stageCommitM dataFrames d).val = (digestingStageCommitM dataFrames d).val := by
  simp [stageCommitM, digestingStageCommitM]; omega

theorem lazy_stage_saves_tail_and_reader_digests (dataFrames : Nat) (d : Delta) :
    (stageCommitM dataFrames d).steps + dataFrames + d.frames.length + 6
      = (eagerStageCommitM dataFrames d).steps := by
  simp [stageCommitM, eagerStageCommitM]; omega

/-- Checkpoint encodes exactly one tail, whatever the chain length. -/
def checkpointTailM (chain : List Delta) : TimeM Nat :=
  ⟨if chain.isEmpty then 0 else 3, if chain.isEmpty then 0 else 3⟩

theorem checkpoint_tail_steps_constant (chain : List Delta) :
    (checkpointTailM chain).steps ≤ 3 := by
  unfold checkpointTailM; by_cases h : chain.isEmpty <;> simp [h]

/-! ## Concrete conformance vectors & mutant kills

Replayed by `tail_matches_lean_conformance_vectors` in
`root_candidate/selection_tail_tests.rs` (publication `0x5eed` = 24301). -/

def pub0 : Nat := 24301

theorem vector_single_commit :
    linkedTo ⟨pub0, 6⟩ 5 = some
      [ (.selector .previous pub0, .selector ⟨.previous, 5, 5, 6, 6⟩),
        (.selector .current pub0, .selector ⟨.current, 6, 6, 5, 5⟩),
        (.catalog pub0, .catalog 6) ] := by decide

theorem vector_unwritten_intermediates :
    linkedTo ⟨pub0, 9⟩ 5 = some
      [ (.selector .previous pub0, .selector ⟨.previous, 5, 5, 9, 9⟩),
        (.selector .current pub0, .selector ⟨.current, 9, 9, 5, 5⟩),
        (.catalog pub0, .catalog 9) ] := by decide

theorem vector_pinned_intermediate :
    linkedTo ⟨pub0, 9⟩ 7 = some
      [ (.selector .previous pub0, .selector ⟨.previous, 7, 7, 9, 9⟩),
        (.selector .current pub0, .selector ⟨.current, 9, 9, 7, 7⟩),
        (.catalog pub0, .catalog 9) ] := by decide

theorem vector_refusals :
    linkedTo ⟨pub0, 9⟩ 9 = none ∧ linkedTo ⟨pub0, 9⟩ 10 = none ∧
      linkedTo ⟨pub0, 9⟩ 0 = none := by decide

/-- Durable root 5, commits 6..9; reader frames 60..93; every frame live. -/
def chain4 : List Delta :=
  [⟨5, 6, 11, [60, 61]⟩, ⟨6, 7, 12, [70]⟩, ⟨7, 8, 13, [80]⟩, ⟨8, 9, 14, [90, 93]⟩]

def allLive : Nat → Bool := fun _ => true

theorem vector_chain_checkpoint :
    lazyCheckpoint allLive 5 chain4 = some
      [ .frame 60, .frame 61, .frame 70, .frame 80, .frame 90, .frame 93,
        .tail (.selector .previous 14) (.selector ⟨.previous, 5, 5, 9, 9⟩),
        .tail (.selector .current 14) (.selector ⟨.current, 9, 9, 5, 5⟩),
        .tail (.catalog 14) (.catalog 9) ]
      ∧ lazyCheckpoint allLive 5 chain4 = eagerCheckpoint allLive 5 chain4 := by decide

/-- Mutant: link the tail to `published - 1` (the never-written intermediate
root 8) instead of the retained root. -/
def mutantLinkPredecessor (live : Nat → Bool) (_retained : Nat) (chain : List Delta) :
    Option (List Write) :=
  match chain.getLast? with
  | none => none
  | some last => lazyCheckpoint live (last.gen - 1) chain

theorem mutant_link_predecessor_is_caught :
    mutantLinkPredecessor allLive 5 chain4 ≠ eagerCheckpoint allLive 5 chain4 := by decide

/-- Mutant: encode a stale delta's tail (the chain's first). -/
def mutantStaleTail (live : Nat → Bool) (retained : Nat) (chain : List Delta) :
    Option (List Write) :=
  match chain.head?, chain.getLast? with
  | some first, some last =>
    (linkedTo first.tail retained).map fun tail =>
      (chain.dropLast.flatMap fun d => readerWrites live d.frames)
        ++ readerWrites live last.frames ++ tailWrites tail
  | _, _ => none

theorem mutant_stale_tail_is_caught :
    mutantStaleTail allLive 5 chain4 ≠ eagerCheckpoint allLive 5 chain4 := by decide

/-- Mutant: a checkpoint that drops the deferred tail entirely. -/
def mutantDroppedTail (live : Nat → Bool) (_retained : Nat) (chain : List Delta) :
    Option (List Write) :=
  some (chain.flatMap fun d => readerWrites live d.frames)

theorem mutant_dropped_tail_is_caught :
    mutantDroppedTail allLive 5 chain4 ≠ eagerCheckpoint allLive 5 chain4 := by decide

end CommittedRootSelectionTail
