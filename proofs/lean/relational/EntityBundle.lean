/-
Why one branch entity's application aspects may share one row tree entry,
an `EntityBundle`, and still read, write and diff exactly as one row per
aspect.

`worth_relational`'s row space keeps a branch entity's application aspects
in one entry at its presence key, laid out as three parallel arrays: the
strictly ascending aspect ids, each aspect's stamp and each aspect's cell,
plus `newest`, the stamp of the bundle's last rewrite. Callers still read
and write by `(entity, aspect)`. This file proves that the bundle refines the
abstract partial map `aspect ⇀ (stamp × cell)` of one entity:

* `get_rewritten`: after a batch of writes (puts and removals, strictly
  ascending by aspect), every aspect reads as the batch's write of it, or,
  untouched, as before; a bundle left with no aspect reads as absent.
* `rewritten_wf`: a rewrite keeps the page invariants `EntityBundle::new`
  checks (shape, strictly ascending aspects, every stamp at most `newest`).
* `newest_covers_writes`: `newest` never falls, and reaches every write's
  stamp, a removal's included, so a removal moves the entry's stamp even
  when the removed aspect held the newest one.
* `diff_spec`: the per-aspect diff of two bundles reports exactly the
  aspects whose atom (stamp and cell) differs, with both atoms.

Conformance: `bundleVector` lists puts and removals on two entities with,
after each, the entity's two aspects as read, which of them `diff_from`
reports and which step's stamp is the entity's newest.
`crates/worth-home/tests/suite/formal_vectors.rs` replays the steps
through `Tx::put`/`Tx::remove` and requires production to read, diff and
stamp exactly as listed.
-/

/- Assumptions & Code-Path Map
System guarantee: a bundled entity reads, writes and diffs per aspect
exactly as the unbundled layout did (`get_rewritten`, `diff_spec`), its
page shape survives every rewrite (`rewritten_wf`), and its entry stamp
moves on every rewrite (`newest_covers_writes`).

Assumptions:
  A1 One batch's writes to one entity reach the bundle strictly ascending
     by aspect: `WAsc`. Production: a batch's changes come from one
     transaction's candidate, which holds each row once, and
     `RowSpace::write` sorts each entity's writes by aspect
     (crates/worth-relational/src/rows/write.rs); should a batch name an
     aspect twice, its dedup keeps the later write, as `edit_batch` does.
  A2 A bundle's aspects strictly ascend: `WF.ascending`, what
     `EntityBundle::new` checks for every bundle a page decodes. On such a
     list production's peeking merge (`EntityBundle::rewritten`) takes
     exactly the aspects below a write and drops at most the one equal to
     it, which `merge`'s filters state directly.
  A3 Atoms compare by stamp and cell: `Atom` equality. Production's
     `Atom::same` compares cells by pointer before by value, which only
     skips a comparison. Killed by the diff mutants that ignore the stamp
     or the cell.
  A4 Stamps are naturals and an absent bundle's `newest` is `0`, the least
     stamp: production's `Option<Stamp>` with `None` below every stamp.
  Reachability: `bundle_vector_conforms` evaluates the model on concrete
  writes by `decide`, with puts, re-puts and removals of the newest aspect.

Modeled Rust paths: crates/worth-relational/src/rows/bundle.rs
  (`EntityBundle::new`, `get`, `rewritten`, `bundle_diff`).

Unmodeled Rust paths: whether `aspects` is shared with the old bundle (an
  allocation choice, pinned by courts/cad-graph-court); binary search in
  `get` (a lookup on strictly ascending aspects); the row tree around the
  bundle (TreeDiff.lean); the compact `u64` stamp encoding.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors.rs::bundled_aspects_read_diff_and_stamp_as_the_lean_entity_bundle_vector
-/

namespace EntityBundle

/-- One aspect's version: the stamp of the commit phase that wrote it and
its fields. -/
structure Atom where
  stamp : Nat
  cell : Nat
  deriving DecidableEq, Repr

/-- The bundle as production lays it out: three parallel arrays and the
stamp of the last rewrite. -/
structure Bundle where
  aspects : List Nat
  stamps : List Nat
  cells : List Nat
  newest : Nat

