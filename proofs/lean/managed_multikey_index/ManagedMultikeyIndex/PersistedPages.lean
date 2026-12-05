-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/persisted_pages.rs:1-287 sha256:b8b9743bcc3031a8828166ef9841919fadf94b6326e7b52871397b225dee60ae
-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/persisted_pages/packed_postings.rs:1-179 sha256:5969e881347bcb1eb6a282769de180a260104d078c4278e8bc9ae1d1faedf4e8
import ManagedMultikeyIndex.TimeM
import ManagedMultikeyIndex.CanonicalEmit
import ManagedMultikeyIndex.PostingList
import ManagedMultikeyIndex.PostingDelta

/-!
# Persisted Sealed Index Pages Across Cold Reopen (Arch Law 18)

Models Issue #610 capability 4 with non-tautological integrity, version/basis
stamping, split non-atomic checkpoint crashes, and Arch Law 18 recovery:
* Every persisted index root is stamped with
  `IndexStamp := { basis, branchIncarnation, domainIdentity, domainVersion }`
  (matching `WorthQueryOrderedIndexDomain::{IDENTITY, VERSION}`).
* Content integrity uses a deterministic commitment function
  `commit : OrderedPostingIndex → Digest` (with explicit collision-resistance
  hypothesis `CommitInjective` — never two unconstrained free `Nat`s).
* Split non-atomic checkpoint steps (`writeSealedPages` → `publishDataRoot` →
  `publishIndexRoot` → `truncateWal`) allow crashes at any intermediate point,
  including `indexBasis < dataBasis`, `indexBasis > dataBasis` (ahead of
  authority), and untruncated WAL prefixes (`walBase < indexBasis ≤ dataBasis`).
* Arch Law 18 recovery: on corruption, domain/incarnation mismatch, or
  `indexBasis > dataBasis`, cold reopen discards the derived index and
  transitions to `ReopenResult.rebuilding` (never stuck refused, never serving
  corrupt/stale/phantom postings).
* The replay model charges one abstract root admission step plus incremental
  edits for the unapplied WAL tail. Physical page admission is modeled below.
-/
namespace ManagedMultikeyIndex.PersistedPages

open ManagedMultikeyIndex.PostingList

abbrev Digest := Nat

/-- Version and authority stamp carried by every persisted derived index root
    (matching `WorthQueryOrderedIndexDomain::{IDENTITY, VERSION}` and
    `ProductBranchIncarnation`). -/
structure IndexStamp where
  basis : Nat
  branchIncarnation : Nat
  branchLineage : Nat := 0
  domainIdentity : Nat
  domainVersion : Nat
  deriving DecidableEq, Repr

/-- Collision-resistance / sound-commitment hypothesis for `commit`. -/
def CommitInjective (commit : OrderedPostingIndex → Digest) : Prop :=
  ∀ p1 p2, commit p1 = commit p2 → p1 = p2

/-- Metadata used to route and bound a leaf before loading its body. -/
structure PostingHeader where
  key : Key
  ordinal : Nat
  low : RowId
  high : RowId
  maxTf : Nat
  minLength : Nat
  count : Nat
  deriving DecidableEq, Repr

/-- One physical page binds a consecutive run of logical posting blocks. -/
structure PostingPage where
  blocks : Nat
  bodyDigest : Digest
  deriving DecidableEq, Repr

structure ManifestCommitmentInput where
  formatVersion : Nat
  stamp : IndexStamp
  postings : List PostingHeader
  postingPages : List PostingPage
  documents : List Digest
  deriving DecidableEq, Repr

/-- Changing a routing or scoring header cannot preserve the original root
    commitment, even when every leaf identity and body remains available.
    Injectivity is the modeled cryptographic collision-resistance assumption. -/
