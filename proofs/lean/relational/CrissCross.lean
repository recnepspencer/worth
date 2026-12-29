import FieldMerge

/-
Merges over a criss-crossed history, for field rows, relation edges, the
lineage records of persistent names, and the derived outputs above them.

Two branches that each merged the other have several best common ancestors.
A key is decided against each of them: a side that kept a base's cell yields
to the other, two changed sides conflict, except that two lineage records
that differ only in when the name was retired, or in the scopes of a live
holder, are one record. The bases must agree on the outcome. Where they do
not, the key is a conflict a caller settles by side, again except for two
records that are one. Edges are stored as two rows, and derived outputs are
never merged but computed from the merged rows.

On decisions, for any list of bases:

* `bases_in_any_order`: the outcome depends on which commits are bases, not
  on their order or on how often one is listed.
* `one_base_is_the_three_way_rule`: with one base this is
  `FieldMerge.mergeField`.
* `swapping_sides_settles_alike`: merging the other way round settles the
  same keys, on the same cell up to the two exceptions above.
* `precedence_never_picks`: no structural change of a name is dropped for
  another: two records are one or they conflict.

On every history that commits and merges can build:

* `every_merge_has_bases`, `bases_are_common`, `bases_cover_every_ancestor`:
  a merge's bases are common ancestors, there is one at least, and every
  common ancestor lies below one.
* `nothing_is_dropped_silently`: where the sides differ and nobody chose, the
  side that lost changed nothing since any base, or holds the same record.
* `stamps_stay_sound`: along ancestry one stamp at one key is one cell, so
  comparing stamps with a base is comparing cells, merges of merges included.
* `unvisited_keys_are_settled`: a key on which neither side differs from a
  base needs no visit.
* `links_stay_whole`: both rows of an edge are there, or neither is.
* `outputs_follow_the_merged_rows`: the outputs at every commit are those its
  own rows derive.

`deciding_by_one_base_reverts_work`, `an_older_ancestor_invents_a_conflict`,
`retirements_need_precedence_first`, `halves_settled_apart_break_a_link` and
`merging_outputs_goes_stale` show that each rule is needed.

Conformance: each row of `crissVector` is `[kind, root, left, right, target,
source, choice, conflict, merged, output]`. From `root` two branches take
`left` and `right`, each merges the other and keeps its own side, then they
move to `target` and `source` and merge. Kind 0 is a field, 1 an edge, 2 a
name. crates/worth-home/tests/suite/criss_cross_vectors.rs replays each row
through the branches of a home.
-/

/- Assumptions & Code-Path Map
System guarantee: merging over several best common ancestors loses no change
silently (`nothing_is_dropped_silently`), does not depend on their order
(`bases_in_any_order`), keeps the stamp comparison sound
(`stamps_stay_sound`), keeps edges whole (`links_stay_whole`) and leaves the
outputs the merged rows derive (`outputs_follow_the_merged_rows`).

Assumptions:
  A1 A branch merge's bases are all maximal common ancestors:
     `maximal_common_ancestors` (crates/worth-merge/src/history/lca_walker.rs),
     Verus-proved there and read by crates/worth-relational/src/git/history.rs.
     `bases` computes the same set from stored ancestor lists.
  A2 A merge decides every key either side changed since any base:
     `merge_inputs` (crates/worth-home/src/merge_inputs.rs). That the row
     tree's diff finds them all is TreeDiff.lean.
  A3 One key is decided by `MergeSides::resolve`
     (crates/worth-relational/src/git/decision.rs): `against` is its decision
     on one base and `headed` the test that all bases agree,
     `check_all_bases_agree`
     (crates/worth-merge/src/algebra/reconciler/all_bases.rs).
  A4 Two lineage records are compared by `resolve_lineage`
     (crates/worth-relational/src/naming/precedence.rs) and
     `only_holder_scopes` (crates/worth-relational/src/git/placement.rs).
     `Record.lineage` stands for the parents, successors and birth inputs.
  A5 A merge commit writes each merged key at its own clock, above both
     heads' clocks, unless it may keep the target's atom: `keeps_target`
     (crates/worth-relational/src/git/decision.rs).
  A6 A commit writes both rows of an edge, and choices that settle the two
     apart are refused: `Error::DanglingReference`
     (crates/worth-relational/src/error/mod.rs). `Paired` is that condition
     on writes and on choices.
  A7 Merged rows hold no derived output; the seal computes them:
     crates/worth-home/src/merging.rs. That settling incrementally gives what
     `derive` gives is
     proofs/lean/composition/relational_signal/RouteWriteSets.lean.
  Reachability: `criss_vector_conforms` runs real criss-crosses, each with two
  bases, over fields, edges and names, both with and without a conflict.

Modeled Rust paths: crates/worth-relational/src/git/decision.rs (`resolve`,
  `agreement`, `decide`, `auto_resolve`, `keeps_target`),
  crates/worth-relational/src/git/laws.rs (`agree`, `kept`),
  crates/worth-relational/src/naming/precedence.rs (`resolve_lineage`,
  `matches_landing`), crates/worth-merge/src/algebra/naming.rs
  (`decide_naming`), crates/worth-home/src/merge_inputs.rs (`merge_inputs`).

Unmodeled Rust paths: the aspect laws other than ThreeWay, whose agreement
  over bases is Verus-proved in worth-merge and tested by
  crates/worth-home/tests/suite/criss_cross_laws.rs; moves between partitions
  (crates/worth-relational/src/git/placement.rs, tested by
  crates/worth-home/tests/suite/criss_cross_names.rs); typed splits
  (TypedSplit.lean) and the holder index
  (crates/worth-relational/src/git/holders.rs); deletes that cascade;
  cherry-picks, reverts and adoptions, which have one base; disclosure and
  manual approval.

Rust witnesses:
  crates/worth-home/tests/suite/criss_cross_vectors.rs::fields_edges_and_names_merge_across_a_criss_cross_as_the_lean_model_records
  crates/worth-home/tests/suite/criss_cross_laws.rs::equal_counts_over_bases_that_differ_on_the_counter_refuse_on_disagreement
  crates/worth-home/tests/suite/criss_cross_laws.rs::an_additive_set_one_side_kept_merges_to_the_other_across_a_criss_cross
  crates/worth-home/tests/suite/criss_cross_names.rs::a_name_both_branches_retired_stays_retired_across_a_criss_cross
  crates/worth-home/tests/suite/criss_cross_names.rs::a_name_follows_the_scope_chosen_for_its_holder_across_a_criss_cross
-/

namespace CrissCross

open FieldMerge (Side threeWay mergeField)

/-! ## Rows -/

/-- What last happened to a name. -/
inductive Op where
  | create | preserve | split | merge | retire | restore
  deriving DecidableEq, Repr

structure Record where
  op : Op
  live : Bool
  holder : Nat
  lineage : Nat
  scopes : Nat
  /-- The clock of the commit that last retired the name. -/
  retired : Nat
  deriving DecidableEq, Repr

inductive Cell where
  | value (v : Nat)
  | linked
  | name (record : Record)
  deriving DecidableEq, Repr

/-- A row: a field, either row of an edge, or a name's lineage record. -/
inductive Key where
  | field (n : Nat)
  | linkOut (n : Nat)
  | linkIn (n : Nat)
  | name (n : Nat)
  deriving DecidableEq, Repr

structure Atom where
  stamp : Nat
  cell : Cell
  deriving DecidableEq, Repr

abbrev Rows := Key → Option Atom
abbrev Cells := Key → Option Cell

def cellOf (atom : Option Atom) : Option Cell := atom.map (·.cell)

def cells (rows : Rows) : Cells := fun k => cellOf (rows k)

/-! ## Two records of one name -/

inductive Naming where
  | keep | carry | reconcile | conflict
  deriving DecidableEq, Repr

def Op.structural : Op → Bool
  | .preserve => false
  | _ => true

def decideNaming (target source same targetAmends sourceAmends : Bool) : Naming :=
  if same then .reconcile
  else if target && (source || sourceAmends) || source && targetAmends then .conflict
  else if source then .carry
  else if target then .keep
  else .reconcile

def verdictOf (t s : Record) : Naming :=
  decideNaming t.op.structural s.op.structural
    (decide (t.op = s.op ∧ t.live = s.live ∧ t.lineage = s.lineage))
    (!t.op.structural) (!s.op.structural)

/-- Equal once the clocks of two current retirements are. -/
def sameLanding (t s : Record) : Bool :=
  decide (t = if t.live then s else { s with retired := t.retired })

/-- Live records that differ in nothing but their holder's scopes. -/
def onlyScopes (t s : Record) : Bool :=
  decide (t ≠ s ∧ t.live = true ∧ { t with scopes := s.scopes } = s)

/-- One base's outcome for a key. -/
inductive Verdict where
  | target | source | conflict
  deriving DecidableEq, Repr