def zip3 : List Nat → List Nat → List Nat → List (Nat × Atom)
  | a :: as, s :: ss, c :: cs => (a, ⟨s, c⟩) :: zip3 as ss cs
  | _, _, _ => []

/-- Every aspect with its atom, in array order. -/
def Bundle.raw (b : Bundle) : List (Nat × Atom) := zip3 b.aspects b.stamps b.cells

def find (k : Nat) : List (Nat × Atom) → Option Atom
  | [] => none
  | e :: es => if e.1 = k then some e.2 else find k es

def Bundle.get (b : Bundle) (k : Nat) : Option Atom := find k b.raw

/-- An entity's aspect `k`; an absent bundle holds none. -/
def read (b : Option Bundle) (k : Nat) : Option Atom := b.bind (·.get k)

def Asc (es : List (Nat × Atom)) : Prop := es.Pairwise (fun x y => x.1 < y.1)

/-- What `EntityBundle::new` admits. -/
structure WF (b : Bundle) : Prop where
  stampsShaped : b.stamps.length = b.aspects.length
  cellsShaped : b.cells.length = b.aspects.length
  nonempty : b.aspects ≠ []
  ascending : Asc b.raw
  covered : ∀ e ∈ b.raw, e.2.stamp ≤ b.newest

/-- One aspect write: its fields, or `none` to remove it, at `stamp`. -/
structure Write where
  aspect : Nat
  cell : Option Nat
  stamp : Nat

def WAsc (ws : List Write) : Prop := ws.Pairwise (fun x y => x.aspect < y.aspect)

/-- The atom a write leaves, if it puts one. -/
def written (w : Write) : Option Atom := w.cell.map fun c => ⟨w.stamp, c⟩

def placed (w : Write) : List (Nat × Atom) :=
  match w.cell with
  | some c => [(w.aspect, ⟨w.stamp, c⟩)]
  | none => []

def below (a : Nat) (es : List (Nat × Atom)) : List (Nat × Atom) := es.filter fun e => e.1 < a
def above (a : Nat) (es : List (Nat × Atom)) : List (Nat × Atom) := es.filter fun e => a < e.1

/-- `EntityBundle::rewritten`'s merge: the old aspects below each write,
the write's own atom unless it removes, and the rest merged on. -/
def merge : List (Nat × Atom) → List Write → List (Nat × Atom)
  | before, [] => before
  | before, w :: ws => below w.aspect before ++ placed w ++ merge (above w.aspect before) ws

/-- `newest` after the writes: every write moves it, a removal included. -/
def bump (n : Nat) : List Write → Nat
  | [] => n
  | w :: ws => bump (max n w.stamp) ws

def built (kept : List (Nat × Atom)) (newest : Nat) : Bundle :=
  ⟨kept.map (·.1), kept.map (·.2.stamp), kept.map (·.2.cell), newest⟩

/-- `EntityBundle::rewritten`: `none` when no aspect is left. -/
def rewritten (old : Option Bundle) (ws : List Write) : Option Bundle :=
  match merge ((old.map Bundle.raw).getD []) ws with
  | [] => none
  | kept => some (built kept (bump ((old.map Bundle.newest).getD 0) ws))

/-! Reading through a rewrite. -/

theorem raw_built (n : Nat) : ∀ kept : List (Nat × Atom), (built kept n).raw = kept
  | [] => rfl
  | (a, ⟨s, c⟩) :: kept => by
    have ih := raw_built n kept
    simp only [built, Bundle.raw, List.map] at ih ⊢
    simp [zip3, ih]

theorem find_append (k : Nat) : ∀ xs ys : List (Nat × Atom),
    find k (xs ++ ys) = (find k xs).or (find k ys)
  | [], ys => by simp [find]
  | x :: xs, ys => by
    by_cases h : x.1 = k
    · simp [find, h]
    · simp [find, h, find_append k xs ys]