theorem rejects_changed_posting_directory
    (commit : ManifestCommitmentInput → Digest)
    (collisionFree : ∀ first second, commit first = commit second → first = second)
    (original : ManifestCommitmentInput) (changed : List PostingHeader)
    (different : changed ≠ original.postings) :
    commit { original with postings := changed } ≠ commit original := by
  intro accepted
  exact different (congrArg ManifestCommitmentInput.postings (collisionFree _ _ accepted))

theorem rejects_changed_posting_page_directory
    (commit : ManifestCommitmentInput → Digest)
    (collisionFree : ∀ first second, commit first = commit second → first = second)
    (original : ManifestCommitmentInput) (changed : List PostingPage)
    (different : changed ≠ original.postingPages) :
    commit { original with postingPages := changed } ≠ commit original := by
  intro accepted
  exact different (congrArg ManifestCommitmentInput.postingPages (collisionFree _ _ accepted))

/-- Persisted derived index root loaded on cold reopen. Integrity is checked by
    recomputing `commit img.pages` against `img.storedDigest`. -/
structure PersistedRoot where
  stamp : IndexStamp
  pages : OrderedPostingIndex
  storedDigest : Digest
  deriving DecidableEq, Repr

/-- Authoritative reopen context established from the durable data root. -/
structure AuthorityContext where
  expectedIncarnation : Nat
  expectedLineage : Nat := 0
  expectedDomainId : Nat
  expectedDomainVersion : Nat
  dataBasis : Nat
  deriving DecidableEq, Repr

/-- One authoritative WAL row delta entry. Records `beforeRow` and `afterRow`
    (never pre-computed `oldPostings`), deriving retracted keys via `emit`. -/
structure WalRowDelta (Row : Type) where
  basis : Nat
  row : RowId
  beforeRow : Option Row
  afterRow : Option Row

/-- Outcome of cold reopen under Arch Law 18:
    * `ready idx`: derived index validated and caught up to `dataBasis`.
    * `rebuilding`: derived index discarded due to corruption, stamp mismatch,
      or `indexBasis > dataBasis`; caller rebuilds from authoritative rows. -/
inductive ReopenResult where
  | ready (idx : OrderedPostingIndex)
  | rebuilding
  deriving DecidableEq, Repr

/-- Root stamp and commitment admission. The hash invocation is atomic in this model. -/
def validateRootStampAndCommit (commit : OrderedPostingIndex → Digest)
    (ctx : AuthorityContext) (img : PersistedRoot) : Bool :=
  decide (img.storedDigest = commit img.pages) &&
  decide (img.stamp.branchIncarnation = ctx.expectedIncarnation) &&
  decide (img.stamp.branchLineage = ctx.expectedLineage) &&
  decide (img.stamp.domainIdentity = ctx.expectedDomainId) &&
  decide (img.stamp.domainVersion = ctx.expectedDomainVersion) &&
  decide (img.stamp.basis ≤ ctx.dataBasis)

/-- Filter a WAL to entries strictly after `indexBasis` and at or before `dataBasis`.
    Guarantees idempotence when a crash occurs before `TruncateWal`. -/
def unappliedWal {Row : Type} (indexBasis dataBasis : Nat) (wal : List (WalRowDelta Row)) :
    List (WalRowDelta Row) :=
  wal.filter (fun e => decide (indexBasis < e.basis ∧ e.basis ≤ dataBasis))

/-- Apply a list of authoritative WAL row deltas sequentially to a table. -/
def applyWalToTable {Row : Type} : Table Row → List (WalRowDelta Row) → Table Row
  | t, [] => t
  | t, e :: rest => applyWalToTable (Table.update t e.row e.afterRow) rest

/-- Well-formedness of a WAL delta tail relative to the base table and roster. -/
def WalWellFormed {Row : Type} (roster : List RowId) : Table Row → List (WalRowDelta Row) → Prop
  | _, [] => True
  | t, e :: rest =>
      e.row ∈ roster ∧
      e.beforeRow = t e.row ∧
      WalWellFormed roster (Table.update t e.row e.afterRow) rest