def precedence (t s : Option Cell) : Verdict :=
  match t, s with
  | some (.name t), some (.name s) =>
    if onlyScopes t s then .target
    else match verdictOf t s with
      | .keep => .target
      | .carry => .source
      | .reconcile => if sameLanding t s then .target else .conflict
      | .conflict => .conflict
  | _, _ => .conflict

/-- What settles two changed sides when nobody chose. -/
def auto (k : Key) (t s : Option Cell) : Verdict :=
  match k with
  | .name _ => precedence t s
  | _ => .conflict

/-! ## One key against its bases -/

/-- A side kept a base's row: one stamp is one write, else compare cells. -/
def kept (b x : Option Atom) : Bool :=
  match b, x with
  | some b, some x => decide (b.stamp = x.stamp) || decide (b.cell = x.cell)
  | none, none => true
  | _, _ => false

def chosen : Side → Verdict
  | .target => .target
  | .source => .source

def against (choice : Option Side) (k : Key) (t s b : Option Atom) : Verdict :=
  if kept b s then .target
  else if kept b t then .source
  else match choice with
    | some side => chosen side
    | none => auto k (cellOf t) (cellOf s)

/-- The verdict every base gives, if they give one. -/
def headed : List Verdict → Option Verdict
  | [] => none
  | v :: rest => if rest.all (fun w => decide (w = v)) then some v else none

inductive Outcome where
  | merged (cell : Option Cell)
  | conflict
  deriving DecidableEq, Repr

def take (v : Verdict) (t s : Option Atom) : Outcome :=
  match v with
  | .target => .merged (cellOf t)
  | .source => .merged (cellOf s)
  | .conflict => .conflict

/-- The bases disagree: precedence, else the caller's side, else a conflict. -/
def disagreed (choice : Option Side) (k : Key) (t s : Option Atom) : Outcome :=
  match auto k (cellOf t) (cellOf s), choice with
  | .conflict, none => .conflict
  | .conflict, some side => take (chosen side) t s
  | v, _ => take v t s

def mergeKey (choice : Option Side) (k : Key) (bases : List (Option Atom))
    (t s : Option Atom) : Outcome :=
  if cellOf t = cellOf s then .merged (cellOf t)
  else match headed (bases.map (against choice k t s)) with
    | some v => take v t s
    | none => disagreed choice k t s

/-! ## Order and number of bases -/

theorem headed_iff (vs : List Verdict) (v : Verdict) :
    headed vs = some v ↔ vs ≠ [] ∧ ∀ w ∈ vs, w = v := by
  cases vs with
  | nil => simp [headed]
  | cons u rest =>
    simp only [headed, List.all_eq_true, decide_eq_true_eq]
    constructor
    · intro h
      split at h
      · rename_i all
        injection h with h
        subst h
        exact ⟨by simp, fun w hw => (List.mem_cons.mp hw).elim id (all w)⟩
      · cases h
    · intro ⟨_, all⟩
      have hu := all u List.mem_cons_self
      subst hu
      rw [ite_eq_left]
      intro w hw
      exact all w (List.mem_cons_of_mem _ hw)

theorem headed_congr {vs ws : List Verdict} (same : ∀ v, v ∈ vs ↔ v ∈ ws) :
    headed vs = headed ws := by
  have none_of : ∀ {xs ys : List Verdict}, (∀ v, v ∈ xs ↔ v ∈ ys) → xs ≠ [] → ys ≠ [] := by
    intro xs ys h ne e
    subst e
    exact ne (List.eq_nil_iff_forall_not_mem.mpr fun v hv => by simpa using (h v).mp hv)
  apply Option.ext
  intro v
  rw [headed_iff, headed_iff]
  exact ⟨fun ⟨ne, h⟩ => ⟨none_of same ne, fun w hw => h w ((same w).mpr hw)⟩,
    fun ⟨ne, h⟩ => ⟨none_of (fun v => (same v).symm) ne, fun w hw => h w ((same w).mp hw)⟩⟩