theorem find_filter (k : Nat) (p : Nat → Prop) [DecidablePred p] : ∀ es : List (Nat × Atom),
    find k (es.filter fun e => decide (p e.1)) = if p k then find k es else none
  | [] => by simp [find]
  | e :: es => by
    have ih := find_filter k p es
    by_cases he : p e.1
    · by_cases hk : e.1 = k
      · subst hk; simp [find, he]
      · simp [find, he, hk, ih]
    · by_cases hk : e.1 = k
      · subst hk; simp [he, ih]
      · simp [find, he, hk, ih]

theorem find_below (k a : Nat) (es : List (Nat × Atom)) :
    find k (below a es) = if k < a then find k es else none :=
  find_filter k (· < a) es

theorem find_above (k a : Nat) (es : List (Nat × Atom)) :
    find k (above a es) = if a < k then find k es else none :=
  find_filter k (a < ·) es

theorem find_placed (k : Nat) (w : Write) :
    find k (placed w) = if w.aspect = k then written w else none := by
  rcases w with ⟨a, c, s⟩
  cases c <;> simp [placed, written, find]

def wfind (k : Nat) : List Write → Option Write
  | [] => none
  | w :: ws => if w.aspect = k then some w else wfind k ws

theorem wfind_above {k : Nat} : ∀ {ws : List Write}, (∀ w ∈ ws, k < w.aspect) → wfind k ws = none
  | [], _ => rfl
  | w :: ws, h => by
    have ne : w.aspect ≠ k := by have := h w (by simp); omega
    simp only [wfind, ne, ite_false]
    exact wfind_above (fun v hv => h v (List.mem_cons_of_mem _ hv))

/-- The write a batch makes to `k`, else what `before` held. -/
def after (ws : List Write) (k : Nat) (held : Option Atom) : Option Atom :=
  match wfind k ws with
  | some w => written w
  | none => held

theorem find_merge (k : Nat) : ∀ (before : List (Nat × Atom)) (ws : List Write), WAsc ws →
    find k (merge before ws) = after ws k (find k before)
  | before, [], _ => by simp [merge, after, wfind]
  | before, w :: ws, asc => by
    have rest := List.pairwise_cons.mp asc
    have ih := find_merge k (above w.aspect before) ws rest.2
    simp only [merge, find_append, find_placed, ih, find_below]
    by_cases lt : k < w.aspect
    · have ne : w.aspect ≠ k := by omega
      have none_ws : wfind k ws = none :=
        wfind_above (fun v hv => by have := rest.1 v hv; omega)
      have nlt : ¬w.aspect < k := by omega
      simp [lt, ne, nlt, after, none_ws, wfind, find_above]
    · by_cases eq : w.aspect = k
      · subst eq
        have none_ws : wfind w.aspect ws = none := wfind_above (fun v hv => rest.1 v hv)
        simp [after, none_ws, wfind, find_above]
      · have gt : w.aspect < k := by omega
        simp only [lt, eq, ite_false, Option.none_or, after, wfind, find_above, gt, ite_true]

theorem read_raw (k : Nat) (old : Option Bundle) :
    find k ((old.map Bundle.raw).getD []) = read old k := by
  cases old <;> rfl

/-- **Refinement.** After a batch of writes strictly ascending by aspect,
each aspect reads as the batch wrote it, a removal as absent, and every
aspect the batch left alone reads as before. -/
theorem get_rewritten (old : Option Bundle) (ws : List Write) (asc : WAsc ws) (k : Nat) :
    read (rewritten old ws) k = after ws k (read old k) := by
  have key := find_merge k ((old.map Bundle.raw).getD []) ws asc
  rw [read_raw] at key
  unfold rewritten
  split
  · rename_i empty
    rw [empty] at key
    simpa [read, find] using key
  · simp only [read, Option.bind_some, Bundle.get, raw_built]
    exact key

/-! The page shape survives every rewrite. -/

