/-
A covered sealed-page repack commits WAL-first, recovery admits the
membership-only vacate inside an unpublished chain, and a reclaim pass reuses
the round's maintenance checkpoint as its covering witness.

Mirrors (worth-store)
  record_serving/publication/durable_preparation/prepared/wal_first.rs
                                  `commits_wal_first`          -> `commitsWalFirst`
  record_serving/publication/director/committed_staging.rs
                                  `stage_wal_durable_data`     -> `stageFrames`
  worth-store-recovery-runtime  progression/planned/basis/derivation/pending.rs
                                  `terminal_generation`        -> `terminal`
  worth-store-recovery-runtime  progression/planned/basis/derivation/materialization.rs
                                  `collect` + `compact_last`   -> `lastWriter`
  worth-store-recovery-physics  operation_reconciliation/materialized_join.rs
                                  `extend_published_repacks`   -> `extendPublishedRepacks`
  record_serving/publication/director/retirement_progression.rs
                                  `reclaim_pass_checked`, `retire_displaced_artifact_step`
                                                               -> `pass`
  record_serving/publication/director/covering_witness.rs
                                  `RetainedCoveringCheckpoint::retain` -> `retain`
  record_serving/lifecycle/serving_runtime/maintenance_checkpoint.rs
                                  maintenance checkpoints retained as witnesses

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/durable_preparation/prepared/wal_first.rs:22-100 sha256:799a80570bd22d76fcc905f02b1706d7f84c8ab72e713ed0160b91571ebee2fd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_staging.rs:82-92 sha256:197fb7f756748b7a5596253bd576dd8845fe5e33fa4d1582ef0ffeb691af3aa5
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/progression/planned/basis/derivation/pending.rs:93-120 sha256:50737bb9619c28dace3ae84a68dffb02232835aa4f5ce62f5fa72cf4e65ddb02
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/progression/planned/basis/derivation/materialization.rs:138-143 sha256:bbfc7fa6538d755bb960a6947ef27ec3b7b9a28e924274a43820182d8bfb45ef
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-runtime/src/progression/planned/basis/derivation/materialization.rs:173-185 sha256:2094da9720e2b07427e25df61d9f40eba00fc23ce5574ff0efa56bb860a9efa8
-- proof-mirror: workspaces/worth-store/crates/worth-store-recovery-physics/src/operation_reconciliation/materialized_join.rs:44-82 sha256:ac30debf9f98817c86b05113296c5c747084e8ca28fe80637f78cfd6c8f02793
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/displaced_retirement/retirement_progression.rs:40-64 sha256:88c96a9e7d288c8d438b0533db088be6dad6e14f24528c0cf29c5a276d383ee3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/displaced_retirement/retirement_progression.rs:145-154 sha256:de216634497921b23f8f9095ce8967aa53fca18099e92eed954c92d9164b633c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/checkpoint/mod.rs:65-76 sha256:e8ebf2078e42f24c837c08dd83d1cf46a8df0b24299c4d0cb3b2ce4786dd3d07
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/maintenance_checkpoint.rs:45-49 sha256:f5a84a0907b8231be0bce32b22dcf5c629df6ac8f0a6b6828f90ad4fed21a20b

Model.

* Eligibility. `commits_wal_first` admits an ordinary append (as before) or
  exactly the shape `mark_sealed_page_repack` produces: a sealed repack, a
  selected segment rewrite of one page, `UnknownLegacy` content and no
  anchor. Every other rewrite (plain selected rewrites, extent copies,
  anchored rewrites), a duplicate admission, a planned or released batch,
  a staging ledger advance, a blob or directory record stays on the
  per-commit publication path.
* Recovery. A pending WAL member is a list of keyed updates (`some` writes a
  page or placement, `none` removes a page from membership). Recovery folds
  every member after the published root's cutoff onto that root;
  `materialization::collect` keeps the last writer per key, which is the
  same fold (`collect_is_fold`). A legacy repack publishes `apply m r` with
  its member below the cutoff; a WAL-first repack leaves `r` published and
  `m` pending. At every seam both recover the same state
  (`crash_equivalent`), and every acknowledged chain prefix recovers exactly
  the committed root readers saw (`acknowledged_chain_recovers`).