/-- Only which atoms the bases hold counts, not their order or number. -/
theorem bases_in_any_order (choice : Option Side) (k : Key) (t s : Option Atom)
    (bases bases' : List (Option Atom)) (same : ∀ b, b ∈ bases ↔ b ∈ bases') :
    mergeKey choice k bases t s = mergeKey choice k bases' t s := by
  have : headed (bases.map (against choice k t s)) = headed (bases'.map (against choice k t s)) := by
    apply headed_congr
    intro v
    simp only [List.mem_map]
    exact ⟨fun ⟨b, hb, e⟩ => ⟨b, (same b).mp hb, e⟩, fun ⟨b, hb, e⟩ => ⟨b, (same b).mpr hb, e⟩⟩
  simp only [mergeKey, this]

/-! ## Stamps against cells -/

/-- One stamp on both is one cell. -/
def StampSound (b x : Option Atom) : Prop :=
  ∀ ab ax, b = some ab → x = some ax → ab.stamp = ax.stamp → ab.cell = ax.cell

theorem kept_iff {b x : Option Atom} (sound : StampSound b x) :
    kept b x = true ↔ cellOf b = cellOf x := by
  cases b <;> cases x <;> simp [kept, cellOf]
  rename_i b x
  exact sound b x rfl rfl

/-- With one base and no name, the three-way rule of `FieldMerge`. -/
theorem one_base_is_the_three_way_rule (code : Option Cell → FieldMerge.Cell)
    (exact_code : ∀ x y, code x = code y → x = y)
    (choice : Option Side) (n : Nat) (b t s : Option Atom)
    (hs : StampSound b s) (ht : StampSound b t) :
    (match mergeKey choice (.field n) [b] t s with
      | .merged c => FieldMerge.Outcome.merged (code c)
      | .conflict => .conflict) =
      mergeField choice (code (cellOf b)) (code (cellOf t)) (code (cellOf s)) := by
  have code_iff : ∀ x y, (code x = code y) = (x = y) := fun x y =>
    propext ⟨exact_code x y, fun e => e ▸ rfl⟩
  have ks := kept_iff hs
  have kt := kept_iff ht
  by_cases ets : cellOf t = cellOf s
  · simp only [mergeKey, ets, ite_true, mergeField, threeWay, code_iff]
    split <;> rename_i o side h1 <;> split at h1 <;> simp_all
  · by_cases hbs : cellOf b = cellOf s
    · simp [mergeKey, ets, headed, against, ks.mpr hbs, take, mergeField, threeWay, hbs]
    · have ns : kept b s = false := by
        cases h : kept b s with
        | false => rfl
        | true => exact absurd (ks.mp h) hbs
      by_cases hbt : cellOf b = cellOf t
      · simp [mergeKey, ets, headed, against, ns, kt.mpr hbt, take, mergeField, threeWay,
          code_iff, hbt]
      · have nt : kept b t = false := by
          cases h : kept b t with
          | false => rfl
          | true => exact absurd (kt.mp h) hbt
        cases choice with
        | none => simp [mergeKey, ets, headed, against, ns, nt, auto, take, mergeField, threeWay,
            code_iff, hbs, hbt]
        | some side => cases side <;> simp [mergeKey, ets, headed, against, ns, nt, chosen, take,
            mergeField, threeWay, code_iff, hbs, hbt, FieldMerge.pick]

/-! ## Records -/

/-- The two records a merge takes for one. -/
def alike (t s : Option Cell) : Prop :=
  ∃ a b, t = some (.name a) ∧ s = some (.name b) ∧ (sameLanding a b = true ∨ onlyScopes a b = true)

/-- An operation is structural or amends, so precedence never has a lone
structural side to prefer. -/
theorem verdict_cases (a b : Record) : verdictOf a b = .reconcile ∨ verdictOf a b = .conflict := by
  unfold verdictOf
  generalize decide (a.op = b.op ∧ a.live = b.live ∧ a.lineage = b.lineage) = same
  cases a.op.structural <;> cases b.op.structural <;> cases same <;> simp [decideNaming]

/-- Two records are one, or they conflict: a structural change is never kept
or carried over another silently. -/
theorem precedence_never_picks (t s : Option Cell) :
    precedence t s = .conflict ∨ (precedence t s = .target ∧ alike t s) := by
  unfold precedence
  split
  · rename_i a b
    by_cases scopes : onlyScopes a b = true
    · exact Or.inr ⟨by simp [scopes], a, b, rfl, rfl, Or.inr scopes⟩
    · by_cases landing : sameLanding a b = true
      · simp only [scopes, landing]
        rcases verdict_cases a b with h | h <;> rw [h]
        · exact Or.inr ⟨rfl, a, b, rfl, rfl, Or.inl landing⟩
        · exact Or.inl rfl
      · rcases verdict_cases a b with h | h <;> simp [scopes, landing, h]
  · exact Or.inl rfl

theorem auto_never_picks (k : Key) (t s : Option Cell) :
    auto k t s = .conflict ∨ (auto k t s = .target ∧ alike t s) := by
  cases k
  case name => exact precedence_never_picks t s
  all_goals exact Or.inl rfl

theorem same_landing_comm (a b : Record) : sameLanding a b = sameLanding b a := by
  obtain ⟨_, al, _, _, _, _⟩ := a
  obtain ⟨_, bl, _, _, _, _⟩ := b
  unfold sameLanding
  apply decide_eq_decide.mpr
  cases al <;> cases bl <;> simp <;> constructor <;> intro h <;> simp_all

theorem only_scopes_comm (a b : Record) : onlyScopes a b = onlyScopes b a := by
  obtain ⟨_, al, _, _, _, _⟩ := a
  obtain ⟨_, bl, _, _, _, _⟩ := b
  unfold onlyScopes
  apply decide_eq_decide.mpr
  cases al <;> cases bl <;> simp <;> constructor <;> rintro ⟨h, rfl, rfl, rfl, rfl⟩ <;>
    simp_all [eq_comm]

theorem verdict_comm (a b : Record) (h : verdictOf a b = .reconcile) :
    verdictOf b a = .reconcile := by
  have same : decide (b.op = a.op ∧ b.live = a.live ∧ b.lineage = a.lineage) =
      decide (a.op = b.op ∧ a.live = b.live ∧ a.lineage = b.lineage) := by
    apply decide_eq_decide.mpr
    constructor <;> rintro ⟨x, y, z⟩ <;> exact ⟨x.symm, y.symm, z.symm⟩
  unfold verdictOf at *
  rw [same]
  revert h
  generalize decide (a.op = b.op ∧ a.live = b.live ∧ a.lineage = b.lineage) = same
  cases a.op.structural <;> cases b.op.structural <;> cases same <;> simp [decideNaming]

theorem auto_comm (k : Key) (t s : Option Cell) (h : auto k t s = .target) :
    auto k s t = .target := by
  cases k <;> simp only [auto] at h ⊢ <;> try cases h
  revert h
  unfold precedence
  split
  · rename_i a b
    simp only [only_scopes_comm b a]
    by_cases scopes : onlyScopes a b = true
    · simp [scopes]
    · simp only [scopes, same_landing_comm b a]
      cases v : verdictOf a b with
      | reconcile => rw [verdict_comm a b v]; exact id
      | conflict => intro h; cases h
      | keep => rcases verdict_cases a b with h | h <;> rw [v] at h <;> cases h
      | carry => intro h; cases h
  · intro h; cases h

/-! ## Nothing is lost between the sides -/

/-- What a key merged without a choice says about the side that lost. -/
theorem merged_without_choice {k : Key} {bases : List (Option Atom)} {t s : Option Atom}
    {c : Option Cell} (hs : ∀ b ∈ bases, StampSound b s) (ht : ∀ b ∈ bases, StampSound b t)
    (ne : cellOf t ≠ cellOf s) (h : mergeKey none k bases t s = .merged c) :
    (c = cellOf t ∧ ((∀ b ∈ bases, cellOf b = cellOf s) ∨ alike (cellOf t) (cellOf s))) ∨
      (c = cellOf s ∧ ∀ b ∈ bases, cellOf b = cellOf t) := by
  have same : auto k (cellOf t) (cellOf s) ≠ .conflict → alike (cellOf t) (cellOf s) := fun h =>
    (auto_never_picks k _ _).elim (fun e => absurd e h) (·.2)
  have never : auto k (cellOf t) (cellOf s) ≠ .source := fun e => by
    rcases auto_never_picks k (cellOf t) (cellOf s) with h | h
    · rw [e] at h; cases h
    · rw [e] at h; cases h.1
  simp only [mergeKey, ne, ite_false] at h
  split at h
  · rename_i v hv
    obtain ⟨_, all⟩ := (headed_iff _ _).mp hv
    have each : ∀ b ∈ bases, against none k t s b = v := fun b hb =>
      all _ (List.mem_map.mpr ⟨b, hb, rfl⟩)
    cases v with
    | target =>
      injection h with h
      refine Or.inl ⟨h.symm, ?_⟩
      by_cases one : alike (cellOf t) (cellOf s)
      · exact Or.inr one
      · refine Or.inl fun b hb => ?_
        have e := each b hb
        unfold against at e
        split at e
        · rename_i kb; exact (kept_iff (hs b hb)).mp kb
        · split at e
          · cases e
          · exact absurd (same (by simp only at e; rw [e]; simp)) one
    | source =>
      injection h with h
      refine Or.inr ⟨h.symm, fun b hb => ?_⟩
      have e := each b hb
      unfold against at e
      split at e
      · cases e
      · split at e
        · rename_i kb; exact (kept_iff (ht b hb)).mp kb
        · exact absurd e never
    | conflict => cases h
  · unfold disagreed at h
    split at h
    · cases h
    · rename_i e; cases e
    · rename_i v hv _ _
      cases v' : auto k (cellOf t) (cellOf s) with
      | target =>
        rw [v'] at h
        injection h with h
        exact Or.inl ⟨h.symm, Or.inr (same (by rw [v']; simp))⟩
      | source => exact absurd v' never
      | conflict => simp_all

def Verdict.flip : Verdict → Verdict
  | .target => .source
  | .source => .target
  | .conflict => .conflict

theorem against_flip {k : Key} {b t s : Option Atom} (hs : StampSound b s) (ht : StampSound b t)
    (ne : cellOf t ≠ cellOf s) (there : auto k (cellOf t) (cellOf s) = .conflict)
    (back : auto k (cellOf s) (cellOf t) = .conflict) :
    against none k s t b = (against none k t s b).flip := by
  have both : ¬ (kept b s = true ∧ kept b t = true) := fun ⟨x, y⟩ =>
    ne (((kept_iff ht).mp y).symm.trans ((kept_iff hs).mp x))
  unfold against
  cases x : kept b s <;> cases y : kept b t <;> simp_all [Verdict.flip]

/-- Merging the other way round settles the same keys alike. -/
theorem swapping_sides_settles_alike (k : Key) (bases : List (Option Atom)) (t s : Option Atom)
    (c : Option Cell) (hs : ∀ b ∈ bases, StampSound b s) (ht : ∀ b ∈ bases, StampSound b t)
    (h : mergeKey none k bases t s = .merged c) :
    ∃ c', mergeKey none k bases s t = .merged c' ∧ (c' = c ∨ alike c c') := by
  by_cases ne : cellOf t = cellOf s
  · simp only [mergeKey, ne, ite_true] at h ⊢
    injection h with h
    exact ⟨_, rfl, Or.inl h⟩
  have ne' : cellOf s ≠ cellOf t := fun e => ne e.symm
  by_cases one : auto k (cellOf t) (cellOf s) = .target
  · have back := auto_comm k _ _ one
    have pair : alike (cellOf t) (cellOf s) := by
      rcases auto_never_picks k (cellOf t) (cellOf s) with h | h
      · rw [one] at h; cases h
      · exact h.2
    have pair' : alike (cellOf s) (cellOf t) := by
      rcases auto_never_picks k (cellOf s) (cellOf t) with h | h
      · rw [back] at h; cases h
      · exact h.2
    have hc := merged_without_choice hs ht ne h
    have settled : ∃ c', mergeKey none k bases s t = .merged c' := by
      simp only [mergeKey, ne', ite_false]
      split
      · rename_i v hv
        cases v with
        | target => exact ⟨_, rfl⟩
        | source => exact ⟨_, rfl⟩
        | conflict =>
          obtain ⟨some_base, all⟩ := (headed_iff _ _).mp hv
          obtain ⟨b, hb⟩ := List.exists_mem_of_ne_nil bases (by simpa using some_base)
          have e := all _ (List.mem_map.mpr ⟨b, hb, rfl⟩)
          unfold against at e
          split at e
          · cases e
          · split at e
            · cases e
            · simp only [back] at e; cases e
      · simp only [disagreed, back]
        exact ⟨_, rfl⟩
    obtain ⟨c', hc'⟩ := settled
    refine ⟨c', hc', ?_⟩
    have hc'' := merged_without_choice ht hs ne' hc'
    rcases hc with ⟨rfl, _⟩ | ⟨rfl, _⟩ <;> rcases hc'' with ⟨rfl, _⟩ | ⟨rfl, _⟩
    · exact Or.inr pair
    · exact Or.inl rfl
    · exact Or.inl rfl
    · exact Or.inr pair'
  · have there : auto k (cellOf t) (cellOf s) = .conflict :=
      (auto_never_picks k _ _).elim id fun h => absurd h.1 one
    have back : auto k (cellOf s) (cellOf t) = .conflict :=
      (auto_never_picks k _ _).elim id fun h => absurd (auto_comm k _ _ h.1) one
    simp only [mergeKey, ne, ne', ite_false] at h ⊢
    split at h
    · rename_i v hv
      obtain ⟨some_base, all⟩ := (headed_iff _ _).mp hv
      have flipped : headed (bases.map (against none k s t)) = some v.flip := by
        refine (headed_iff _ _).mpr ⟨by simpa using some_base, fun w hw => ?_⟩
        obtain ⟨b, hb, e⟩ := List.mem_map.mp hw
        rw [← e, against_flip (hs b hb) (ht b hb) ne there back,
          all _ (List.mem_map.mpr ⟨b, hb, rfl⟩)]
      rw [flipped]
      refine ⟨c, ?_, Or.inl rfl⟩
      cases v <;> simp_all [take, Verdict.flip]
    · simp [disagreed, there] at h

/-! ## Histories -/

structure Commit where
  /-- The commit and every ancestor of it. -/
  before : List Nat
  clock : Nat
  rows : Rows
  outputs : Nat → Option Cell

/-- A commit's number is its place in the list. -/
abbrev History := List Commit

/-- What the derived outputs are, from the rows alone. -/
abbrev Derive := Cells → Nat → Option Cell

def before (h : History) (c : Nat) : List Nat := (h[c]?.map (·.before)).getD []
def clockAt (h : History) (c : Nat) : Nat := (h[c]?.map (·.clock)).getD 0
def atomAt (h : History) (c : Nat) (k : Key) : Option Atom := h[c]?.bind (·.rows k)

def common (h : History) (t s : Nat) : List Nat :=
  (before h t).filter fun c => decide (c ∈ before h s)

/-- The common ancestors below no other. -/
def bases (h : History) (t s : Nat) : List Nat :=
  (common h t s).filter fun b =>
    (common h t s).all fun c => decide (c = b) || !decide (b ∈ before h c)

def baseAtoms (h : History) (t s : Nat) (k : Key) : List (Option Atom) :=
  (bases h t s).map fun b => atomAt h b k

/-- Whether a side differs from a base: the keys a merge decides. -/
def visited (h : History) (t s : Nat) (k : Key) : Bool :=
  (baseAtoms h t s k).any fun b =>
    !decide (b = atomAt h t k) || !decide (b = atomAt h s k)

/-- Whether the target's atom may stay: it is the source's, or the source
holds the atom every base holds. -/
def keeps (bases : List (Option Atom)) (t s : Option Atom) : Bool :=
  decide (t = s) || bases.all fun b =>
    match b, s with
    | some b, some s => decide (b.stamp = s.stamp)
    | _, _ => false

def mergedAtom (clock : Nat) (bases : List (Option Atom)) (t s : Option Atom) :
    Outcome → Option Atom
  | .conflict => t
  | .merged c => if c = cellOf t ∧ keeps bases t s = true then t else c.map (⟨clock, ·⟩)

def write (derive : Derive) (h : History) (p clock : Nat) (edits : Key → Option (Option Cell)) :
    Commit :=
  let rows : Rows := fun k =>
    match edits k with
    | some c => c.map (⟨clock, ·⟩)
    | none => atomAt h p k
  ⟨h.length :: before h p, clock, rows, derive (cells rows)⟩

def merge (derive : Derive) (h : History) (t s clock : Nat) (choices : Key → Option Side) :
    Commit :=
  let rows : Rows := fun k =>
    if visited h t s k then
      mergedAtom clock (baseAtoms h t s k) (atomAt h t k) (atomAt h s k)
        (mergeKey (choices k) k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k))
    else atomAt h t k
  ⟨h.length :: (before h t ++ before h s), clock, rows, derive (cells rows)⟩

/-- Both rows of an edge are treated alike. -/
def Paired {α : Type} (f : Key → α) : Prop := ∀ n, f (.linkOut n) = f (.linkIn n)

def empty (derive : Derive) : Commit := ⟨[0], 0, fun _ => none, derive fun _ => none⟩

/-- Every history commits and merges can build. A merge may follow any other,
so histories criss-cross to any depth. -/
inductive Reachable (derive : Derive) : History → Prop
  | root : Reachable derive [empty derive]
  | write {h : History} {p clock : Nat} {edits : Key → Option (Option Cell)} :
      Reachable derive h → p < h.length → clockAt h p < clock → Paired edits →
      Reachable derive (h ++ [write derive h p clock edits])
  | merge {h : History} {t s clock : Nat} {choices : Key → Option Side} :
      Reachable derive h → t < h.length → s < h.length →
      clockAt h t < clock → clockAt h s < clock → Paired choices →
      (∀ k, visited h t s k = true →
        mergeKey (choices k) k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) ≠ .conflict) →
      Reachable derive (h ++ [merge derive h t s clock choices])

/-- `y` is no older than `x`, and has its cell if it has its stamp. -/
def Dom (x y : Atom) : Prop := x.stamp ≤ y.stamp ∧ (x.stamp = y.stamp → x.cell = y.cell)

structure Sound (derive : Derive) (h : History) : Prop where
  root : ∀ c, c < h.length → 0 ∈ before h c
  self : ∀ c, c < h.length → c ∈ before h c
  back : ∀ c x, x ∈ before h c → x ≤ c
  trans : ∀ a b c, a ∈ before h b → b ∈ before h c → a ∈ before h c
  rise : ∀ c x, x ∈ before h c → clockAt h x ≤ clockAt h c
  stamps : ∀ c k a, atomAt h c k = some a → a.stamp ≤ clockAt h c
  dom : ∀ k c x, x ∈ before h c → ∀ ax ac,
    atomAt h x k = some ax → atomAt h c k = some ac → Dom ax ac
  links : ∀ c, Paired (atomAt h c)
  outputs : ∀ (c : Nat) (cm : Commit), h[c]? = some cm → cm.outputs = derive (cells cm.rows)

section extend

variable {h : History} {cm : Commit}

theorem at_old {c : Nat} (lt : c < h.length) : (h ++ [cm])[c]? = h[c]? := by
  simp [List.getElem?_append_left lt]

theorem at_new : (h ++ [cm])[h.length]? = some cm := by simp

theorem at_beyond {c : Nat} (gt : h.length < c) : (h ++ [cm])[c]? = none := by
  apply List.getElem?_eq_none
  simp; omega

theorem before_lt {c x : Nat} (hx : x ∈ before h c) : c < h.length := by
  unfold before at hx
  cases e : h[c]? with
  | none => simp [e] at hx
  | some _ => exact (List.getElem?_eq_some_iff.mp e).1

/-- Adding a commit above sound parents keeps a history sound. -/
theorem sound_extend {derive : Derive} (sound : Sound derive h) (parents : List Nat)
    (some_parent : parents ≠ [])
    (hbefore : ∀ x, x ∈ cm.before ↔ x = h.length ∨ ∃ p ∈ parents, x ∈ before h p)
    (hparents : ∀ p ∈ parents, p < h.length ∧ clockAt h p < cm.clock)
    (hstamps : ∀ k a, cm.rows k = some a → a.stamp ≤ cm.clock)
    (hdom : ∀ k p, p ∈ parents → ∀ x, x ∈ before h p → ∀ ax ac,
      atomAt h x k = some ax → cm.rows k = some ac → Dom ax ac)
    (hlinks : Paired cm.rows) (houtputs : cm.outputs = derive (cells cm.rows)) :
    Sound derive (h ++ [cm]) := by
  have b_old : ∀ {c}, c < h.length → before (h ++ [cm]) c = before h c := fun lt => by
    simp [before, at_old lt]
  have b_new : before (h ++ [cm]) h.length = cm.before := by simp [before]
  have c_old : ∀ {c}, c < h.length → clockAt (h ++ [cm]) c = clockAt h c := fun lt => by
    simp [clockAt, at_old lt]
  have c_new : clockAt (h ++ [cm]) h.length = cm.clock := by simp [clockAt]
  have a_old : ∀ {c k}, c < h.length → atomAt (h ++ [cm]) c k = atomAt h c k := fun lt => by
    simp [atomAt, at_old lt]
  have a_new : ∀ {k}, atomAt (h ++ [cm]) h.length k = cm.rows k := by simp [atomAt]
  have place : ∀ {c}, c < (h ++ [cm]).length → c < h.length ∨ c = h.length := fun lt => by
    simp at lt; omega
  have up : ∀ {x p}, p ∈ parents → x ∈ before h p → x < h.length := fun hp hx =>
    Nat.lt_of_le_of_lt (sound.back _ _ hx) (hparents _ hp).1
  have inside : ∀ {c x}, x ∈ before (h ++ [cm]) c → c < h.length ∨ c = h.length := fun hx =>
    place (before_lt hx)
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro c lt
    rcases place lt with lt | rfl
    · rw [b_old lt]; exact sound.root c lt
    · rw [b_new]
      obtain ⟨p, hp⟩ := List.exists_mem_of_ne_nil parents some_parent
      exact (hbefore 0).mpr (Or.inr ⟨p, hp, sound.root p (hparents p hp).1⟩)
  · intro c lt
    rcases place lt with lt | rfl
    · rw [b_old lt]; exact sound.self c lt
    · rw [b_new]; exact (hbefore _).mpr (Or.inl rfl)
  · intro c x hx
    rcases inside hx with lt | rfl
    · rw [b_old lt] at hx; exact sound.back c x hx
    · rw [b_new] at hx
      rcases (hbefore x).mp hx with rfl | ⟨p, hp, hx⟩
      · exact Nat.le_refl _
      · exact Nat.le_of_lt (up hp hx)
  · intro a b c hab hbc
    rcases inside hbc with lt | rfl
    · rw [b_old lt] at hbc ⊢
      have : b < h.length := Nat.lt_of_le_of_lt (sound.back _ _ hbc) lt
      rw [b_old this] at hab
      exact sound.trans a b c hab hbc
    · rw [b_new] at hbc ⊢
      rcases (hbefore b).mp hbc with rfl | ⟨p, hp, hb⟩
      · rw [b_new] at hab; exact hab
      · rw [b_old (up hp hb)] at hab
        exact (hbefore a).mpr (Or.inr ⟨p, hp, sound.trans a b p hab hb⟩)
  · intro c x hx
    rcases inside hx with lt | rfl
    · rw [b_old lt] at hx
      rw [c_old lt, c_old (Nat.lt_of_le_of_lt (sound.back _ _ hx) lt)]
      exact sound.rise c x hx
    · rw [b_new] at hx
      rcases (hbefore x).mp hx with rfl | ⟨p, hp, hx⟩
      · exact Nat.le_refl _
      · rw [c_new, c_old (up hp hx)]
        exact Nat.le_of_lt (Nat.lt_of_le_of_lt (sound.rise p x hx) (hparents p hp).2)
  · intro c k a ha
    by_cases lt : c < h.length
    · rw [a_old lt] at ha; rw [c_old lt]; exact sound.stamps c k a ha
    · by_cases e : c = h.length
      · subst e; rw [a_new] at ha; rw [c_new]; exact hstamps k a ha
      · simp [atomAt, at_beyond (cm := cm) (show h.length < c by omega)] at ha
  · intro k c x hx ax ac hax hac
    rcases inside hx with lt | rfl
    · rw [b_old lt] at hx
      rw [a_old lt] at hac
      rw [a_old (Nat.lt_of_le_of_lt (sound.back _ _ hx) lt)] at hax
      exact sound.dom k c x hx ax ac hax hac
    · rw [b_new] at hx
      rw [a_new] at hac
      rcases (hbefore x).mp hx with rfl | ⟨p, hp, hx⟩
      · rw [a_new, hac] at hax
        injection hax with hax
        exact hax ▸ ⟨Nat.le_refl _, fun _ => rfl⟩
      · rw [a_old (up hp hx)] at hax
        exact hdom k p hp x hx ax ac hax hac
  · intro c n
    by_cases lt : c < h.length
    · rw [a_old lt, a_old lt]; exact sound.links c n
    · by_cases e : c = h.length
      · subst e; rw [a_new, a_new]; exact hlinks n
      · simp [atomAt, at_beyond (cm := cm) (show h.length < c by omega)]
  · intro c cm' hc
    by_cases lt : c < h.length
    · rw [at_old lt] at hc; exact sound.outputs c cm' hc
    · by_cases e : c = h.length
      · subst e; rw [at_new] at hc; injection hc with hc; exact hc ▸ houtputs
      · rw [at_beyond (show h.length < c by omega)] at hc; cases hc

end extend

/-! ## The bases of a merge -/

theorem mem_common {h : History} {t s c : Nat} :
    c ∈ common h t s ↔ c ∈ before h t ∧ c ∈ before h s := by
  simp [common]

theorem mem_bases {h : History} {t s b : Nat} :
    b ∈ bases h t s ↔ (b ∈ before h t ∧ b ∈ before h s) ∧
      ∀ c, c ∈ before h t → c ∈ before h s → c = b ∨ b ∉ before h c := by
  unfold bases
  rw [List.mem_filter, mem_common]
  simp only [List.all_eq_true, mem_common, Bool.or_eq_true, decide_eq_true_eq,
    Bool.not_eq_true', decide_eq_false_iff_not, and_imp]

/-- Every common ancestor lies below a base. -/
theorem covered {derive : Derive} {h : History} (sound : Sound derive h) {t s : Nat} :
    ∀ n c, t - c = n → c ∈ before h t → c ∈ before h s →
      ∃ b ∈ bases h t s, c ∈ before h b := by
  intro n
  induction n using Nat.strongRecOn with
  | ind n ih =>
    intro c hn hct hcs
    by_cases top : ∀ d, d ∈ before h t → d ∈ before h s → d = c ∨ c ∉ before h d
    · refine ⟨c, mem_bases.mpr ⟨⟨hct, hcs⟩, top⟩, sound.self c ?_⟩
      exact Nat.lt_of_le_of_lt (sound.back _ _ hct) (before_lt hct)
    · simp only [Classical.not_forall, not_or, Classical.not_not] at top
      obtain ⟨d, hdt, hds, ne, hcd⟩ := top
      have le := sound.back _ _ hcd
      have le' := sound.back _ _ hdt
      obtain ⟨b, hb, hdb⟩ := ih (t - d) (by omega) d rfl hdt hds
      exact ⟨b, hb, sound.trans c d b hcd hdb⟩

theorem base_exists {derive : Derive} {h : History} (sound : Sound derive h) {t s : Nat}
    (ht : t < h.length) (hs : s < h.length) : ∃ b, b ∈ bases h t s := by
  obtain ⟨b, hb, _⟩ := covered sound (t - 0) 0 rfl (sound.root t ht) (sound.root s hs)
  exact ⟨b, hb⟩

theorem base_sound {derive : Derive} {h : History} (sound : Sound derive h) {c x : Nat} (k : Key)
    (hx : x ∈ before h c) : StampSound (atomAt h x k) (atomAt h c k) :=
  fun ax ac hax hac e => (sound.dom k c x hx ax ac hax hac).2 e

theorem bases_stamp_sound {derive : Derive} {h : History} (sound : Sound derive h) (t s : Nat)
    (k : Key) : (∀ b ∈ baseAtoms h t s k, StampSound b (atomAt h s k)) ∧
      ∀ b ∈ baseAtoms h t s k, StampSound b (atomAt h t k) := by
  constructor <;> intro b hb <;> obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hb
  · exact base_sound sound k (mem_bases.mp hx).1.2
  · exact base_sound sound k (mem_bases.mp hx).1.1

/-! ## Commits and merges keep the history sound -/

theorem sound_root (derive : Derive) : Sound derive [empty derive] := by
  have b : ∀ c x, x ∈ before [empty derive] c → c = 0 ∧ x = 0 := by
    intro c x hx
    have lt := before_lt hx
    simp at lt
    subst lt
    simpa [before, empty] using hx
  have a : ∀ c k, atomAt [empty derive] c k = none := by
    intro c k
    cases c <;> simp [atomAt, empty]
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro c lt; simp at lt; subst lt; simp [before, empty]
  · intro c lt; simp at lt; subst lt; simp [before, empty]
  · intro c x hx; obtain ⟨rfl, rfl⟩ := b c x hx; exact Nat.le_refl _
  · intro x y c hxy hyc
    obtain ⟨rfl, rfl⟩ := b c y hyc
    exact hxy
  · intro c x hx; obtain ⟨rfl, rfl⟩ := b c x hx; exact Nat.le_refl _
  · intro c k x hx; rw [a] at hx; cases hx
  · intro k c x _ ax ac hax; rw [a] at hax; cases hax
  · intro c n; rw [a, a]
  · intro c cm hc
    cases c with
    | zero => simp at hc; subst hc; rfl
    | succ _ => simp at hc

theorem fresh_dom {derive : Derive} {h : History} (sound : Sound derive h) {p x clock : Nat}
    {k : Key} {ax : Atom} {cell : Cell} (lt : clockAt h p < clock) (hx : x ∈ before h p)
    (hax : atomAt h x k = some ax) : Dom ax ⟨clock, cell⟩ := by
  have below : ax.stamp < clock :=
    Nat.lt_of_le_of_lt (Nat.le_trans (sound.stamps x k ax hax) (sound.rise p x hx)) lt
  exact ⟨Nat.le_of_lt below, fun e => absurd e (Nat.ne_of_lt below)⟩

theorem sound_write {derive : Derive} {h : History} (sound : Sound derive h) {p clock : Nat}
    {edits : Key → Option (Option Cell)} (hp : p < h.length) (lt : clockAt h p < clock)
    (paired : Paired edits) : Sound derive (h ++ [write derive h p clock edits]) := by
  refine sound_extend sound [p] (by simp) ?_ ?_ ?_ ?_ ?_ rfl
  · intro x; simp [write]
  · intro q hq; simp at hq; subst hq; exact ⟨hp, lt⟩
  · intro k a ha
    simp only [write] at ha ⊢
    split at ha
    · rename_i c _
      cases c <;> simp at ha
      subst ha; exact Nat.le_refl _
    · exact Nat.le_of_lt (Nat.lt_of_le_of_lt (sound.stamps p k a ha) lt)
  · intro k q hq x hx ax ac hax hac
    simp at hq; subst hq
    simp only [write] at hac
    split at hac
    · rename_i c _
      cases c <;> simp at hac
      subst hac; exact fresh_dom sound lt hx hax
    · exact sound.dom k q x hx ax ac hax hac
  · intro n
    simp only [write]
    rw [paired n, sound.links p n]

/-- The merged atom continues both sides. -/
theorem merged_dom {derive : Derive} {h : History} (sound : Sound derive h) {t s clock : Nat}
    (ht : t < h.length) (hs : s < h.length) (lt_t : clockAt h t < clock)
    (lt_s : clockAt h s < clock) (k : Key) {o : Outcome} {ac : Atom} (settled : o ≠ .conflict)
    (hac : mergedAtom clock (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) o = some ac) :
    ac.stamp ≤ clock ∧
      (∀ x, x ∈ before h t → ∀ ax, atomAt h x k = some ax → Dom ax ac) ∧
      ∀ x, x ∈ before h s → ∀ ax, atomAt h x k = some ax → Dom ax ac := by
  cases o with
  | conflict => exact absurd rfl settled
  | merged c =>
    simp only [mergedAtom] at hac
    split at hac
    · rename_i cond
      refine ⟨Nat.le_of_lt (Nat.lt_of_le_of_lt (sound.stamps t k ac hac) lt_t),
        fun x hx ax hax => sound.dom k t x hx ax ac hax hac, fun x hx ax hax => ?_⟩
      have keep := cond.2
      simp only [keeps, Bool.or_eq_true, decide_eq_true_eq] at keep
      rcases keep with same | held
      · exact sound.dom k s x hx ax ac hax (same ▸ hac)
      · obtain ⟨b, hb⟩ := base_exists sound ht hs
        have at_b := List.all_eq_true.mp held _ (List.mem_map.mpr ⟨b, hb, rfl⟩)
        have hb := (mem_bases.mp hb).1
        cases eb : atomAt h b k with
        | none => rw [eb] at at_b; cases at_b
        | some ab =>
          cases es : atomAt h s k with
          | none => rw [eb, es] at at_b; cases at_b
          | some as =>
            rw [eb, es] at at_b
            have e := of_decide_eq_true at_b
            have xs := sound.dom k s x hx ax as hax es
            have bs := sound.dom k s b hb.2 ab as eb es
            have bt := sound.dom k t b hb.1 ab ac eb hac
            refine ⟨Nat.le_trans xs.1 (e ▸ bt.1), fun same => ?_⟩
            have up := xs.1
            have on := bt.1
            have x_s : ax.stamp = as.stamp := by omega
            have b_t : ab.stamp = ac.stamp := by omega
            rw [xs.2 x_s, ← bs.2 e, bt.2 b_t]
    · cases c with
      | none => simp at hac
      | some cell =>
        simp at hac
        subst hac
        exact ⟨Nat.le_refl _, fun x hx ax hax => fresh_dom sound lt_t hx hax,
          fun x hx ax hax => fresh_dom sound lt_s hx hax⟩

/-- A key no side changed since any base is the same on both. -/
theorem unvisited_same {derive : Derive} {h : History} (sound : Sound derive h) {t s : Nat}
    (ht : t < h.length) (hs : s < h.length) {k : Key} (no : visited h t s k = false) :
    atomAt h t k = atomAt h s k := by
  obtain ⟨b, hb⟩ := base_exists sound ht hs
  have := List.any_eq_false.mp no _ (List.mem_map.mpr ⟨b, hb, rfl⟩)
  simp only [Bool.or_eq_true, Bool.not_eq_true', decide_eq_false_iff_not, not_or,
    Classical.not_not] at this
  exact this.1.symm.trans this.2

theorem sound_merge {derive : Derive} {h : History} (sound : Sound derive h) {t s clock : Nat}
    {choices : Key → Option Side} (ht : t < h.length) (hs : s < h.length)
    (lt_t : clockAt h t < clock) (lt_s : clockAt h s < clock) (paired : Paired choices)
    (settled : ∀ k, visited h t s k = true →
      mergeKey (choices k) k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) ≠ .conflict) :
    Sound derive (h ++ [merge derive h t s clock choices]) := by
  refine sound_extend sound [t, s] (by simp) ?_ ?_ ?_ ?_ ?_ rfl
  · intro x; simp [merge]
  · intro q hq
    simp at hq
    rcases hq with rfl | rfl
    · exact ⟨ht, lt_t⟩
    · exact ⟨hs, lt_s⟩
  · intro k a ha
    simp only [merge] at ha ⊢
    split at ha
    · rename_i v
      exact (merged_dom sound ht hs lt_t lt_s k (settled k v) ha).1
    · exact Nat.le_of_lt (Nat.lt_of_le_of_lt (sound.stamps t k a ha) lt_t)
  · intro k q hq x hx ax ac hax hac
    simp only [merge] at hac
    simp at hq
    split at hac
    · rename_i v
      have both := (merged_dom sound ht hs lt_t lt_s k (settled k v) hac).2
      rcases hq with rfl | rfl
      · exact both.1 x hx ax hax
      · exact both.2 x hx ax hax
    · rename_i v
      rcases hq with rfl | rfl
      · exact sound.dom k q x hx ax ac hax hac
      · rw [unvisited_same sound ht hs (by simpa using v)] at hac
        exact sound.dom k q x hx ax ac hax hac
  · intro n
    have same : ∀ c, atomAt h c (.linkOut n) = atomAt h c (.linkIn n) := fun c => sound.links c n
    have b : baseAtoms h t s (.linkOut n) = baseAtoms h t s (.linkIn n) := by
      simp only [baseAtoms, same]
    have v : visited h t s (.linkOut n) = visited h t s (.linkIn n) := by
      simp only [visited, b, same]
    have m : ∀ choice bs a c, mergeKey choice (.linkOut n) bs a c =
        mergeKey choice (.linkIn n) bs a c := fun _ _ _ _ => rfl
    simp only [merge, v, b, same, paired n, m]

/-! ## What holds on every history -/

theorem sound {derive : Derive} {h : History} (reach : Reachable derive h) : Sound derive h := by
  induction reach with
  | root => exact sound_root derive
  | write _ hp lt paired ih => exact sound_write ih hp lt paired
  | merge _ ht hs lt_t lt_s paired settled ih =>
    exact sound_merge ih ht hs lt_t lt_s paired settled

theorem every_merge_has_bases {derive : Derive} {h : History} (reach : Reachable derive h)
    (t s : Nat) (ht : t < h.length) (hs : s < h.length) : bases h t s ≠ [] := by
  obtain ⟨b, hb⟩ := base_exists (sound reach) ht hs
  exact List.ne_nil_of_mem hb

theorem bases_are_common (h : History) (t s b : Nat) (hb : b ∈ bases h t s) :
    b ∈ before h t ∧ b ∈ before h s :=
  (mem_bases.mp hb).1

/-- No common ancestor is left out: what it holds, a base has built on. -/
theorem bases_cover_every_ancestor {derive : Derive} {h : History} (reach : Reachable derive h)
    (t s c : Nat) (ht : c ∈ before h t) (hs : c ∈ before h s) :
    ∃ b ∈ bases h t s, c ∈ before h b :=
  covered (sound reach) _ c rfl ht hs

theorem stamps_stay_sound {derive : Derive} {h : History} (reach : Reachable derive h)
    (k : Key) (c x : Nat) (hx : x ∈ before h c) (ax ac : Atom)
    (hax : atomAt h x k = some ax) (hac : atomAt h c k = some ac) :
    ax.stamp ≤ ac.stamp ∧ (ax.stamp = ac.stamp → ax.cell = ac.cell) :=
  (sound reach).dom k c x hx ax ac hax hac

theorem links_stay_whole {derive : Derive} {h : History} (reach : Reachable derive h) (c n : Nat) :
    atomAt h c (.linkOut n) = atomAt h c (.linkIn n) :=
  (sound reach).links c n

theorem outputs_follow_the_merged_rows {derive : Derive} {h : History}
    (reach : Reachable derive h) (c : Nat) (cm : Commit) (hc : h[c]? = some cm) :
    cm.outputs = derive (cells cm.rows) :=
  (sound reach).outputs c cm hc

/-- A key the merge passes over holds one atom on both sides, the target's
outcome had it been decided. -/
theorem unvisited_keys_are_settled {derive : Derive} {h : History} (reach : Reachable derive h)
    (t s : Nat) (ht : t < h.length) (hs : s < h.length) (k : Key) (choice : Option Side)
    (no : visited h t s k = false) :
    atomAt h t k = atomAt h s k ∧
      mergeKey choice k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) =
        .merged (cellOf (atomAt h t k)) := by
  have same := unvisited_same (sound reach) ht hs no
  exact ⟨same, by simp [mergeKey, same]⟩

theorem merged_cell (clock : Nat) (bases : List (Option Atom)) (t s : Option Atom)
    (c : Option Cell) : cellOf (mergedAtom clock bases t s (.merged c)) = c := by
  simp only [mergedAtom]
  split
  · rename_i h; exact h.1.symm
  · cases c <;> rfl

/-- Where the sides differ and nobody chose, the merge commit holds one
side's cell, and the other side changed nothing since any base or holds the
same record. -/
theorem nothing_is_dropped_silently {derive : Derive} {h : History} (reach : Reachable derive h)
    (t s clock : Nat) (choices : Key → Option Side) (k : Key) (ht : t < h.length)
    (hs : s < h.length) (unchosen : choices k = none)
    (settled : mergeKey none k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) ≠ .conflict)
    (ne : cellOf (atomAt h t k) ≠ cellOf (atomAt h s k)) :
    let m := cellOf ((merge derive h t s clock choices).rows k)
    (m = cellOf (atomAt h t k) ∧
        ((∀ b ∈ bases h t s, cellOf (atomAt h b k) = cellOf (atomAt h s k)) ∨
          alike (cellOf (atomAt h t k)) (cellOf (atomAt h s k)))) ∨
      (m = cellOf (atomAt h s k) ∧
        ∀ b ∈ bases h t s, cellOf (atomAt h b k) = cellOf (atomAt h t k)) := by
  have seen : visited h t s k = true := by
    cases v : visited h t s k with
    | true => rfl
    | false => exact absurd (congrArg cellOf (unvisited_same (sound reach) ht hs v)) ne
  have clean := bases_stamp_sound (sound reach) t s k
  simp only [merge, seen, ite_true, unchosen]
  cases e : mergeKey none k (baseAtoms h t s k) (atomAt h t k) (atomAt h s k) with
  | conflict => exact absurd e settled
  | merged c =>
    rw [merged_cell]
    rcases merged_without_choice clean.1 clean.2 ne e with ⟨rfl, lost⟩ | ⟨rfl, lost⟩
    · refine Or.inl ⟨rfl, lost.imp (fun all b hb => ?_) id⟩
      exact all _ (List.mem_map.mpr ⟨b, hb, rfl⟩)
    · exact Or.inr ⟨rfl, fun b hb => lost _ (List.mem_map.mpr ⟨b, hb, rfl⟩)⟩

/-! ## The criss-cross -/

/-- A choice settles every key. -/
theorem choosing_settles (side : Side) (k : Key) (bases : List (Option Atom))
    (t s : Option Atom) : mergeKey (some side) k bases t s ≠ .conflict := by
  simp only [mergeKey]
  split
  · simp
  · split
    · rename_i v hv
      obtain ⟨some_base, all⟩ := (headed_iff _ _).mp hv
      obtain ⟨b, hb⟩ := List.exists_mem_of_ne_nil bases (by simpa using some_base)
      rw [← all _ (List.mem_map.mpr ⟨b, hb, rfl⟩)]
      unfold against
      split
      · simp [take]
      · split
        · simp [take]
        · cases side <;> simp [chosen, take]
    · unfold disagreed
      cases auto k (cellOf t) (cellOf s) <;> cases side <;> simp [chosen, take]

/-- The rows a vector row is about. -/
def rowKeys : Nat → List Key
  | 0 => [.field 0]
  | 1 => [.linkOut 0, .linkIn 0]
  | _ => [.name 0]

/-- The cell a code stands for, written at `clock` over `was`. A retired
name keeps its last holder. -/
def encode (kind code clock : Nat) (was : Option Cell) : Option Cell :=
  match kind, code with
  | 0, 0 => none
  | 0, v => some (.value v)
  | 1, 0 => none
  | 1, _ => some .linked
  | _, 1 => some (.name ⟨.create, true, 1, 0, 1, 0⟩)
  | _, 2 => some (.name ⟨.preserve, true, 2, 0, 1, 0⟩)
  | _, _ => match was with
    | some (.name r) => some (.name { r with op := .retire, live := false, retired := clock })
    | _ => none

def decode : Option Cell → Nat
  | none => 0
  | some (.value v) => v
  | some .linked => 1
  | some (.name r) => if r.live then r.holder else 3

/-- One output: twice the field, 100 for the edge, 1000 while entity 1 holds
the name. -/
def outputsOf : Derive := fun rows n =>
  if n = 0 then
    some (.value (2 * decode (rows (.field 0)) + 100 * decode (rows (.linkOut 0)) +
      if decode (rows (.name 0)) = 1 then 1000 else 0))
  else none

/-- A commit of `code`, if the parent holds another, and of a field of its
own, so that it is never empty. -/
def edits (filler kind code clock : Nat) (held : Cells) : Key → Option (Option Cell) := fun k =>
  if k = .field filler then some (some (.value 1))
  else if k ∈ rowKeys kind ∧ decode (held k) ≠ code then some (encode kind code clock (held k))
  else none

def wrote (h : History) (p filler kind code : Nat) : History :=
  h ++ [write outputsOf h p (clockAt h p + 1)
    (edits filler kind code (clockAt h p + 1) fun k => cellOf (atomAt h p k))]

def joined (h : History) (t s : Nat) (side : Side) : History :=
  h ++ [merge outputsOf h t s (max (clockAt h t) (clockAt h s) + 1) fun _ => some side]

/-- Commit 1 holds `root`. Commits 3 and 4 are the branches' own changes, the
left one later by a commit; 5 and 6 merge them, each keeping its own side;
7 and 8 move on. -/
def crossed (kind root left right target source : Nat) : History :=
  let h := wrote [empty outputsOf] 0 1 kind root
  let h := wrote h 1 2 kind root
  let h := wrote h 2 3 kind left
  let h := wrote h 1 4 kind right
  let h := joined h 3 4 .target
  let h := joined h 4 3 .target
  let h := wrote h 5 5 kind target
  wrote h 6 6 kind source

theorem wrote_reachable {h : History} (reach : Reachable outputsOf h) {p filler kind code : Nat}
    (hp : p < h.length) : Reachable outputsOf (wrote h p filler kind code) := by
  refine .write reach hp (Nat.lt_succ_self _) fun n => ?_
  have same := links_stay_whole reach p n
  have among : (Key.linkOut n ∈ rowKeys kind) = (Key.linkIn n ∈ rowKeys kind) := by
    unfold rowKeys
    split <;> simp
  simp [edits, same, among]

theorem joined_reachable {h : History} (reach : Reachable outputsOf h) {t s : Nat} {side : Side}
    (ht : t < h.length) (hs : s < h.length) : Reachable outputsOf (joined h t s side) :=
  .merge reach ht hs (by omega) (by omega) (fun _ => rfl) fun k _ => choosing_settles side k _ _ _

/-- Commits and merges build every criss-cross the vector runs. -/
theorem crossed_is_reachable (kind root left right target source : Nat) :
    Reachable outputsOf (crossed kind root left right target source) ∧
      (crossed kind root left right target source).length = 9 := by
  have hw : ∀ (h : History) p f k c, (wrote h p f k c).length = h.length + 1 := by simp [wrote]
  have hj : ∀ (h : History) t s side, (joined h t s side).length = h.length + 1 := by simp [joined]
  have h0 : Reachable outputsOf [empty outputsOf] := .root
  constructor
  · unfold crossed
    refine wrote_reachable (wrote_reachable (joined_reachable (joined_reachable (wrote_reachable
      (wrote_reachable (wrote_reachable (wrote_reachable h0 ?_) ?_) ?_) ?_) ?_ ?_) ?_ ?_) ?_) ?_
      <;> simp [hw, hj]
  · simp [crossed, hw, hj]

/-! ## Every rule is needed -/

/-- Commit 1 writes the field, commit 2 writes it again, and one of two
branches from there writes it once more. -/
def forked : History :=
  let h := wrote [empty outputsOf] 0 1 0 5
  let h := wrote h 1 2 0 6
  let h := wrote h 2 3 0 6
  wrote h 2 4 0 7

/-- Left kept 6 over 7 and right 7 over 6. Asking one base only, the merge
reverts whichever choice was made on the other side of that base. -/
theorem deciding_by_one_base_reverts_work :
    let h := crossed 0 5 6 7 6 7
    let at_k := mergeKey none (.field 0)
    let (t, s) := (atomAt h 7 (.field 0), atomAt h 8 (.field 0))
    bases h 7 8 = [3, 4] ∧ cellOf t = some (.value 6) ∧ cellOf s = some (.value 7) ∧
      at_k [atomAt h 3 (.field 0)] t s = .merged (some (.value 7)) ∧
      at_k [atomAt h 4 (.field 0)] t s = .merged (some (.value 6)) ∧
      at_k (baseAtoms h 7 8 (.field 0)) t s = .conflict := by decide

/-- An ancestor below a base holds a cell both sides have left behind. -/
theorem an_older_ancestor_invents_a_conflict :
    bases forked 3 4 = [2] ∧ 1 ∈ common forked 3 4 ∧
      mergeKey none (.field 0) ([2].map fun b => atomAt forked b (.field 0))
        (atomAt forked 3 (.field 0)) (atomAt forked 4 (.field 0)) = .merged (some (.value 7)) ∧
      mergeKey none (.field 0) ([2, 1].map fun b => atomAt forked b (.field 0))
        (atomAt forked 3 (.field 0)) (atomAt forked 4 (.field 0)) = .conflict := by decide

/-- Both branches retired one name and merged each other. Each base kept one
side's record and not the other's, so the bases disagree; only comparing the
records shows there is nothing to choose. -/
theorem retirements_need_precedence_first :
    let h := crossed 2 1 3 3 3 3
    let (t, s) := (atomAt h 7 (.name 0), atomAt h 8 (.name 0))
    cellOf t ≠ cellOf s ∧
      headed ((baseAtoms h 7 8 (.name 0)).map (against none (.name 0) t s)) = none ∧
      mergeKey none (.name 0) (baseAtoms h 7 8 (.name 0)) t s = .merged (cellOf t) := by decide

/-- An edge conflicts across a criss-cross alone, and choices that settle its
two rows apart leave half of it. -/
theorem halves_settled_apart_break_a_link :
    let h := crossed 1 0 1 0 1 0
    let rows := (merge outputsOf h 7 8 9 fun k =>
      some (if k = .linkOut 0 then .target else .source)).rows
    mergeKey none (.linkOut 0) (baseAtoms h 7 8 (.linkOut 0))
        (atomAt h 7 (.linkOut 0)) (atomAt h 8 (.linkOut 0)) = .conflict ∧
      cellOf (rows (.linkOut 0)) = some .linked ∧ cellOf (rows (.linkIn 0)) = none := by decide

/-- The sum of two fields. -/
def sumOf : Derive := fun rows n =>
  if n = 0 then some (.value (decode (rows (.field 0)) + decode (rows (.field 1)))) else none

/-- Each branch adds one to another field. Both hold the sum 1, so merging
the outputs settles on 1, while the merged rows sum to 2. -/
theorem merging_outputs_goes_stale :
    let set (n : Nat) : Key → Option (Option Cell) := fun k =>
      if k = .field n then some (some (.value 1)) else none
    let h := [empty sumOf]
    let h := h ++ [write sumOf h 0 1 (set 0)]
    let h := h ++ [write sumOf h 0 1 (set 1)]
    let out (c : Nat) : Option Atom := h[c]?.bind fun cm => (cm.outputs 0).map (⟨cm.clock, ·⟩)
    let merged := merge sumOf h 1 2 2 fun _ => none
    mergeKey none (.field 9) ((bases h 1 2).map out) (out 1) (out 2) =
        .merged (some (.value 1)) ∧
      merged.outputs 0 = some (.value 2) := by decide

/-! ## Conformance -/

/-- The outcome of merging commit 8 into 7, choosing `side` where asked:
whether it was asked, the merged code, and the output. -/
def settledAs (kind root left right target source : Nat) (side : Side) : List Nat :=
  let h := crossed kind root left right target source
  let asked := (rowKeys kind).any fun k => decide
    (mergeKey none k (baseAtoms h 7 8 k) (atomAt h 7 k) (atomAt h 8 k) = .conflict)
  let m := merge outputsOf h 7 8 (max (clockAt h 7) (clockAt h 8) + 1) fun k =>
    if asked ∧ k ∈ rowKeys kind then some side else none
  [if asked then 1 else 0, ((rowKeys kind).map fun k => decode (cellOf (m.rows k))).headD 0,
    decode (m.outputs 0)]

def conforms : List Nat → Bool
  | [kind, root, left, right, target, source, choice, conflict, merged, output] =>
    decide (settledAs kind root left right target source
      (if choice = 1 then .target else .source) = [conflict, merged, output])
  | _ => false

def crissVector : List Nat := [
  0, 5, 6, 7, 6, 7, 1, 1, 6, 12,
  0, 5, 6, 7, 6, 7, 2, 1, 7, 14,
  0, 5, 6, 7, 7, 6, 1, 1, 7, 14,
  0, 5, 6, 7, 7, 6, 2, 1, 6, 12,
  0, 5, 6, 7, 8, 7, 1, 1, 8, 16,
  0, 5, 6, 7, 8, 7, 2, 1, 7, 14,
  0, 5, 6, 7, 6, 8, 1, 1, 6, 12,
  0, 5, 6, 7, 6, 8, 2, 1, 8, 16,
  0, 5, 6, 7, 8, 9, 1, 1, 8, 16,
  0, 5, 6, 7, 8, 9, 2, 1, 9, 18,
  0, 5, 6, 7, 8, 8, 1, 0, 8, 16,
  0, 5, 6, 5, 8, 6, 1, 1, 8, 16,
  0, 5, 6, 5, 8, 6, 2, 1, 6, 12,
  0, 5, 5, 6, 6, 8, 1, 1, 6, 12,
  0, 5, 5, 6, 6, 8, 2, 1, 8, 16,
  0, 5, 6, 5, 5, 6, 1, 1, 5, 10,
  0, 5, 6, 5, 5, 6, 2, 1, 6, 12,
  0, 0, 5, 6, 5, 6, 1, 1, 5, 10,
  0, 0, 5, 6, 5, 6, 2, 1, 6, 12,
  0, 0, 5, 0, 7, 5, 1, 1, 7, 14,
  0, 0, 5, 0, 7, 5, 2, 1, 5, 10,
  0, 5, 5, 5, 6, 5, 1, 0, 6, 12,
  0, 5, 5, 5, 5, 6, 1, 0, 6, 12,
  0, 5, 5, 5, 6, 7, 1, 1, 6, 12,
  0, 5, 5, 5, 6, 7, 2, 1, 7, 14,
  1, 0, 1, 0, 1, 0, 1, 1, 1, 100,
  1, 0, 1, 0, 1, 0, 2, 1, 0, 0,
  1, 0, 1, 0, 0, 1, 1, 1, 0, 0,
  1, 0, 1, 0, 0, 1, 2, 1, 1, 100,
  1, 1, 0, 1, 1, 0, 1, 1, 1, 100,
  1, 1, 0, 1, 1, 0, 2, 1, 0, 0,
  1, 0, 1, 1, 0, 1, 1, 0, 0, 0,
  1, 0, 1, 1, 1, 0, 1, 0, 0, 0,
  1, 1, 0, 0, 1, 0, 1, 0, 1, 100,
  1, 1, 0, 0, 0, 1, 1, 0, 1, 100,
  1, 0, 0, 0, 1, 0, 1, 0, 1, 100,
  1, 0, 0, 0, 1, 1, 1, 0, 1, 100,
  2, 1, 3, 3, 3, 3, 1, 0, 3, 0,
  2, 1, 1, 1, 3, 3, 1, 0, 3, 0,
  2, 1, 3, 1, 3, 3, 1, 0, 3, 0,
  2, 1, 2, 1, 2, 2, 1, 0, 2, 0,
  2, 1, 1, 1, 3, 1, 1, 0, 3, 0,
  2, 1, 1, 1, 1, 2, 1, 0, 2, 0,
  2, 1, 1, 1, 2, 3, 1, 1, 2, 0,
  2, 1, 1, 1, 2, 3, 2, 1, 3, 0,
  2, 1, 1, 1, 3, 2, 1, 1, 3, 0,
  2, 1, 1, 1, 3, 2, 2, 1, 2, 0,
  2, 1, 2, 1, 3, 2, 1, 1, 3, 0,
  2, 1, 2, 1, 3, 2, 2, 1, 2, 0,
  2, 1, 2, 1, 2, 3, 1, 1, 2, 0,
  2, 1, 2, 1, 2, 3, 2, 1, 3, 0,
  2, 1, 2, 2, 2, 3, 1, 0, 3, 0,
  2, 1, 2, 2, 2, 2, 1, 0, 2, 0,
  2, 1, 2, 3, 3, 3, 1, 1, 3, 0,
  2, 1, 2, 3, 3, 3, 2, 1, 3, 0,
  2, 1, 2, 3, 2, 3, 1, 1, 2, 0,
  2, 1, 2, 3, 2, 3, 2, 1, 3, 0,
  2, 1, 3, 2, 3, 3, 1, 1, 3, 0,
  2, 1, 1, 1, 1, 1, 1, 0, 1, 1000]

theorem criss_vector_conforms :
    (FieldMerge.rows 10 crissVector).all conforms = true := by decide +kernel

end CrissCross