theorem mem_merge : ∀ (before : List (Nat × Atom)) (ws : List Write) (e : Nat × Atom),
    e ∈ merge before ws →
      e ∈ before ∨ ∃ w ∈ ws, ∃ c, w.cell = some c ∧ e = (w.aspect, ⟨w.stamp, c⟩)
  | before, [], e, h => Or.inl h
  | before, w :: ws, e, h => by
    simp only [merge, List.mem_append] at h
    rcases h with (h | h) | h
    · exact Or.inl ((List.mem_filter.mp h).1)
    · rcases w with ⟨a, c, s⟩
      cases c with
      | none => simp [placed] at h
      | some c =>
        simp only [placed, List.mem_singleton] at h
        exact Or.inr ⟨⟨a, some c, s⟩, by simp, c, rfl, h⟩
    · rcases mem_merge _ ws e h with h | ⟨v, hv, c, hc, he⟩
      · exact Or.inl ((List.mem_filter.mp h).1)
      · exact Or.inr ⟨v, List.mem_cons_of_mem _ hv, c, hc, he⟩

theorem merge_asc : ∀ (before : List (Nat × Atom)) (ws : List Write),
    Asc before → WAsc ws → Asc (merge before ws)
  | before, [], hb, _ => hb
  | before, w :: ws, hb, hw => by
    have rest := List.pairwise_cons.mp hw
    have hA : Asc (below w.aspect before) := List.Pairwise.filter _ hb
    have hC : Asc (merge (above w.aspect before) ws) :=
      merge_asc _ ws (List.Pairwise.filter _ hb) rest.2
    have kA : ∀ e ∈ below w.aspect before, e.1 < w.aspect := fun e h => by
      simpa using (List.mem_filter.mp h).2
    have kB : ∀ e ∈ placed w, e.1 = w.aspect := fun e h => by
      rcases w with ⟨a, c, s⟩
      cases c <;> simp_all [placed]
    have hB : Asc (placed w) := by
      rcases w with ⟨a, c, s⟩
      cases c <;> simp [placed, Asc]
    have kC : ∀ e ∈ merge (above w.aspect before) ws, w.aspect < e.1 := fun e h => by
      rcases mem_merge _ ws e h with h | ⟨v, hv, c, _, rfl⟩
      · simpa using (List.mem_filter.mp h).2
      · exact rest.1 v hv
    show List.Pairwise _ (below w.aspect before ++ placed w ++ merge (above w.aspect before) ws)
    rw [List.pairwise_append, List.pairwise_append]
    refine ⟨⟨hA, hB, fun x hx y hy => ?_⟩, hC, fun x hx y hy => ?_⟩
    · have := kA x hx; have := kB y hy; omega
    · rcases List.mem_append.mp hx with hx | hx
      · have := kA x hx; have := kC y hy; omega
      · have := kB x hx; have := kC y hy; omega

theorem le_bump : ∀ (n : Nat) (ws : List Write), n ≤ bump n ws
  | n, [] => Nat.le_refl n
  | n, w :: ws => Nat.le_trans (Nat.le_max_left n w.stamp) (le_bump _ ws)

theorem write_le_bump : ∀ (n : Nat) (ws : List Write), ∀ w ∈ ws, w.stamp ≤ bump n ws
  | _, [], _, h => by simp at h
  | n, v :: ws, w, h => by
    rcases List.mem_cons.mp h with rfl | h
    · exact Nat.le_trans (Nat.le_max_right n w.stamp) (le_bump _ ws)
    · exact write_le_bump _ ws w h

theorem rewritten_some {old : Option Bundle} {ws : List Write} {b : Bundle}
    (h : rewritten old ws = some b) :
    ∃ kept, kept ≠ [] ∧ merge ((old.map Bundle.raw).getD []) ws = kept ∧
      b = built kept (bump ((old.map Bundle.newest).getD 0) ws) := by
  unfold rewritten at h
  generalize merge ((old.map Bundle.raw).getD []) ws = kept at h ⊢
  cases kept with
  | nil => simp at h
  | cons e es =>
    injection h with h
    exact ⟨e :: es, List.cons_ne_nil e es, rfl, h.symm⟩