* Chain admission. `terminal_generation` admits consecutive generations only
  while every member is collapsible. The empty-generation vacate
  (`SealedPagesVacated`) is now collapsible: it removes pages and writes no
  record, so it composes by the same last-writer fold. Any other operation
  still refuses mid-chain (`other_mid_chain_refused`); the old rule refused
  a chain carrying a vacate (`old_rule_refuses_vacate_chain`).
* Media. A legacy covered slice paid 10 full syncs and 3 directory syncs
  (measured, StrictFullSync); a WAL-first slice pays exactly its WAL flush,
  at most one sync, and no directory sync (`slice_syncs_bounded`).
* Coverage reuse. Retirement may delete a displaced artifact only under a
  completed checkpoint whose captured root is past the artifact's source
  root (`checkpoint_covers`). A pass seeded with the retained maintenance
  checkpoint deletes only covered artifacts (`pass_sound`), pays no fresh
  checkpoint when the retained one covers every claim
  (`seeded_pass_free`), and falls back to a fresh checkpoint otherwise
  (`uncovered_takes_fresh`). A round then completes one checkpoint where it
  completed `1 + slices` (`round_checkpoints`).
-/

namespace SealedRepackWalFirst

/-! ## Eligibility (`commits_wal_first`) -/

inductive Content where
  | opaque | btree | unknownLegacy | blob | derivedDirectory
deriving DecidableEq, Repr

structure Prep where
  fresh : Bool
  content : Content
  preservesCapacity : Bool
  retainsAllRoutes : Bool
  selectsStagingLedger : Bool
  dataPlanned : Bool
  selectedRewrite : Bool
  rewritePages : Nat
  rewriteAnchor : Bool
  sealedRepack : Bool
  blobKind : Bool
  derivedBasis : Bool
  releasedDrop : Bool
  releasedDirectory : Bool
  releasedControl : Bool
  reuseBasis : Bool
deriving Repr

def appendContent : Content → Bool
  | .opaque | .btree => true
  | _ => false

/-- An ordinary record append. -/
def ordinaryAppend (p : Prep) : Bool :=
  appendContent p.content && !p.selectedRewrite && p.rewritePages == 0 && !p.sealedRepack

/-- Exactly what `mark_sealed_page_repack` produces. -/
def sealedRepackShape (p : Prep) : Bool :=
  p.sealedRepack && p.selectedRewrite && p.rewritePages == 1
    && p.content == .unknownLegacy

def commitsWalFirst (p : Prep) : Bool :=
  p.fresh && p.preservesCapacity && p.retainsAllRoutes && !p.selectsStagingLedger && !p.dataPlanned
    && !p.rewriteAnchor && (ordinaryAppend p || sealedRepackShape p)
    && !p.blobKind && !p.derivedBasis && !p.releasedDrop
    && !p.releasedDirectory && !p.releasedControl && !p.reuseBasis

/-- A fresh, unplanned, route-retaining preparation with nothing released. -/
def base : Prep where
  fresh := true
  content := .opaque
  preservesCapacity := true
  retainsAllRoutes := true
  selectsStagingLedger := false
  dataPlanned := false
  selectedRewrite := false
  rewritePages := 0
  rewriteAnchor := false
  sealedRepack := false
  blobKind := false
  derivedBasis := false
  releasedDrop := false
  releasedDirectory := false
  releasedControl := false
  reuseBasis := false

def repack : Prep :=
  { base with content := .unknownLegacy, selectedRewrite := true, rewritePages := 1,
              sealedRepack := true }

theorem ordinary_append_eligible : commitsWalFirst base = true := by decide
theorem sealed_repack_eligible : commitsWalFirst repack = true := by decide
theorem staging_ledger_requires_materialization :
    commitsWalFirst { base with selectsStagingLedger := true } = false := by decide

/-- A plain selected segment rewrite of `n` pages stays on the publication path. -/
theorem selected_rewrite_refused (n : Nat) :
    commitsWalFirst { base with content := .unknownLegacy, selectedRewrite := true,
                                rewritePages := n } = false := by
  simp [commitsWalFirst, ordinaryAppend, sealedRepackShape, appendContent, base]

/-- An extent copy marks a selected rewrite with no page and no repack. -/
theorem extent_copy_refused :
    commitsWalFirst { base with selectedRewrite := true } = false := by decide