/-- Total incremental posting-edit steps for a WAL tail. -/
def walDeltaSteps {Row : Type} (emit : Row → RowPostings) : List (WalRowDelta Row) → Nat
  | [] => 0
  | e :: rest =>
      ((emitCanonical emit e.beforeRow).length + (emitCanonical emit e.afterRow).length) +
        walDeltaSteps emit rest

/-- Replay unapplied WAL entries using `emit(beforeRow)` and `emit(afterRow)`. -/
def replayWalStep {Row : Type} (emit : Row → RowPostings) (base : OrderedPostingIndex)
    (wal : List (WalRowDelta Row)) : TimeM OrderedPostingIndex :=
  foldlStepM (fun idx e => applyRowDeltaStep emit e.row e.beforeRow e.afterRow idx) base wal

/-- Cold reopen:
    1. One modeled root admission step. Physical hashing costs scale with input bytes.
    2. On any mismatch or `indexBasis > dataBasis`, discard derived index and
       return `ReopenResult.rebuilding` (Arch Law 18).
    3. Otherwise replay only `unappliedWal img.stamp.basis ctx.dataBasis wal`. -/
def reopenIndexStep {Row : Type} (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row)) : TimeM ReopenResult :=
  TimeM.bind (TimeM.tick (validateRootStampAndCommit commit ctx img)) fun valid =>
    if valid then
      let tail := unappliedWal img.stamp.basis ctx.dataBasis wal
      TimeM.bind (replayWalStep emit img.pages tail) fun idx' =>
        TimeM.pure (ReopenResult.ready idx')
    else
      TimeM.pure ReopenResult.rebuilding

/-! ## Split non-atomic checkpoint model (crash possible between any two steps) -/

/-- Durable state during a split non-atomic checkpoint sequence:
    `WriteSealedPages` → `PublishDataRoot` → `PublishIndexRoot` → `TruncateWal`. -/
structure DurableCheckpointState (Row : Type) where
  stagedPages : Option (IndexStamp × OrderedPostingIndex × Digest)
  dataBasis : Nat
  dataTable : Table Row
  indexRoot : PersistedRoot
  wal : List (WalRowDelta Row)

def ckptWriteSealedPages {Row : Type} (commit : OrderedPostingIndex → Digest)
    (s : DurableCheckpointState Row) (stamp : IndexStamp) (pages : OrderedPostingIndex) :
    DurableCheckpointState Row :=
  { s with stagedPages := some (stamp, pages, commit pages) }

def ckptPublishDataRoot {Row : Type} (s : DurableCheckpointState Row)
    (newBasis : Nat) (newTable : Table Row) : DurableCheckpointState Row :=
  { s with dataBasis := newBasis, dataTable := newTable }

def ckptPublishIndexRoot {Row : Type} (s : DurableCheckpointState Row) :
    DurableCheckpointState Row :=
  match s.stagedPages with
  | none => s
  | some (stamp, pages, digest) =>
      { s with indexRoot := { stamp := stamp, pages := pages, storedDigest := digest } }

def ckptTruncateWal {Row : Type} (s : DurableCheckpointState Row) :
    DurableCheckpointState Row :=
  { s with wal := s.wal.filter (fun e => decide (s.dataBasis < e.basis)) }

/-! ## Replay equivalence, idempotence, and Arch Law 18 recovery theorems -/

private theorem replayWalStep_val_equiv_rebuild {Row : Type}
    (emit : Row → RowPostings) (roster : List RowId) (hNodup : roster.Nodup) :
    ∀ (t : Table Row) (wal : List (WalRowDelta Row)),
      RosterCovers roster t →
      WalWellFormed roster t wal →
      (replayWalStep emit (rebuild emit roster t) wal).val =
        rebuild emit roster (applyWalToTable t wal)
  | _, [], _, _ => rfl
  | t, e :: rest, hCov, ⟨hRowIn, hBefore, hRest⟩ => by
      simp only [replayWalStep, foldlStepM, TimeM.bind_val, applyWalToTable]
      have hStep : (applyRowDeltaStep emit e.row e.beforeRow e.afterRow (rebuild emit roster t)).val =
          rebuild emit roster (Table.update t e.row e.afterRow) := by
        rw [hBefore]
        exact applyDelta_equiv_rebuild emit roster t e.row e.afterRow hNodup hCov hRowIn
      have hCov' : RosterCovers roster (Table.update t e.row e.afterRow) := by
        intro r' hr'
        by_cases hEq : r' = e.row
        · subst hEq; exact hRowIn
        · simp only [Table.update, hEq, ↓reduceIte] at hr'; exact hCov r' hr'
      rw [hStep]
      exact replayWalStep_val_equiv_rebuild emit roster hNodup
        (Table.update t e.row e.afterRow) rest hCov' hRest

private theorem replayWalStep_steps {Row : Type} (emit : Row → RowPostings) :
    ∀ (base : OrderedPostingIndex) (wal : List (WalRowDelta Row)),
      (replayWalStep emit base wal).steps = walDeltaSteps emit wal
  | _, [] => rfl
  | base, e :: rest => by
      simp only [replayWalStep, foldlStepM, TimeM.bind_steps, walDeltaSteps]
      rw [applyRowDelta_steps_bound]
      have ih := replayWalStep_steps emit
        (applyRowDeltaStep emit e.row e.beforeRow e.afterRow base).val rest
      simp only [replayWalStep] at ih
      omega

private theorem unappliedWal_drops_applied_prefix {Row : Type}
    (indexBasis dataBasis : Nat) (applied tail : List (WalRowDelta Row))
    (hApplied : ∀ e ∈ applied, e.basis ≤ indexBasis)
    (hTail : ∀ e ∈ tail, indexBasis < e.basis ∧ e.basis ≤ dataBasis) :
    unappliedWal indexBasis dataBasis (applied ++ tail) = tail := by
  unfold unappliedWal
  rw [List.filter_append]
  have h1 : applied.filter (fun e => decide (indexBasis < e.basis ∧ e.basis ≤ dataBasis)) = [] := by
    induction applied with
    | nil => rfl
    | cons x xs ih =>
        have hx := hApplied x List.mem_cons_self
        have hFalse : decide (indexBasis < x.basis ∧ x.basis ≤ dataBasis) = false := by
          simp only [decide_eq_false_iff_not]; omega
        simp only [List.filter_cons, hFalse, Bool.false_eq_true, ↓reduceIte]
        exact ih (fun y hy => hApplied y (List.mem_cons_of_mem _ hy))
  have h2 : tail.filter (fun e => decide (indexBasis < e.basis ∧ e.basis ≤ dataBasis)) = tail := by
    induction tail with
    | nil => rfl
    | cons x xs ih =>
        have hx := hTail x List.mem_cons_self
        have hTrue : decide (indexBasis < x.basis ∧ x.basis ≤ dataBasis) = true := by
          simp only [decide_eq_true_eq]; exact hx
        simp only [List.filter_cons, hTrue, ↓reduceIte]
        exact congrArg (x :: ·) (ih (fun y hy => hTail y (List.mem_cons_of_mem _ hy)))
  rw [h1, h2, List.nil_append]

/-- Main cold-reopen soundness theorem: under a collision-resistant commitment
    `commit`, when `img.storedDigest` commits to `rebuild emit roster checkpointTable`
    and `validateRootStampAndCommit` succeeds, cold reopen produces
    `ReopenResult.ready (rebuild emit roster (applyWalToTable checkpointTable tail))`. -/
theorem reopenIndex_equiv_rebuild {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (roster : List RowId)
    (checkpointTable : Table Row) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row))
    (hInj : CommitInjective commit)
    (hNodup : roster.Nodup)
    (hCov : RosterCovers roster checkpointTable)
    (hCommitted : img.storedDigest = commit (rebuild emit roster checkpointTable))
    (hValid : validateRootStampAndCommit commit ctx img = true)
    (hWal : WalWellFormed roster checkpointTable (unappliedWal img.stamp.basis ctx.dataBasis wal)) :
    (reopenIndexStep commit emit ctx img wal).val =
      ReopenResult.ready (rebuild emit roster
        (applyWalToTable checkpointTable (unappliedWal img.stamp.basis ctx.dataBasis wal))) := by
  have hDigestMatch : img.storedDigest = commit img.pages := by
    unfold validateRootStampAndCommit at hValid
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hValid
    exact hValid.1.1.1.1.1
  have hPagesEq : img.pages = rebuild emit roster checkpointTable := by
    apply hInj
    rw [← hDigestMatch, hCommitted]
  simp only [reopenIndexStep, TimeM.bind_val, TimeM.tick_val, TimeM.pure_val, hValid, ↓reduceIte,
    hPagesEq]
  rw [replayWalStep_val_equiv_rebuild emit roster hNodup checkpointTable _ hCov hWal]