/-- **Every rewrite moves `newest`.** It never falls, and it reaches every
write's stamp, a removal's included. -/
theorem newest_covers_writes {old : Option Bundle} {ws : List Write} {b : Bundle}
    (h : rewritten old ws = some b) :
    (∀ o, old = some o → o.newest ≤ b.newest) ∧ ∀ w ∈ ws, w.stamp ≤ b.newest := by
  obtain ⟨kept, _, _, rfl⟩ := rewritten_some h
  refine ⟨fun o ho => ?_, fun w hw => write_le_bump _ ws w hw⟩
  subst ho
  exact le_bump o.newest ws

/-- **Shape.** A rewrite of an admitted bundle is admitted. -/
theorem rewritten_wf {old : Option Bundle} {ws : List Write} {b : Bundle}
    (hold : ∀ o, old = some o → WF o) (asc : WAsc ws) (h : rewritten old ws = some b) :
    WF b := by
  obtain ⟨kept, nonempty, eq, rfl⟩ := rewritten_some h
  have before_asc : Asc ((old.map Bundle.raw).getD []) := by
    cases old with
    | none => exact List.Pairwise.nil
    | some o => exact (hold o rfl).ascending
  refine ⟨by simp [built], by simp [built], ?_, ?_, ?_⟩
  · simpa [built] using nonempty
  · rw [raw_built, ← eq]; exact merge_asc _ ws before_asc asc
  · intro e he
    rw [raw_built, ← eq] at he
    rcases mem_merge _ ws e he with he | ⟨w, hw, c, _, rfl⟩
    · cases old with
      | none => simp at he
      | some o =>
        exact Nat.le_trans ((hold o rfl).covered e he) (le_bump o.newest ws)
    · exact write_le_bump _ ws w hw

/-! The per-aspect diff of two bundles. -/

structure Change where
  aspect : Nat
  old : Option Atom
  new : Option Atom
  deriving DecidableEq, Repr

def removed (e : Nat × Atom) : Change := ⟨e.1, some e.2, none⟩
def inserted (e : Nat × Atom) : Change := ⟨e.1, none, some e.2⟩
def matched (x y : Nat × Atom) : List Change :=
  if x.2 = y.2 then [] else [⟨x.1, some x.2, some y.2⟩]

/-- `bundle_diff`: a merge join of the two bundles' aspects, structural so
that the vector evaluates by `decide`. -/
def bundleDiff : List (Nat × Atom) → List (Nat × Atom) → List Change
  | [], ys => ys.map inserted
  | x :: xs, ys => step x (bundleDiff xs) ys
where
  step (x : Nat × Atom) (rest : List (Nat × Atom) → List Change) :
      List (Nat × Atom) → List Change
    | [] => removed x :: rest []
    | y :: ys =>
      if x.1 < y.1 then removed x :: rest (y :: ys)
      else if y.1 < x.1 then inserted y :: step x rest ys
      else matched x y ++ rest ys

theorem diff_nil_left (ys : List (Nat × Atom)) : bundleDiff [] ys = ys.map inserted := rfl

theorem diff_cons_nil (x : Nat × Atom) (xs : List (Nat × Atom)) :
    bundleDiff (x :: xs) [] = removed x :: bundleDiff xs [] := rfl

theorem diff_cons_cons (x y : Nat × Atom) (xs ys : List (Nat × Atom)) :
    bundleDiff (x :: xs) (y :: ys) =
      if x.1 < y.1 then removed x :: bundleDiff xs (y :: ys)
      else if y.1 < x.1 then inserted y :: bundleDiff (x :: xs) ys
      else matched x y ++ bundleDiff xs ys := rfl

theorem diff_nil_right : ∀ xs : List (Nat × Atom), bundleDiff xs [] = xs.map removed
  | [] => rfl
  | x :: xs => by rw [diff_cons_nil, diff_nil_right xs]; rfl

theorem find_none {k : Nat} : ∀ {es : List (Nat × Atom)}, (∀ e ∈ es, e.1 ≠ k) → find k es = none
  | [], _ => rfl
  | e :: es, h => by
    have he := h e (by simp)
    simp only [find, he, ite_false]
    exact find_none (fun u mem => h u (List.mem_cons_of_mem _ mem))