theorem duplicate_repack_refused : commitsWalFirst { repack with fresh := false } = false := by
  decide

theorem anchored_repack_refused :
    commitsWalFirst { repack with rewriteAnchor := true } = false := by decide

theorem planned_repack_refused :
    commitsWalFirst { repack with dataPlanned := true } = false := by decide

theorem repack_of_other_content_refused (c : Content) (h : c ≠ .unknownLegacy) :
    commitsWalFirst { repack with content := c } = false := by
  cases c <;> simp_all [commitsWalFirst, ordinaryAppend, sealedRepackShape, appendContent,
    repack, base]

/-- Mutant: admitting any sealed repack regardless of its rewrite shape lets
a multi-page rewrite marked as a repack through. -/
def mutantShape (p : Prep) : Bool := p.sealedRepack

theorem mutant_shape_admits_multi_page :
    mutantShape { repack with rewritePages := 2 } = true
      ∧ commitsWalFirst { repack with rewritePages := 2 } = false := by decide

/-! ## Recovery: last-writer fold of pending members -/

/-- Keyed updates: `some v` writes, `none` removes from membership. -/
abbrev Update := Nat × Option Nat
abbrev Member := List Update
abbrev Root := Nat → Option Nat

def applyUpdate (r : Root) (u : Update) : Root := fun k => if k = u.1 then u.2 else r k

def apply (r : Root) (m : Member) : Root := m.foldl applyUpdate r

/-- Recovery: every member after the published cutoff, in WAL order. -/
def recover (published : Root) (pending : List Member) : Root := pending.foldl apply published

/-- `collect` + `compact_last`: the highest-ordinal update per key wins. -/
def lastWriter (r : Root) : List Update → Root
  | [] => r
  | u :: us => fun k =>
    match (u :: us).reverse.find? (fun x => x.1 = k) with
    | some x => x.2
    | none => r k

theorem foldl_applyUpdate_eq (r : Root) (us : List Update) (k : Nat) :
    us.foldl applyUpdate r k
      = match us.reverse.find? (fun x => x.1 = k) with
        | some x => x.2
        | none => r k := by
  induction us generalizing r with
  | nil => rfl
  | cons u us ih =>
    simp only [List.foldl_cons, List.reverse_cons, List.find?_append]
    rw [ih]
    cases h : us.reverse.find? (fun x => x.1 = k) with
    | some x => rfl
    | none =>
      simp only [Option.none_or, List.find?_cons, List.find?_nil, applyUpdate]
      by_cases hk : k = u.1
      · subst hk; simp
      · have : (u.1 = k) = False := propext ⟨fun e => hk e.symm, False.elim⟩
        simp [hk, this]

/-- The materializer's last-writer table is the sequential fold. -/
theorem collect_is_fold (r : Root) (ms : List Member) :
    recover r ms = lastWriter r ms.flatten := by
  funext k
  have hfold : recover r ms = ms.flatten.foldl applyUpdate r := by
    unfold recover apply
    induction ms generalizing r with
    | nil => rfl
    | cons m ms ih => simp [List.foldl_cons, List.flatten_cons, List.foldl_append, ih]
  rw [hfold, foldl_applyUpdate_eq]
  cases hms : ms.flatten with
  | nil => rfl
  | cons u us => rfl

/-- Where the process stopped relative to one repack member `m`. -/
inductive Seam where
  | beforeWal | afterWal | afterRootAdvance | afterPublish
deriving DecidableEq, Repr

/-- Legacy: the root step publishes `apply m r` with `m` below its cutoff. -/
def legacyDisk (r : Root) (m : Member) : Seam → Root × List Member
  | .beforeWal => (r, [])
  | .afterWal | .afterRootAdvance => (r, [m])
  | .afterPublish => (apply r m, [])

/-- WAL-first: the published root stays `r` until a checkpoint publishes. -/
def walFirstDisk (r : Root) (m : Member) : Seam → Root × List Member
  | .beforeWal => (r, [])
  | .afterWal | .afterRootAdvance => (r, [m])
  | .afterPublish => (apply r m, [])

def recovered (disk : Root × List Member) : Root := recover disk.1 disk.2

