/-
Why an indexed read may project only the index's candidates and still
answer exactly what a full disclosed scan answers.

`worth_relational::ReadView::ordered` and `::spatial` ask an index for the
rows whose stored field lies in the queried range. Those candidates are
chosen by stored values, hidden and withheld ones included. The read
(`ReadView::probe`) then projects rows through
`worth_authz::Disclosure::project` and keeps a row only when its disclosed
fields satisfy the predicate; a withheld field never matches. It projects
only the candidates when the field is `FieldPolicy::Open`, decided from the
schema alone (`ReadView::narrows`), and every row of the aspect otherwise;
which path runs never depends on a stored value.

The model is one indexed field per row; each row lies in a partition the
audience reads whole, or reads row by row with the row visible or not and
its sensitive fields granted or not. It proves:

* `probe_answers_full_scan`: the probe answers exactly the full scan of
  every row filtered on disclosed values, whether it narrowed or not;
* `narrowed_projects_candidates` / `fallback_projects_every_row`: it
  projects the candidates when it narrows, every row when it falls back;
* `narrowing_reads_no_withheld_field`: when it narrows, every visible row
  discloses the stored value the index chose it by, so the narrowing
  itself depends on no field the audience cannot see;
* `withheld_value_unobserved`: rows that disclose the same to the audience
  get the same answer and project the same number of rows, whatever their
  withheld values. Only on the narrowed, open path do hidden rows' values
  bear on how many rows are projected, never on the answer;
* `hidden_value_unobserved_in_answer`: rows that disclose the same get the
  same answer, whatever their hidden values too.

Conformance: `queryVector` lists four range queries over the rows `sample`
describes, and `answerVector` the answer size and the rows projected for
each. `courts/cad-graph-court/tests/suite/indexed_disclosure.rs` parses
both out of this file, builds the same rows in a real home and requires
`ReadView::ordered` to answer and project exactly as listed.
-/

/- Assumptions & Code-Path Map
System guarantee: an indexed read answers exactly the full disclosed scan and
its narrowing observes no withheld or hidden value in the answer
(`probe_answers_full_scan`, `withheld_value_unobserved`,
`hidden_value_unobserved_in_answer`).

Assumptions:
  A1 The read narrows only when the field is open, decided from the schema:
     `ReadView::narrows` (crates/worth-relational/src/view/query.rs).
  A2 Candidates are projected through disclosure and kept only when their
     disclosed fields match: `ReadView::probe`
     (crates/worth-relational/src/view/query.rs) over `Disclosure::project`
     (crates/worth-authz/src/disclosure/engine.rs).
  A3 The index returns exactly the rows whose stored value lies in the range:
     `every_history_keeps_the_index` and `a_probe_is_a_scan`
     (proofs/lean/relational/IndexFeed.lean), over the trees of worth-ptree.
  Reachability: `queryVector`/`answerVector` cover both the narrowed and the
  fallback path, replayed by
  courts/cad-graph-court/tests/suite/indexed_disclosure.rs.

Modeled Rust paths: crates/worth-relational/src/view/query.rs
  (ReadView::ordered, spatial, probe, narrows),
  crates/worth-relational/src/view/probe.rs (stab_fields, probe_fields,
  neighbor_fields, which narrow through the same ReadView::probe), and
  crates/worth-authz/src/disclosure/engine.rs (Disclosure::project).

Unmodeled Rust paths: how a spatial or interval tree finds what meets a probe
  (crates/worth-ptree/src/spatial.rs, crates/worth-ptree/src/interval.rs), whose
  answers courts/dst-court/tests/suite/index_corpus_dst.rs compares with a scan;
  text ranking (proofs/lean/relational/TextRanking.lean); multi-field predicates, the
  count of projected rows on the open narrowed path (stated as observable), and
  ordering.

Rust witnesses:
  courts/cad-graph-court/tests/suite/indexed_disclosure.rs::the_models_queries_answer_and_project_as_it_proves
  courts/dst-court/tests/suite/index_corpus_dst.rs::index_corpus_dst
-/

namespace IndexedDisclosureEquivalence

inductive Policy where
  | opn
  | sensitive
  deriving DecidableEq

/-- How the audience reads a row's partition. -/
inductive Access where
  /-- Every row carries every right the field needs. -/
  | whole
  /-- Each row is decided on its own: whether it is visible, and whether it
  grants the sensitive field. -/
  | perRow (visible granted : Bool)
  deriving DecidableEq

structure Row where
  id : Nat
  access : Access
  value : Nat
  deriving DecidableEq

/-- `Disclosure::project` of the indexed field: its stored value, or
nothing when the row is hidden or the field withheld. -/
def disclosed (p : Policy) (r : Row) : Option Nat :=
  match r.access with
  | .whole => some r.value
  | .perRow visible granted =>
    if visible && (p == .opn || granted) then some r.value else none