/-- Idempotence over untruncated WAL prefixes: if a crash occurs after
    `ckptPublishIndexRoot` before `ckptTruncateWal`, replaying `applied ++ tail`
    yields the exact same reopen result AND step count as replaying `tail` alone. -/
theorem reopenIndex_idempotent_over_untruncated_wal {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (applied tail : List (WalRowDelta Row))
    (hApplied : ∀ e ∈ applied, e.basis ≤ img.stamp.basis)
    (hTail : ∀ e ∈ tail, img.stamp.basis < e.basis ∧ e.basis ≤ ctx.dataBasis) :
    reopenIndexStep commit emit ctx img (applied ++ tail) =
      reopenIndexStep commit emit ctx img tail := by
  have hEq1 := unappliedWal_drops_applied_prefix img.stamp.basis ctx.dataBasis applied tail hApplied hTail
  have hEq2 : unappliedWal img.stamp.basis ctx.dataBasis tail = tail := by
    simpa using unappliedWal_drops_applied_prefix img.stamp.basis ctx.dataBasis [] tail
      (fun _ h => nomatch h) hTail
  unfold reopenIndexStep
  rw [hEq1, hEq2]

/-- Arch Law 18 corruption recovery: any commitment mismatch discards the
    derived index and transitions to `ReopenResult.rebuilding`. -/
theorem reopenIndex_rebuilds_on_corruption {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row))
    (hCorrupt : img.storedDigest ≠ commit img.pages) :
    (reopenIndexStep commit emit ctx img wal).val = ReopenResult.rebuilding := by
  simp [reopenIndexStep, validateRootStampAndCommit, hCorrupt]