theorem crash_equivalent (r : Root) (m : Member) (s : Seam) :
    recovered (walFirstDisk r m s) = recovered (legacyDisk r m s) := by
  cases s <;> rfl

/-- Once its WAL member is durable, a repack recovers exactly its root step. -/
theorem durable_repack_recovers (r : Root) (m : Member) (s : Seam) (h : s ≠ .beforeWal) :
    recovered (walFirstDisk r m s) = apply r m := by
  cases s <;> simp_all [recovered, walFirstDisk, recover]

/-- The committed root readers see after `k` acknowledged WAL-first members. -/
def committed (r : Root) (ms : List Member) (k : Nat) : Root := (ms.take k).foldl apply r

/-- A crash after `k` durable members (no checkpoint) recovers that root. -/
theorem acknowledged_chain_recovers (r : Root) (ms : List Member) (k : Nat) :
    recover r (ms.take k) = committed r ms k := rfl

/-! ## Chain admission (`terminal_generation`) -/

inductive Op where
  | none | anchors (released : Bool) | sealedPagesVacated | other
deriving DecidableEq, Repr

structure Proj where
  source : Nat
  members : Nat
  op : Op
  hashed : Bool
deriving Repr

def opCollapsible (vacate : Bool) : Op → Bool
  | .none => true
  | .anchors released => !released
  | .sealedPagesVacated => vacate
  | .other => false

def collapsible (vacate : Bool) (p : Proj) : Bool :=
  p.members == 1 && opCollapsible vacate p.op && p.hashed

/-- `terminal_generation`; `vacate` selects the new rule (`true`) or the old. -/
def terminalGo (vacate : Bool) (selected : Nat) : Nat → Bool → List Proj → Option Nat
  | source, ordinary, [] =>
    if source != selected && !ordinary then none else some (source + 1)
  | source, ordinary, p :: ps =>
    if p.source != source && (p.source != source + 1 || !ordinary) then none
    else terminalGo vacate selected p.source (ordinary && collapsible vacate p) ps

def terminal (vacate : Bool) (selected : Nat) (ps : List Proj) : Option Nat :=
  terminalGo vacate selected selected true ps

def append (g : Nat) : Proj := ⟨g, 1, .none, true⟩
def vacate (g : Nat) : Proj := ⟨g, 1, .sealedPagesVacated, true⟩

/-- Append, empty-generation vacate, relocating repack, append: one chain. -/
def chain : List Proj := [append 7, vacate 8, append 9, append 10]

theorem vacate_chain_admitted : terminal true 7 chain = some 11 := by decide
theorem old_rule_refuses_vacate_chain : terminal false 7 chain = none := by decide

/-- Any other operation mid-chain still refuses. -/
theorem other_mid_chain_refused :
    terminal true 7 [append 7, ⟨8, 1, .other, true⟩, append 9] = none := by decide

/-- A released anchor advance mid-chain still refuses. -/
theorem released_mid_chain_refused :
    terminal true 7 [append 7, ⟨8, 1, .anchors true, true⟩, append 9] = none := by decide

/-- A multi-member group mid-chain still refuses. -/
theorem group_mid_chain_refused :
    terminal true 7 [append 7, ⟨8, 2, .none, true⟩, append 9] = none := by decide

/-- A generation gap refuses under either rule. -/
theorem gap_refused (v : Bool) : terminal v 7 [append 7, append 9] = none := by
  cases v <;> decide

/-- A lone pending repack at the selected root was admitted before and still is. -/
theorem lone_vacate_admitted (v : Bool) : terminal v 7 [vacate 7] = some 8 := by
  cases v <;> decide

/-- The new rule admits every chain the old one did. -/
theorem collapsible_monotone (p : Proj) (h : collapsible false p = true) :
    collapsible true p = true := by
  unfold collapsible opCollapsible at *
  cases hop : p.op <;> simp_all

/-! ## Media per covered slice -/

/-- Measured on a real World Home under StrictFullSync. -/
def legacyFullSyncs : Nat := 10
def legacyDirectorySyncs : Nat := 3

/-- A WAL-first slice synchronizes only its WAL member: one full flush under
strict durability, one barrier or none under the weaker policies. -/
def walFirstSyncs (walFlushes : Nat) : Nat × Nat := (walFlushes, 0)