def visibleRow (r : Row) : Bool :=
  match r.access with
  | .whole => true
  | .perRow visible _ => visible

def inRange (lo hi v : Nat) : Bool := lo ≤ v && v ≤ hi

/-- The post-disclosure predicate: a withheld field never matches. -/
def admits (lo hi : Nat) : Option Nat → Bool
  | some v => inRange lo hi v
  | none => false

/-- Every row, projected and filtered on what it discloses. -/
def fullScan (p : Policy) (rows : List Row) (lo hi : Nat) : List Nat :=
  (rows.filter fun r => admits lo hi (disclosed p r)).map Row.id

/-- The index's candidates: rows whose stored value lies in range. -/
def candidates (rows : List Row) (lo hi : Nat) : List Row :=
  rows.filter fun r => inRange lo hi r.value

def isWhole (r : Row) : Bool := r.access == .whole

/-- `ReadView::narrows`: from the field's policy alone. -/
def narrows (p : Policy) : Bool := p == .opn

/-- Projects `scanned` and keeps what its disclosed values admit: the
answer and the rows projected. -/
def answer (p : Policy) (scanned : List Row) (lo hi : Nat) : List Nat × Nat :=
  ((scanned.filter fun r => admits lo hi (disclosed p r)).map Row.id, scanned.length)

/-- `ReadView::probe`. -/
def probe (p : Policy) (rows : List Row) (lo hi : Nat) : List Nat × Nat :=
  answer p (if narrows p then candidates rows lo hi else rows) lo hi

theorem disclosed_value {p : Policy} {r : Row} {v : Nat} (e : disclosed p r = some v) :
    v = r.value := by
  unfold disclosed at e
  split at e
  · cases e; rfl
  · split at e
    · cases e; rfl
    · cases e

theorem matched_in_range {p : Policy} {r : Row} {lo hi : Nat}
    (m : admits lo hi (disclosed p r) = true) : inRange lo hi r.value = true := by
  cases e : disclosed p r with
  | none => rw [e] at m; cases m
  | some v => rw [e] at m; rw [← disclosed_value e]; exact m

theorem probe_answers_full_scan (p : Policy) (rows : List Row) (lo hi : Nat) :
    (probe p rows lo hi).1 = fullScan p rows lo hi := by
  unfold probe answer fullScan
  split
  · unfold candidates
    rw [List.filter_filter]
    dsimp only
    congr 1
    apply List.filter_congr
    intro r _
    cases m : admits lo hi (disclosed p r)
    · simp
    · simp [matched_in_range m]
  · rfl

theorem narrowed_projects_candidates (p : Policy) (rows : List Row) (lo hi : Nat)
    (n : narrows p = true) :
    (probe p rows lo hi).2 = (candidates rows lo hi).length := by
  simp [probe, answer, n]

theorem fallback_projects_every_row (p : Policy) (rows : List Row) (lo hi : Nat)
    (n : narrows p = false) :
    (probe p rows lo hi).2 = rows.length := by
  simp [probe, answer, n]

theorem narrowing_reads_no_withheld_field (p : Policy) (r : Row)
    (n : narrows p = true) (vis : visibleRow r = true) : disclosed p r = some r.value := by
  have opn : p = .opn := by simpa [narrows] using n
  subst opn
  unfold disclosed
  unfold visibleRow at vis
  split
  · rfl
  · rename_i visible granted access
    rw [access] at vis
    simp [vis]

/-- Two row lists disclose the same to the audience, row by row. -/
def Alike (p : Policy) : List Row → List Row → Prop
  | [], [] => True
  | r :: rs, r' :: rs' => r.id = r'.id ∧ disclosed p r = disclosed p r' ∧ Alike p rs rs'
  | _, _ => False