/-- Arch Law 18 stamp-mismatch recovery: any mismatch in `branchIncarnation`,
    `domainIdentity`, or `domainVersion` discards the derived index and
    transitions to `ReopenResult.rebuilding`. -/
theorem reopenIndex_rebuilds_on_stamp_mismatch {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row))
    (hMismatch : img.stamp.branchIncarnation ≠ ctx.expectedIncarnation ∨
                 img.stamp.domainIdentity ≠ ctx.expectedDomainId ∨
                 img.stamp.domainVersion ≠ ctx.expectedDomainVersion) :
    (reopenIndexStep commit emit ctx img wal).val = ReopenResult.rebuilding := by
  rcases hMismatch with hInc | hId | hVer
  · simp [reopenIndexStep, validateRootStampAndCommit, hInc]
  · simp [reopenIndexStep, validateRootStampAndCommit, hId]
  · simp [reopenIndexStep, validateRootStampAndCommit, hVer]

/-- Arch Law 18 ahead-of-authority recovery: if a split-checkpoint crash leaves
    `indexBasis > dataBasis`, cold reopen discards the derived index and
    transitions to `ReopenResult.rebuilding` (never serving phantom postings). -/
theorem reopenIndex_rebuilds_on_ahead_of_authority {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row))
    (hAhead : img.stamp.basis > ctx.dataBasis) :
    (reopenIndexStep commit emit ctx img wal).val = ReopenResult.rebuilding := by
  have hNotLe : ¬ (img.stamp.basis ≤ ctx.dataBasis) := by omega
  simp [reopenIndexStep, validateRootStampAndCommit, hNotLe]