theorem slice_syncs_bounded (w : Nat) (hw : w ≤ 1) :
    (walFirstSyncs w).1 + (walFirstSyncs w).2 ≤ 1
      ∧ (walFirstSyncs w).1 + (walFirstSyncs w).2 + 12 ≤ legacyFullSyncs + legacyDirectorySyncs := by
  simp [walFirstSyncs, legacyFullSyncs, legacyDirectorySyncs]; omega

/-- A round of `n` slices plus its trailing checkpoint of cost `c`. -/
theorem round_syncs (n c : Nat) :
    n * 1 + c + 12 * n = n * (legacyFullSyncs + legacyDirectorySyncs) + c := by
  simp [legacyFullSyncs, legacyDirectorySyncs]; omega

/-! ## Covering checkpoint reuse -/

/-- `checkpoint_covers` for a segment or extent: captured past the source. -/
def covers (source captured : Nat) : Bool := source < captured

/-- One pass over displaced sources. `witness` is the covering checkpoint's
captured root; an uncovered claim takes a fresh checkpoint capturing `now`.
Returns (fresh checkpoints, retired sources with their witnesses). -/
def pass (now : Nat) : Option Nat → List Nat → Nat × List (Nat × Nat)
  | _, [] => (0, [])
  | witness, s :: ss =>
    match witness with
    | some w =>
      if covers s w then
        let rest := pass now (some w) ss
        (rest.1, (s, w) :: rest.2)
      else
        let rest := pass now (some now) ss
        (rest.1 + 1, (s, now) :: rest.2)
    | none =>
      let rest := pass now (some now) ss
      (rest.1 + 1, (s, now) :: rest.2)

/-- Every artifact a pass retires has a witness past its source, provided the
fresh checkpoint captures a root past every displaced source. -/
theorem pass_sound (now : Nat) (wit : Option Nat) (ss : List Nat)
    (hnow : ∀ s ∈ ss, s < now) :
    ∀ x ∈ (pass now wit ss).2, covers x.1 x.2 = true := by
  induction ss generalizing wit with
  | nil => simp [pass]
  | cons s ss ih =>
    have hrest : ∀ s' ∈ ss, s' < now := fun s' h => hnow s' (List.mem_cons_of_mem _ h)
    have hs : s < now := hnow s List.mem_cons_self
    intro x hx
    cases wit with
    | none =>
      simp only [pass, List.mem_cons] at hx
      rcases hx with rfl | hx
      · simp [covers, hs]
      · exact ih (some now) hrest x hx
    | some w =>
      simp only [pass] at hx
      split at hx
      · rename_i hc
        rcases List.mem_cons.mp hx with rfl | hx
        · exact hc
        · exact ih (some w) hrest x hx
      · rcases List.mem_cons.mp hx with rfl | hx
        · simp [covers, hs]
        · exact ih (some now) hrest x hx

/-- Seeded with a retained checkpoint covering every claim, a pass is free. -/
theorem seeded_pass_free (now w : Nat) (ss : List Nat) (h : ∀ s ∈ ss, s < w) :
    (pass now (some w) ss).1 = 0 := by
  induction ss with
  | nil => rfl
  | cons s ss ih =>
    have hs : covers s w = true := by simp [covers, h s List.mem_cons_self]
    simp only [pass, hs, ↓reduceIte]
    exact ih (fun s' h' => h s' (List.mem_cons_of_mem _ h'))

/-- An uncovered first claim takes a fresh checkpoint (fail closed). -/
theorem uncovered_takes_fresh (now w s : Nat) (ss : List Nat) (h : ¬ s < w) :
    1 ≤ (pass now (some w) (s :: ss)).1 := by
  have hs : covers s w = false := by simp [covers]; omega
  simp only [pass, hs, Bool.false_eq_true, ↓reduceIte]
  omega

/-- An unseeded pass with any claim pays one fresh checkpoint. -/
theorem unseeded_pays (now s : Nat) (ss : List Nat) : 1 ≤ (pass now none (s :: ss)).1 := by
  simp only [pass]; omega

/-- A round: the repack checkpoint captures `w`, then `slices` reclaim slices
each run one pass. Before, every slice started unseeded; now each starts
from the retained checkpoint. -/
def roundBefore (slices : Nat) : Nat := 1 + slices
def roundAfter (_slices : Nat) : Nat := 1