theorem fullScan_alike (p : Policy) (lo hi : Nat) :
    ∀ (rows rows' : List Row), Alike p rows rows' → fullScan p rows lo hi = fullScan p rows' lo hi
  | [], [], _ => rfl
  | r :: rs, r' :: rs', ⟨same, seen, rest⟩ => by
    have ih := fullScan_alike p lo hi rs rs' rest
    unfold fullScan at ih ⊢
    simp only [List.filter_cons, seen]
    split <;> simp [same, ih]
  | [], _ :: _, a => a.elim
  | _ :: _, [], a => a.elim

theorem hidden_value_unobserved_in_answer (p : Policy) (lo hi : Nat) (rows rows' : List Row)
    (alike : Alike p rows rows') : (probe p rows lo hi).1 = (probe p rows' lo hi).1 := by
  rw [probe_answers_full_scan, probe_answers_full_scan]
  exact fullScan_alike p lo hi rows rows' alike

/-- Two row lists that disclose the same to the audience, row by row, and
differ only in withheld values: where the probe narrows, a hidden row keeps
its stored value. -/
def Withheld (p : Policy) : List Row → List Row → Prop
  | [], [] => True
  | r :: rs, r' :: rs' =>
    r.id = r'.id ∧ disclosed p r = disclosed p r' ∧
      (narrows p = true → visibleRow r = false → r.value = r'.value) ∧ Withheld p rs rs'
  | _, _ => False

theorem withheld_alike (p : Policy) :
    ∀ (rows rows' : List Row), Withheld p rows rows' → Alike p rows rows'
  | [], [], _ => trivial
  | _ :: rs, _ :: rs', ⟨same, seen, _, rest⟩ => ⟨same, seen, withheld_alike p rs rs' rest⟩
  | [], _ :: _, w => w.elim
  | _ :: _, [], w => w.elim

theorem withheld_length (p : Policy) :
    ∀ (rows rows' : List Row), Withheld p rows rows' → rows.length = rows'.length
  | [], [], _ => rfl
  | _ :: rs, _ :: rs', ⟨_, _, _, rest⟩ => by simp [withheld_length p rs rs' rest]
  | [], _ :: _, w => w.elim
  | _ :: _, [], w => w.elim

/-- On the open path a row's stored value is what it discloses, or, when
hidden, kept: either way both lists hold the same value. -/
theorem withheld_same_value {r r' : Row} (n : narrows .opn = true)
    (seen : disclosed .opn r = disclosed .opn r')
    (kept : narrows .opn = true → visibleRow r = false → r.value = r'.value) :
    r.value = r'.value := by
  cases v : visibleRow r
  · exact kept n v
  · have left := narrowing_reads_no_withheld_field .opn r n v
    cases v' : visibleRow r'
    · unfold disclosed visibleRow at *
      split at v' <;> split at left <;> simp_all
    · have right := narrowing_reads_no_withheld_field .opn r' n v'
      rw [left, right] at seen
      exact Option.some.inj seen

theorem withheld_candidates (lo hi : Nat) :
    ∀ (rows rows' : List Row), Withheld .opn rows rows' →
      (candidates rows lo hi).length = (candidates rows' lo hi).length
  | [], [], _ => rfl
  | r :: rs, r' :: rs', ⟨_, seen, kept, rest⟩ => by
    have ih := withheld_candidates lo hi rs rs' rest
    have same := withheld_same_value rfl seen kept
    unfold candidates at ih ⊢
    simp only [List.filter_cons, same]
    split <;> simp [ih]
  | [], _ :: _, w => w.elim
  | _ :: _, [], w => w.elim

theorem withheld_value_unobserved (p : Policy) (lo hi : Nat) (rows rows' : List Row)
    (withheld : Withheld p rows rows') : probe p rows lo hi = probe p rows' lo hi := by
  apply Prod.ext
  · exact hidden_value_unobserved_in_answer p lo hi rows rows' (withheld_alike p rows rows' withheld)
  · cases n : narrows p
    · rw [fallback_projects_every_row p rows lo hi n, fallback_projects_every_row p rows' lo hi n]
      exact withheld_length p rows rows' withheld
    · rw [narrowed_projects_candidates p rows lo hi n, narrowed_projects_candidates p rows' lo hi n]
      have opn : p = .opn := by simpa [narrows] using n
      subst opn
      exact withheld_candidates lo hi rows rows' withheld

/-! ### Conformance vector -/

/-- Four rows read whole at values 0..3 (ids 0..3), then four rows read row
by row at values 10..13 (ids 4..7), all visible, with the even ones
granting their sensitive field. -/
def sample : List Row :=
  (List.range 4).map (fun i => ⟨i, .whole, i⟩) ++
  (List.range 4).map (fun i => ⟨4 + i, .perRow true (i % 2 == 0), 10 + i⟩)

/-- `(policy, lo, hi)` per query; policy 0 is open, 1 sensitive. -/
def queryVector : Array Nat := #[0, 1, 2, 1, 1, 2, 1, 11, 12, 0, 11, 12]

def policyOf (n : Nat) : Policy := if n == 0 then .opn else .sensitive

def queries : List (Nat × Nat × Nat) := [(0, 1, 2), (1, 1, 2), (1, 11, 12), (0, 11, 12)]

theorem query_vector_conforms :
    (queries.flatMap fun q => [q.1, q.2.1, q.2.2]) = queryVector.toList := by
  decide

/-- Per query: the answer's size, then the rows projected. -/
def answerVector : Array Nat := #[2, 2, 2, 8, 1, 8, 2, 2]

theorem answer_vector_conforms :
    (queries.flatMap fun q =>
      let a := probe (policyOf q.1) sample q.2.1 q.2.2
      [a.1.length, a.2]) = answerVector.toList := by
  decide

end IndexedDisclosureEquivalence