/-- Abstract count of root admission and replay operations. Hashing and page
    decoding are separate physical work. -/
theorem reopenIndex_steps_bound {Row : Type}
    (commit : OrderedPostingIndex → Digest)
    (emit : Row → RowPostings) (ctx : AuthorityContext)
    (img : PersistedRoot) (wal : List (WalRowDelta Row)) :
    (reopenIndexStep commit emit ctx img wal).steps ≤
      1 + walDeltaSteps emit (unappliedWal img.stamp.basis ctx.dataBasis wal) := by
  simp only [reopenIndexStep, TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val]
  cases validateRootStampAndCommit commit ctx img with
  | true =>
      simp only [↓reduceIte, TimeM.bind_steps, TimeM.pure_steps, replayWalStep_steps]
      omega
  | false =>
      simp only [Bool.false_eq_true, ↓reduceIte, TimeM.pure_steps]
      omega

/-- Negative witness: skipping unapplied WAL delta on reopen (or accepting an
    out-of-sync index root without rebuilding) diverges from authoritative rows. -/
theorem skipping_wal_on_reopen_diverges :
    let emit : RowPostings → RowPostings := id
    let roster : List RowId := [1]
    let checkpointTable : Table RowPostings := fun _ => none
    let wal : List (WalRowDelta RowPostings) :=
      [{ basis := 1, row := 1, beforeRow := none, afterRow := some [(7, 3)] }]
    rebuild emit roster checkpointTable ≠
      rebuild emit roster (applyWalToTable checkpointTable wal) := by
  dsimp only
  intro hEq
  have h1 := congrArg (fun idx => lookupPosting idx 7 1) hEq
  simp [rebuild, applyWalToTable, Table.update, emitCanonical, canonicalizeEmit,
    insertCanonical, insertPostingEntry, lookupPosting] at h1

theorem foreign_lineage_refused (commit : OrderedPostingIndex → Digest)
    (ctx : AuthorityContext) (img : PersistedRoot)
    (foreign : img.stamp.branchLineage ≠ ctx.expectedLineage) :
    validateRootStampAndCommit commit ctx img = false := by
  simp [validateRootStampAndCommit, foreign]

def maxPageBytes : Nat := 64 * 1024

def appendBounded (encoded incoming : Nat) : Option Nat :=
  if incoming > maxPageBytes - encoded then none else some (encoded + incoming)

theorem bounded_append_keeps_wire_limit (encoded incoming output : Nat)
    (admitted : encoded ≤ maxPageBytes)
    (appended : appendBounded encoded incoming = some output) : output ≤ maxPageBytes := by
  unfold appendBounded at appended
  split at appended
  · simp at appended
  · simp at appended
    omega

/-- The decoder must consume the whole body after decoding the committed number of blocks. -/
def admitsPostingPage (page : PostingPage) (availableHeaders bytes remaining : Nat)
    (computedDigest : Digest) : Bool :=
  decide (0 < page.blocks ∧ page.blocks ≤ availableHeaders ∧ bytes ≤ maxPageBytes ∧
    computedDigest = page.bodyDigest ∧ remaining = 0)

theorem packed_page_rejects_unclaimed_bytes (page : PostingPage) (availableHeaders bytes remaining : Nat)
    (trailing : remaining ≠ 0) : admitsPostingPage page availableHeaders bytes remaining page.bodyDigest = false := by
  simp [admitsPostingPage, trailing]

end ManagedMultikeyIndex.PersistedPages