theorem find_some {k : Nat} {v : Atom} : ∀ {es : List (Nat × Atom)}, find k es = some v →
    ∃ e ∈ es, e.1 = k ∧ e.2 = v
  | [], h => by simp [find] at h
  | e :: es, h => by
    simp only [find] at h
    split at h
    · exact ⟨e, by simp, by assumption, by simpa using h⟩
    · obtain ⟨u, mem, hk, hv⟩ := find_some h
      exact ⟨u, List.mem_cons_of_mem _ mem, hk, hv⟩

theorem find_mem : ∀ {es : List (Nat × Atom)}, Asc es → ∀ e ∈ es, find e.1 es = some e.2
  | [], _, _, mem => by simp at mem
  | x :: xs, asc, e, mem => by
    have ⟨lower, rest⟩ := List.pairwise_cons.mp asc
    rcases List.mem_cons.mp mem with rfl | mem
    · simp [find]
    · have lt := lower e mem
      have ne : x.1 ≠ e.1 := by omega
      simp only [find, ne, ite_false]
      exact find_mem rest e mem

theorem find_past {k : Nat} {x : Nat × Atom} {xs : List (Nat × Atom)} (asc : Asc (x :: xs))
    (le : k ≤ x.1) : find k xs = none := by
  have lower := (List.pairwise_cons.mp asc).1
  exact find_none (fun e mem => by have := lower e mem; omega)

theorem find_cons_lt {k : Nat} {x : Nat × Atom} {xs : List (Nat × Atom)} (asc : Asc (x :: xs))
    (lt : k < x.1) : find k (x :: xs) = none := by
  have : x.1 ≠ k := by omega
  simp only [find, this, ite_false]
  exact find_past asc (Nat.le_of_lt lt)

theorem change_eq {ch : Change} {k : Nat} {o n : Option Atom}
    (hk : ch.aspect = k) (ho : ch.old = o) (hn : ch.new = n) : ch = ⟨k, o, n⟩ := by
  cases ch; simp_all

/-- One side holds no aspect: every aspect of the other is a change. -/
theorem one_sided {mk : Nat × Atom → Change} {side : Change → Option Atom}
    {other : Change → Option Atom}
    (hk : ∀ e, (mk e).aspect = e.1) (hs : ∀ e, side (mk e) = some e.2) (ho : ∀ e, other (mk e) = none)
    (back : ∀ ch : Change, other ch = none → ∀ e : Nat × Atom, e.1 = ch.aspect →
      side ch = some e.2 → mk e = ch)
    {es : List (Nat × Atom)} (asc : Asc es) (ch : Change) :
    ch ∈ es.map mk ↔ (other ch = none ∧ find ch.aspect es = side ch ∧ other ch ≠ side ch) := by
  constructor
  · intro mem
    obtain ⟨e, emem, rfl⟩ := List.mem_map.mp mem
    refine ⟨ho e, ?_, ?_⟩
    · rw [hk, hs, find_mem asc e emem]
    · rw [ho, hs]; simp
  · intro ⟨none_other, found, ne⟩
    cases hside : side ch with
    | none => rw [none_other, hside] at ne; exact absurd rfl ne
    | some v =>
      rw [hside] at found
      obtain ⟨e, emem, ek, ev⟩ := find_some found
      exact List.mem_map.mpr ⟨e, emem, back ch none_other e ek (by rw [hside, ev])⟩