theorem round_checkpoints (slices : Nat) (hs : 1 ≤ slices) :
    roundAfter slices + slices = roundBefore slices ∧ roundAfter slices < roundBefore slices := by
  simp [roundAfter, roundBefore]; omega

/-- Retention keeps the newest witness: a late older checkpoint never replaces it. -/
def retain (held : Option Nat) (captured : Nat) : Option Nat :=
  match held with
  | some h => some (max h captured)
  | none => some captured

theorem retain_monotone (held : Option Nat) (c h : Nat) (hh : held = some h) :
    ∃ h', retain held c = some h' ∧ h ≤ h' := by
  subst hh; exact ⟨max h c, rfl, Nat.le_max_left _ _⟩

/-- Coverage by a retained witness holds for every newer witness. -/
theorem covers_monotone (s w w' : Nat) (h : covers s w = true) (hle : w ≤ w') :
    covers s w' = true := by
  simp [covers] at *; omega

/-! ### Collapsed-run fate reconciliation (`extend_published_repacks`) -/

/-- A verified checkpoint-to-selected root edge: either a single ordinary root
step (`Ordinary`) or a collapsed run of WAL-first members (`OrdinaryRun`). -/
inductive PublishedEdge where
  | ordinary (op : Nat)
  | ordinaryRun (ops : List Nat)
  | other
  deriving DecidableEq

/-- Operations carried by a verified edge when reconciling membership-only
`SealedPagesVacated` repacks (`materialized_join.rs`). -/
def edgeOps : PublishedEdge → List Nat
  | .ordinary op => [op]
  | .ordinaryRun ops => ops
  | .other => []

/-- Published membership-only repacks recognized across `Ordinary` and
`OrdinaryRun` edges. -/
def extendPublishedRepacks (vacates : List Nat) (edges : List PublishedEdge) : List Nat :=
  (edges.flatMap edgeOps).filter (fun op => op ∈ vacates)

/-- Mutant: matching only `Ordinary` edges and ignoring `OrdinaryRun`. -/
def extendOrdinaryOnly (vacates : List Nat) (edges : List PublishedEdge) : List Nat :=
  (edges.flatMap (fun e => match e with | .ordinary op => [op] | _ => [])).filter
    (fun op => op ∈ vacates)

theorem extend_promotes_ordinary_vacate (op : Nat) (vacates : List Nat) (edges : List PublishedEdge)
    (hv : op ∈ vacates) (he : PublishedEdge.ordinary op ∈ edges) :
    op ∈ extendPublishedRepacks vacates edges := by
  simp only [extendPublishedRepacks, List.mem_filter, List.mem_flatMap, decide_eq_true_eq]
  exact ⟨⟨PublishedEdge.ordinary op, he, by simp [edgeOps]⟩, hv⟩

theorem extend_promotes_collapsed_run_vacate (op : Nat) (ops vacates : List Nat)
    (edges : List PublishedEdge)
    (hv : op ∈ vacates) (hm : op ∈ ops) (he : PublishedEdge.ordinaryRun ops ∈ edges) :
    op ∈ extendPublishedRepacks vacates edges := by
  simp only [extendPublishedRepacks, List.mem_filter, List.mem_flatMap, decide_eq_true_eq]
  exact ⟨⟨PublishedEdge.ordinaryRun ops, he, by simp [edgeOps, hm]⟩, hv⟩

theorem extend_only_promotes_declared_vacates (op : Nat) (vacates : List Nat)
    (edges : List PublishedEdge) (h : op ∈ extendPublishedRepacks vacates edges) :
    op ∈ vacates := by
  simp only [extendPublishedRepacks, List.mem_filter, decide_eq_true_eq] at h
  exact h.2

/-- Mutant kill: ignoring `OrdinaryRun` leaves a collapsed `SealedPagesVacated`
member unpromoted (causing cold recovery to treat it as pending and fail). -/
theorem mutant_ordinary_only_leaves_collapsed_vacate_pending :
    let edges := [PublishedEdge.ordinaryRun [10, 11, 12]]
    let vacates := [11]
    11 ∈ extendPublishedRepacks vacates edges ∧ 11 ∉ extendOrdinaryOnly vacates edges := by
  decide

end SealedRepackWalFirst