/-- **Per-aspect diff.** On strictly ascending aspects, the diff reports a
change exactly for each aspect whose atom differs, with both atoms. -/
theorem diff_spec : ∀ (xs ys : List (Nat × Atom)), Asc xs → Asc ys → ∀ ch : Change,
    ch ∈ bundleDiff xs ys ↔
      (find ch.aspect xs = ch.old ∧ find ch.aspect ys = ch.new ∧ ch.old ≠ ch.new)
  | [], ys, _, hy, ch => by
    rw [diff_nil_left]
    have := one_sided (mk := inserted) (side := Change.new) (other := Change.old)
      (fun _ => rfl) (fun _ => rfl) (fun _ => rfl)
      (fun ch ho e hk hn => by cases ch; simp_all [inserted]) hy ch
    rw [this]
    simp only [find]
    constructor
    · intro ⟨h1, h2, h3⟩; exact ⟨h1.symm, h2, h3⟩
    · intro ⟨h1, h2, h3⟩; exact ⟨h1.symm, h2, h3⟩
  | x :: xs, [], hx, _, ch => by
    rw [diff_nil_right]
    have := one_sided (mk := removed) (side := Change.old) (other := Change.new)
      (fun _ => rfl) (fun _ => rfl) (fun _ => rfl)
      (fun ch hn e hk ho => by cases ch; simp_all [removed]) hx ch
    rw [this]
    simp only [find]
    constructor
    · intro ⟨h1, h2, h3⟩; exact ⟨h2, h1.symm, fun eq => h3 eq.symm⟩
    · intro ⟨h1, h2, h3⟩; exact ⟨h2.symm, h1, fun eq => h3 eq.symm⟩
  | x :: xs, y :: ys, hx, hy, ch => by
    have rx := (List.pairwise_cons.mp hx).2
    have ry := (List.pairwise_cons.mp hy).2
    have hit : ∀ (e : Nat × Atom) (es : List (Nat × Atom)), e.1 = ch.aspect →
        find ch.aspect (e :: es) = some e.2 := fun e es h => by simp [find, h]
    have miss : ∀ (e : Nat × Atom) (es : List (Nat × Atom)), e.1 ≠ ch.aspect →
        find ch.aspect (e :: es) = find ch.aspect es := fun e es h => by simp [find, h]
    rw [diff_cons_cons]
    split
    · rename_i lt
      have ih := diff_spec xs (y :: ys) rx hy ch
      rw [List.mem_cons, ih]
      by_cases hk : x.1 = ch.aspect
      · rw [hit x xs hk, find_cons_lt hy (by omega), find_past hx (by omega)]
        constructor
        · rintro (rfl | ⟨h1, h2, h3⟩)
          · simp [removed]
          · exact absurd (h1.symm.trans h2) h3
        · intro ⟨h1, h2, _⟩
          exact Or.inl (change_eq hk.symm h1.symm h2.symm)
      · have ne : ch ≠ removed x := by intro eq; rw [eq] at hk; exact hk rfl
        rw [miss x xs hk]
        simp only [ne, false_or]
    · split
      · rename_i nlt lt
        have ih := diff_spec (x :: xs) ys hx ry ch
        rw [List.mem_cons, ih]
        by_cases hk : y.1 = ch.aspect
        · rw [hit y ys hk, find_cons_lt hx (by omega), find_past hy (by omega)]
          constructor
          · rintro (rfl | ⟨h1, h2, h3⟩)
            · simp [inserted]
            · exact absurd (h1.symm.trans h2) h3
          · intro ⟨h1, h2, _⟩
            exact Or.inl (change_eq hk.symm h1.symm h2.symm)
        · have ne : ch ≠ inserted y := by intro eq; rw [eq] at hk; exact hk rfl
          rw [miss y ys hk]
          simp only [ne, false_or]
      · rename_i nlt ngt
        have ih := diff_spec xs ys rx ry ch
        rw [List.mem_append, ih]
        by_cases hk : x.1 = ch.aspect
        · have hk' : y.1 = ch.aspect := by omega
          rw [hit x xs hk, hit y ys hk', find_past hx (by omega), find_past hy (by omega)]
          by_cases hv : x.2 = y.2
          · simp only [matched, hv]
            constructor
            · rintro (h | ⟨h1, h2, h3⟩)
              · simp at h
              · exact absurd (h1.symm.trans h2) h3
            · intro ⟨h1, h2, h3⟩
              exact absurd (h1.symm.trans h2) h3
          · simp only [matched, hv, ite_false]
            constructor
            · rintro (h | ⟨h1, h2, h3⟩)
              · rw [List.mem_singleton] at h
                rw [h]
                exact ⟨rfl, rfl, by simpa using hv⟩
              · exact absurd (h1.symm.trans h2) h3
            · intro ⟨h1, h2, _⟩
              exact Or.inl (List.mem_singleton.mpr (change_eq hk.symm h1.symm h2.symm))
        · have hk' : y.1 ≠ ch.aspect := by omega
          have nm : ch ∉ matched x y := by
            unfold matched
            split
            · simp
            · rw [List.mem_singleton]; intro eq; rw [eq] at hk; exact hk rfl
          rw [miss x xs hk, miss y ys hk']
          simp only [nm, false_or]
termination_by xs ys => xs.length + ys.length

/-- **The diff of two admitted bundles** (an absent one holding nothing)
is exactly the aspects whose atom differs, as each bundle reads it. -/
theorem bundle_diff_exact (before after : Option Bundle)
    (hb : ∀ b, before = some b → WF b) (ha : ∀ a, after = some a → WF a) (ch : Change) :
    ch ∈ bundleDiff ((before.map Bundle.raw).getD []) ((after.map Bundle.raw).getD []) ↔
      (read before ch.aspect = ch.old ∧ read after ch.aspect = ch.new ∧ ch.old ≠ ch.new) := by
  have asc : ∀ o : Option Bundle, (∀ b, o = some b → WF b) → Asc ((o.map Bundle.raw).getD []) :=
    fun o h => by
      cases o with
      | none => exact List.Pairwise.nil
      | some b => exact (h b rfl).ascending
  rw [diff_spec _ _ (asc before hb) (asc after ha), read_raw, read_raw]

/-! The conformance vector: two entities of one table, aspects `4` and `9`
of the suite schema (`NOTE`, `READINGS`) and the presence aspect `0` that
creating an entity writes. Step `i` (from 1) is stamped `i`. -/

/-- The raw atoms of a bundle, none for an absent one. -/
def atoms (b : Option Bundle) : List (Nat × Atom) := (b.map Bundle.raw).getD []

/-- Which of aspects 4 (bit 0) and 9 (bit 1) changed value. -/
def valueMask (changes : List Change) : Nat :=
  let moved := fun k => changes.any fun ch =>
    ch.aspect == k && ch.old.map (·.cell) != ch.new.map (·.cell)
  (if moved 4 then 1 else 0) + (if moved 9 then 2 else 0)

def cellOr0 (b : Option Bundle) (k : Nat) : Nat := ((read b k).map (·.cell)).getD 0

/-- The step whose stamp is the entity's newest aspect stamp. -/
def newestAtom (b : Option Bundle) : Nat := ((atoms b).map (·.2.stamp)).foldl max 0

/-- Each row: `[entity, aspect, op (0 create, 1 put, 2 remove), value,
aspect 4 then aspect 9 as read (0 absent), changed-value mask, newest step]`. -/
def replay : Option Bundle → Option Bundle → Nat → List (List Nat) → Bool
  | _, _, _, [] => true
  | b0, b1, i, [e, a, op, v, note, readings, mask, newest] :: rest =>
    let held := if e = 0 then b0 else b1
    let now := rewritten held [⟨a, if op = 2 then none else some v, i⟩]
    cellOr0 now 4 == note && cellOr0 now 9 == readings &&
      valueMask (bundleDiff (atoms held) (atoms now)) == mask && newestAtom now == newest &&
      replay (if e = 0 then now else b0) (if e = 0 then b1 else now) (i + 1) rest
  | _, _, _, _ :: _ => false

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat =>
    if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

def bundleVector : Array Nat :=
  #[0, 0, 0, 0, 0, 0, 0, 1,
    0, 4, 1, 7, 7, 0, 1, 2,
    0, 9, 1, 3, 7, 3, 2, 3,
    1, 0, 0, 0, 0, 0, 0, 4,
    1, 9, 1, 5, 0, 5, 2, 5,
    0, 4, 1, 8, 8, 3, 1, 6,
    0, 4, 2, 0, 0, 3, 1, 3,
    0, 4, 1, 8, 8, 3, 1, 8,
    0, 9, 2, 0, 8, 0, 2, 8,
    0, 4, 2, 0, 0, 0, 1, 1,
    1, 4, 1, 2, 2, 5, 1, 11,
    1, 9, 2, 0, 2, 0, 2, 11]

theorem bundle_vector_conforms : replay none none 1 (rows 8 bundleVector.toList) = true := by
  decide

end EntityBundle
