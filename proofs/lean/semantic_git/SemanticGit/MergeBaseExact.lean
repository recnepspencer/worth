import SemanticGit.CommitDag

/-!
# Exact maximal common ancestors (`MergeBaseExact`)

proof-mirror: crates/worth-runtime-world-history-dag/src/dag/mod.rs:50-57 sha256:ddda87f07cc57e99496b82402ee724568ccba58abaa454f7c85b5a57d6f6a191
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/frontier.rs:11-20 sha256:ceab235c769e46e84bbb8eaf1a51e76184a3c1159110ce78220314ebc325b406
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/frontier.rs:183-218 sha256:5eb6543e9fdee5f2a8aa1f95e36f258a2085eda75c88e5f5b3fb926276cd4c72
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/frontier.rs:220-278 sha256:ccf80ecf0b2c0806314803b9ad76d1a2884cc04e6a5c8e8e01588ce679f25b48
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/frontier.rs:280-298 sha256:264bda73495c10d6d6157b70092e82fa8b7995a905e7e84183ab3dbb1ef901e7
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs:47-96 sha256:e0f895941bec230447feb51aab210c36b124a32afd79c89a7e24779a089dfe88
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs:98-138 sha256:91f3cbacb1a13c02c6ee9ac38068cdaba4bd7b0916488f68172245b0f3a78265
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs:140-191 sha256:2c74967c231d234401034bc38baf1c1c6f7af884285006cbf31f069889bbfb1e
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs:245-276 sha256:9eca91a43d01218385442cf4a2c06e93e3d726a1fbb3fa12294495acc944c697
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs:278-379 sha256:befa32040a981cea8e98c013a4e63dfa50f4b27cdf16c7eecfe1ae49b8d11b8c

Models `maximal_common_ancestors`
(`crates/worth-runtime-world-history-dag/src/dag/lca_walker.rs`) and its frontier.
The Rust frontier is the list below in reverse.

* `walk_exact`: an answer is every maximal common ancestor and nothing else.
* `walk_unavailable`: a refusal names a commit either head reaches that is not
  retained. It never answers with what is left.
* `walk_empty`: an empty intersection is reported only when there is none.
* `criss_cross_has_two`: the question has more than one answer.
-/
namespace SemanticGit.MergeBaseExact

open SemanticGit.CommitDag

/-- Rust `FrontierCommit`. -/
structure Entry where
  generation : Nat
  commit : Nat
  fromTarget : Bool
  fromSource : Bool
  below : Bool
deriving DecidableEq, Repr

inductive Mark where
  | target
  | source
  | below

def Entry.bears (e : Entry) : Mark → Bool
  | .target => e.fromTarget
  | .source => e.fromSource
  | .below => e.below

def Entry.common (e : Entry) : Bool := e.fromTarget && e.fromSource

/-- The marks a commit passes to its parents. -/
def Entry.carries (e : Entry) : Mark → Bool
  | .target => e.fromTarget
  | .source => e.fromSource
  | .below => e.below || e.common

def newer (a b : Entry) : Prop :=
  b.generation < a.generation ∨ (b.generation = a.generation ∧ b.commit < a.commit)

instance (a b : Entry) : Decidable (newer a b) := by unfold newer; infer_instance

def join (a b : Entry) : Entry :=
  { a with
    fromTarget := a.fromTarget || b.fromTarget
    fromSource := a.fromSource || b.fromSource
    below := a.below || b.below }

/-- Rust `note`. -/
def note (e : Entry) : List Entry → List Entry
  | [] => [e]
  | f :: rest =>
    if newer e f then e :: f :: rest
    else if f.commit = e.commit then join f e :: rest
    else f :: note e rest

/-- Rust `open`. -/
def isOpen (frontier : List Entry) : Bool := frontier.any (fun e => !e.below)

/-- What a parent is listed with. -/
def parentEntry (e : Entry) (generation commit : Nat) : Entry :=
  ⟨generation, commit, e.fromTarget, e.fromSource, e.below || e.common⟩

/-- Rust `WalkDenial`. -/
inductive Denial where
  | historyUnavailable (missing : Nat)
  | walkBudgetExhausted
  | emptyIntersection
deriving DecidableEq, Repr

/-- Rust `note_parent`. -/
def noteParent (read : Nat → Option Commit) (e : Entry) (parent : Option Nat)
    (frontier : List Entry) : Except Nat (List Entry) :=
  match parent with
  | none => .ok frontier
  | some p =>
    match read p with
    | none => .error p
    | some r => .ok (note (parentEntry e r.generation p) frontier)

/-- Rust `note_parents`. -/
def noteParents (read : Nat → Option Commit) (e : Entry) (frontier : List Entry) :
    Except Nat (List Entry) :=
  match read e.commit with
  | none => .error e.commit
  | some r =>
    match noteParent read e r.mainline frontier with
    | .error missing => .error missing
    | .ok one => noteParent read e r.source one

/-- The answers among the commits the walk has passed. -/
def answers (passed : List Entry) : List Nat :=
  (passed.filter (fun e => e.common && !e.below)).map Entry.commit

/-- Rust `settle`. -/
def settle (passed : List Entry) : Except Denial (List Nat) :=
  if answers passed = [] then .error .emptyIntersection else .ok (answers passed)

/-- The Rust loop. `passed` is every commit popped, so the Rust `commits` is
`answers passed`, and `budget` is what remains of the Rust one. -/
def walk (read : Nat → Option Commit) :
    Nat → List Entry → List Entry → Except Denial (List Nat)
  | budget, frontier, passed =>
    if isOpen frontier then
      match budget, frontier with
      | 0, _ => .error .walkBudgetExhausted
      | _ + 1, [] => .error .emptyIntersection
      | budget + 1, e :: rest =>
        if e.common && !isOpen rest then settle (e :: passed)
        else
          match noteParents read e rest with
          | .error missing => .error (.historyUnavailable missing)
          | .ok after => walk read budget after (e :: passed)
    else settle passed

/-- Rust `begin` and `maximal_common_ancestors`. -/
def maximalCommonAncestors (read : Nat → Option Commit) (t s budget : Nat) :
    Except Denial (List Nat) :=
  match read t with
  | none => .error (.historyUnavailable t)
  | some rt =>
    match read s with
    | none => .error (.historyUnavailable s)
    | some rs =>
      walk read budget
        (note ⟨rs.generation, s, false, true, false⟩
          [⟨rt.generation, t, true, false, false⟩]) []

/-! ## The frontier -/

def Marked (entries : List Entry) (c : Nat) (m : Mark) : Prop :=
  ∃ e ∈ entries, e.commit = c ∧ e.bears m = true

theorem join_bears (a b : Entry) (m : Mark) :
    (join a b).bears m = (a.bears m || b.bears m) := by
  cases m <;> rfl

theorem marked_note (e : Entry) (frontier : List Entry) (c : Nat) (m : Mark) :
    Marked (note e frontier) c m ↔
      Marked frontier c m ∨ (e.commit = c ∧ e.bears m = true) := by
  induction frontier with
  | nil => simp [note, Marked]
  | cons f rest ih =>
    unfold note
    split
    · simp only [Marked, List.mem_cons, exists_eq_or_imp]
      constructor
      · rintro (mine | theirs)
        · exact .inr mine
        · exact .inl theirs
      · rintro (theirs | mine)
        · exact .inr theirs
        · exact .inl mine
    · split
      · rename_i same
        simp only [Marked, List.mem_cons, exists_eq_or_imp, join_bears, Bool.or_eq_true]
        have name : (join f e).commit = f.commit := rfl
        rw [name]
        constructor
        · rintro (⟨at_c, hf | he⟩ | theirs)
          · exact .inl (.inl ⟨at_c, hf⟩)
          · exact .inr ⟨same ▸ at_c, he⟩
          · exact .inl (.inr theirs)
        · rintro ((⟨at_c, hf⟩ | theirs) | ⟨at_c, he⟩)
          · exact .inl ⟨at_c, .inl hf⟩
          · exact .inr theirs
          · exact .inl ⟨same ▸ at_c, .inr he⟩
      · have split_cons : ∀ xs, Marked (f :: xs) c m ↔
            (f.commit = c ∧ f.bears m = true) ∨ Marked xs c m := by
          intro xs; simp [Marked]
        rw [split_cons, split_cons, ih, or_assoc]

theorem mem_note {e x : Entry} {frontier : List Entry} (mem : x ∈ note e frontier) :
    x ∈ frontier ∨ (x.commit = e.commit ∧ x.generation = e.generation) ∨
      ∃ f ∈ frontier, x.commit = f.commit ∧ x.generation = f.generation := by
  induction frontier with
  | nil => simp [note] at mem; subst mem; exact .inr (.inl ⟨rfl, rfl⟩)
  | cons f rest ih =>
    unfold note at mem
    split at mem
    · rcases List.mem_cons.mp mem with rfl | old
      · exact .inr (.inl ⟨rfl, rfl⟩)
      · exact .inl old
    · split at mem
      · rcases List.mem_cons.mp mem with rfl | old
        · exact .inr (.inr ⟨f, List.mem_cons_self .., rfl, rfl⟩)
        · exact .inl (List.mem_cons_of_mem _ old)
      · rcases List.mem_cons.mp mem with rfl | old
        · exact .inl (List.mem_cons_self ..)
        · rcases ih old with a | b | ⟨g, g_mem, same⟩
          · exact .inl (List.mem_cons_of_mem _ a)
          · exact .inr (.inl b)
          · exact .inr (.inr ⟨g, List.mem_cons_of_mem _ g_mem, same⟩)

theorem newer_trans {a b c : Entry} (ab : newer a b) (bc : newer b c) : newer a c := by
  unfold newer at *; omega

/-- Generations are exact, so one commit is at one place. -/
def Exact (h : History) (entries : List Entry) : Prop :=
  ∀ e ∈ entries, e.generation = gen h e.commit

theorem exact_note {h : History} {e : Entry} {frontier : List Entry}
    (exact : Exact h frontier) (mine : e.generation = gen h e.commit) :
    Exact h (note e frontier) := by
  intro x mem
  rcases mem_note mem with old | ⟨c, g⟩ | ⟨f, f_mem, c, g⟩
  · exact exact x old
  · rw [c, g]; exact mine
  · rw [c, g]; exact exact f f_mem

theorem sorted_note {h : History} {e : Entry} {frontier : List Entry}
    (sorted : frontier.Pairwise newer) (exact : Exact h frontier)
    (mine : e.generation = gen h e.commit) : (note e frontier).Pairwise newer := by
  induction frontier with
  | nil => simp [note]
  | cons f rest ih =>
    rw [List.pairwise_cons] at sorted
    have f_exact := exact f (List.mem_cons_self ..)
    have rest_exact : Exact h rest := fun x mem => exact x (List.mem_cons_of_mem _ mem)
    unfold note
    split
    · rename_i before
      refine List.pairwise_cons.mpr ⟨?_, List.pairwise_cons.mpr sorted⟩
      intro x mem
      rcases List.mem_cons.mp mem with rfl | old
      · exact before
      · exact newer_trans before (sorted.1 x old)
    · rename_i not_before
      split
      · exact List.pairwise_cons.mpr ⟨fun x mem => sorted.1 x mem, sorted.2⟩
      · rename_i different
        refine List.pairwise_cons.mpr ⟨?_, ih sorted.2 rest_exact⟩
        have f_first : newer f e := by
          unfold newer at *; omega
        intro x mem
        rcases mem_note mem with old | ⟨c, g⟩ | ⟨g', g_mem, c, g⟩
        · exact sorted.1 x old
        · unfold newer at *; rw [c, g]; exact f_first
        · have := sorted.1 g' g_mem
          unfold newer at *; rw [c, g]; exact this

/-! ## What the walk keeps true -/

/-- What a mark on a commit says about it. -/
def Holds (h : History) (t s c : Nat) : Mark → Prop
  | .target => Reaches h t c
  | .source => Reaches h s c
  | .below => ∃ d, Common h t s d ∧ d ≠ c ∧ Reaches h d c

structure Walking (h : History) (t s : Nat) (frontier passed : List Entry) : Prop where
  sorted : frontier.Pairwise newer
  exact : Exact h frontier
  exactPassed : Exact h passed
  order : ∀ p ∈ passed, ∀ f ∈ frontier, newer p f
  unique : ∀ p ∈ passed, ∀ q ∈ passed, p.commit = q.commit → p = q
  sound : ∀ c m, Marked frontier c m ∨ Marked passed c m → Holds h t s c m
  startTarget : Marked frontier t .target ∨ Marked passed t .target
  startSource : Marked frontier s .source ∨ Marked passed s .source
  closed : ∀ p ∈ passed, ∀ q, Parent h p.commit q → ∀ m, p.carries m = true →
    Marked frontier q m ∨ Marked passed q m

variable {h : History} {t s : Nat} {frontier passed : List Entry}

theorem carries_of_bears {e : Entry} {m : Mark} (bears : e.bears m = true) :
    e.carries m = true := by
  cases m <;> simp_all [Entry.bears, Entry.carries]

/-- Every commit behind a marked one is passed with the mark, or still ahead. -/
theorem Walking.leads (walking : Walking h t s frontier passed) {m : Mark} {c d : Nat}
    (reach : Reaches h c d) (marked : Marked frontier c m ∨ Marked passed c m) :
    Marked passed d m ∨ ∃ f ∈ frontier, f.bears m = true ∧ Reaches h f.commit d := by
  induction reach with
  | refl c =>
    rcases marked with ⟨f, mem, rfl, bears⟩ | found
    · exact .inr ⟨f, mem, bears, .refl _⟩
    · exact .inl found
  | @step c p a parent rest ih =>
    rcases marked with ⟨f, mem, rfl, bears⟩ | ⟨f, mem, rfl, bears⟩
    · exact .inr ⟨f, mem, bears, .step parent rest⟩
    · exact ih (walking.closed f mem p parent m (carries_of_bears bears))

theorem not_ahead (topo : Topological h) (walking : Walking h t s frontier passed)
    {p f : Entry} (p_mem : p ∈ passed) (f_mem : f ∈ frontier) {d : Nat}
    (reach : Reaches h f.commit d) (above : gen h p.commit < gen h d) : False := by
  have order := walking.order p p_mem f f_mem
  have fe := walking.exact f f_mem
  have pe := walking.exactPassed p p_mem
  rcases reach.older topo with same | older
  · rw [← same] at above; unfold newer at order; omega
  · unfold newer at order; omega

/-- The exactness of a settled walk: nothing open can change an answer. -/
theorem settled_exact (topo : Topological h) (walking : Walking h t s frontier passed)
    (settled : ∀ f ∈ frontier, f.below = true) (c : Nat) :
    c ∈ answers passed ↔ MaximalCommon h t s c := by
  constructor
  · intro answer
    simp only [answers, List.mem_map, List.mem_filter, Entry.common, Bool.and_eq_true,
      Bool.not_eq_true'] at answer
    obtain ⟨e, ⟨mem, ⟨ht, hs⟩, hb⟩, rfl⟩ := answer
    have rt := walking.sound e.commit .target (.inr ⟨e, mem, rfl, ht⟩)
    have rs := walking.sound e.commit .source (.inr ⟨e, mem, rfl, hs⟩)
    refine ⟨⟨rt, rs⟩, ?_⟩
    intro d ⟨dt, ds⟩ reach
    rcases reach.older topo with same | above
    · exact same
    · exfalso
      have here : ∀ m, Marked frontier (if m matches .target then t else s) m ∨
          Marked passed (if m matches .target then t else s) m →
          Reaches h (if m matches .target then t else s) d → Marked passed d m := by
        intro m marked reaching
        rcases walking.leads reaching marked with found | ⟨f, f_mem, _, ahead⟩
        · exact found
        · exact (not_ahead topo walking mem f_mem ahead above).elim
      obtain ⟨x, x_mem, x_at, x_t⟩ := here .target walking.startTarget dt
      obtain ⟨y, y_mem, y_at, y_s⟩ := here .source walking.startSource ds
      have same := walking.unique x x_mem y y_mem (x_at.trans y_at.symm)
      subst same
      cases reach with
      | refl => omega
      | @step _ p _ parent rest =>
        have below := walking.closed x x_mem p (x_at ▸ parent) .below (by
          simp only [Entry.bears] at x_t y_s
          simp [Entry.carries, Entry.common, x_t, y_s])
        rcases walking.leads rest below with ⟨z, z_mem, z_at, z_b⟩ | ⟨f, f_mem, _, ahead⟩
        · have := walking.unique z z_mem e mem z_at
          subst this
          simp [Entry.bears, hb] at z_b
        · have order := walking.order e mem f f_mem
          have fe := walking.exact f f_mem
          have ee := walking.exactPassed e mem
          rcases ahead.older topo with same | older
          · unfold newer at order; rw [same] at fe; omega
          · unfold newer at order; omega
  · intro ⟨⟨ct, cs⟩, maximal⟩
    have not_below : ∀ d, Common h t s d → Reaches h d c → d ≠ c → False :=
      fun d common reach different => different (maximal d common reach)
    have found : ∀ m, ∀ start, Reaches h start c →
        (Marked frontier start m ∨ Marked passed start m) → Marked passed c m := by
      intro m start reach marked
      rcases walking.leads reach marked with found | ⟨f, f_mem, _, ahead⟩
      · exact found
      · exfalso
        obtain ⟨d, common, different, reach_f⟩ := walking.sound f.commit .below
          (.inl ⟨f, f_mem, rfl, settled f f_mem⟩)
        refine not_below d common (reach_f.trans ahead) ?_
        rintro rfl
        rcases reach_f.older topo with same | older
        · exact different same
        · rcases ahead.older topo with same | older'
          · exact different same.symm
          · omega
    obtain ⟨x, x_mem, x_at, x_t⟩ := found .target t ct walking.startTarget
    obtain ⟨y, y_mem, y_at, y_s⟩ := found .source s cs walking.startSource
    have same := walking.unique x x_mem y y_mem (x_at.trans y_at.symm)
    subst same
    simp only [answers, List.mem_map, List.mem_filter, Entry.common, Bool.and_eq_true,
      Bool.not_eq_true']
    refine ⟨x, ⟨x_mem, ⟨x_t, y_s⟩, ?_⟩, x_at⟩
    cases below : x.below with
    | false => rfl
    | true =>
      obtain ⟨d, common, different, reach⟩ := walking.sound c .below
        (.inr ⟨x, x_mem, x_at, below⟩)
      exact (not_below d common reach different).elim

/-! ## Each step keeps it true -/

/-- `noteParents` over every commit that ever existed. -/
def listParents (h : History) (e : Entry) (rest : List Entry) : List Entry :=
  match h e.commit with
  | none => rest
  | some r =>
    let one := match r.mainline with
      | none => rest
      | some p => note (parentEntry e (gen h p) p) rest
    match r.source with
    | none => one
    | some p => note (parentEntry e (gen h p) p) one

theorem parentEntry_bears (e : Entry) (g c : Nat) (m : Mark) :
    (parentEntry e g c).bears m = e.carries m := by
  cases m <;> rfl

theorem marked_listParents (e : Entry) (rest : List Entry) (c : Nat) (m : Mark) :
    Marked (listParents h e rest) c m ↔
      Marked rest c m ∨ (Parent h e.commit c ∧ e.carries m = true) := by
  unfold listParents Parent
  cases found : h e.commit with
  | none => simp
  | some r =>
    obtain ⟨g, mainline, source⟩ := r
    have at_p : ∀ g p, (parentEntry e g p).commit = p := fun _ _ => rfl
    cases mainline <;> cases source <;>
      simp only [marked_note, parentEntry_bears, at_p, Option.some.injEq, exists_eq_left',
        reduceCtorEq, false_or, or_false, false_and, or_assoc, or_and_right]

theorem listParents_exact {e : Entry} {rest : List Entry} (exact : Exact h rest) :
    Exact h (listParents h e rest) := by
  unfold listParents
  split
  · exact exact
  · dsimp only
    split <;> split <;> first
      | exact exact
      | exact exact_note exact rfl
      | exact exact_note (exact_note exact rfl) rfl

theorem listParents_sorted {e : Entry} {rest : List Entry}
    (sorted : rest.Pairwise newer) (exact : Exact h rest) :
    (listParents h e rest).Pairwise newer := by
  unfold listParents
  split
  · exact sorted
  · dsimp only
    split <;> split <;> first
      | exact sorted
      | exact sorted_note sorted exact rfl
      | exact sorted_note (sorted_note sorted exact rfl) (exact_note exact rfl) rfl

theorem mem_listParents {e x : Entry} {rest : List Entry}
    (mem : x ∈ listParents h e rest) :
    (∃ f ∈ rest, x.commit = f.commit ∧ x.generation = f.generation) ∨
      (Parent h e.commit x.commit ∧ x.generation = gen h x.commit) := by
  have noted : ∀ {p : Nat} {xs : List Entry}, x ∈ note (parentEntry e (gen h p) p) xs →
      (∃ f ∈ xs, x.commit = f.commit ∧ x.generation = f.generation) ∨
        (x.commit = p ∧ x.generation = gen h p) := by
    intro p xs mem
    rcases mem_note mem with old | mine | theirs
    · exact .inl ⟨x, old, rfl, rfl⟩
    · exact .inr mine
    · exact .inl theirs
  unfold listParents at mem
  split at mem
  · exact .inl ⟨x, mem, rfl, rfl⟩
  · rename_i r found
    have parent : ∀ p, (r.mainline = some p ∨ r.source = some p) → x.commit = p →
        x.generation = gen h p → Parent h e.commit x.commit ∧ x.generation = gen h x.commit := by
      intro p either at_p g
      rw [at_p]
      exact ⟨⟨r, found, either⟩, g⟩
    dsimp only at mem
    have first : ∀ {y : Entry}, y ∈ (match r.mainline with
        | none => rest
        | some p => note (parentEntry e (gen h p) p) rest) →
        (∃ f ∈ rest, y.commit = f.commit ∧ y.generation = f.generation) ∨
          ∃ p, r.mainline = some p ∧ y.commit = p ∧ y.generation = gen h p := by
      intro y y_mem
      split at y_mem
      · exact .inl ⟨y, y_mem, rfl, rfl⟩
      · rename_i p at_p
        rcases mem_note y_mem with old | mine | theirs
        · exact .inl ⟨y, old, rfl, rfl⟩
        · exact .inr ⟨p, at_p, mine⟩
        · exact .inl theirs
    split at mem
    · rcases first mem with old | ⟨p, at_p, c, g⟩
      · exact .inl old
      · exact .inr (parent p (.inl at_p) c g)
    · rename_i p at_p
      rcases noted mem with ⟨f, f_mem, c, g⟩ | ⟨c, g⟩
      · rcases first f_mem with ⟨f', f_mem', c', g'⟩ | ⟨p', at_p', c', g'⟩
        · exact .inl ⟨f', f_mem', c.trans c', g.trans g'⟩
        · exact .inr (parent p' (.inl at_p') (c.trans c') (g.trans g'))
      · exact .inr (parent p (.inr at_p) c g)

theorem Walking.step (topo : Topological h) {e : Entry} {rest : List Entry}
    (walking : Walking h t s (e :: rest) passed) :
    Walking h t s (listParents h e rest) (e :: passed) := by
  have sorted := List.pairwise_cons.mp walking.sorted
  have exact_rest : Exact h rest := fun x mem => walking.exact x (List.mem_cons_of_mem _ mem)
  have e_exact := walking.exact e (List.mem_cons_self ..)
  have moved : ∀ c m, Marked (e :: rest) c m ∨ Marked passed c m →
      Marked (listParents h e rest) c m ∨ Marked (e :: passed) c m := by
    rintro c m (⟨x, mem, at_c, bears⟩ | ⟨x, mem, at_c, bears⟩)
    · rcases List.mem_cons.mp mem with rfl | old
      · exact .inr ⟨x, List.mem_cons_self .., at_c, bears⟩
      · exact .inl ((marked_listParents ..).mpr (.inl ⟨x, old, at_c, bears⟩))
    · exact .inr ⟨x, List.mem_cons_of_mem _ mem, at_c, bears⟩
  refine
    { sorted := listParents_sorted sorted.2 exact_rest
      exact := listParents_exact exact_rest
      exactPassed := ?_
      order := ?_
      unique := ?_
      sound := ?_
      startTarget := moved _ _ walking.startTarget
      startSource := moved _ _ walking.startSource
      closed := ?_ }
  · intro x mem
    rcases List.mem_cons.mp mem with rfl | old
    · exact e_exact
    · exact walking.exactPassed x old
  · intro p p_mem f f_mem
    have behind_e : newer e f := by
      rcases mem_listParents f_mem with ⟨g, g_mem, c, gen_eq⟩ | ⟨parent, gen_eq⟩
      · have := sorted.1 g g_mem
        unfold newer at *; omega
      · have := topo _ _ parent
        unfold newer; omega
    rcases List.mem_cons.mp p_mem with rfl | old
    · exact behind_e
    · exact newer_trans (walking.order p old e (List.mem_cons_self ..)) behind_e
  · have apart : ∀ q ∈ passed, q.commit = e.commit → False := by
      intro q mem same
      have order := walking.order q mem e (List.mem_cons_self ..)
      have := walking.exactPassed q mem
      unfold newer at order
      rw [same] at this order
      omega
    intro p p_mem q q_mem same
    rcases List.mem_cons.mp p_mem with rfl | p_old <;>
      rcases List.mem_cons.mp q_mem with rfl | q_old
    · rfl
    · exact (apart q q_old same.symm).elim
    · exact (apart p p_old same).elim
    · exact walking.unique p p_old q q_old same
  · have e_holds : ∀ m, e.bears m = true → Holds h t s e.commit m := fun m bears =>
      walking.sound e.commit m (.inl ⟨e, List.mem_cons_self .., rfl, bears⟩)
    rintro c m (listed | ⟨x, mem, at_c, bears⟩)
    · rcases (marked_listParents ..).mp listed with ⟨x, mem, at_c, bears⟩ | ⟨parent, carries⟩
      · exact walking.sound c m (.inl ⟨x, List.mem_cons_of_mem _ mem, at_c, bears⟩)
      · have edge := Reaches.parent parent
        cases m with
        | target => exact Reaches.trans (e_holds .target carries) edge
        | source => exact Reaches.trans (e_holds .source carries) edge
        | below =>
          simp only [Entry.carries, Entry.common, Bool.or_eq_true, Bool.and_eq_true] at carries
          have older := topo _ _ parent
          rcases carries with below | ⟨ct, cs⟩
          · obtain ⟨d, common, _, reach⟩ := e_holds .below below
            refine ⟨d, common, ?_, reach.trans edge⟩
            rintro rfl
            rcases reach.older topo with same | o <;> first | (rw [same] at older; omega) | omega
          · refine ⟨e.commit, ⟨e_holds .target ct, e_holds .source cs⟩, ?_, edge⟩
            intro same
            rw [same] at older
            omega
    · rcases List.mem_cons.mp mem with rfl | old
      · exact at_c ▸ e_holds m bears
      · exact walking.sound c m (.inr ⟨x, old, at_c, bears⟩)
  · intro p p_mem q parent m carries
    rcases List.mem_cons.mp p_mem with rfl | old
    · exact .inl ((marked_listParents ..).mpr (.inr ⟨parent, carries⟩))
    · exact moved q m (walking.closed p old q parent m carries)

/-- A step that reads every parent it needs lists exactly those parents. -/
theorem noteParents_ok {retained : Nat → Bool} {e : Entry} {rest after : List Entry}
    (ok : noteParents (read h retained) e rest = .ok after) :
    after = listParents h e rest := by
  unfold noteParents at ok
  split at ok
  · cases ok
  · rename_i r found
    have real := (read_some found).2
    unfold listParents
    rw [real]
    obtain ⟨g, mainline, source⟩ := r
    cases mainline with
    | none =>
      cases source with
      | none => simpa [noteParent] using ok.symm
      | some p =>
        cases at_p : read h retained p with
        | none => simp [noteParent, at_p] at ok
        | some rp => simp [noteParent, at_p] at ok; simp [← ok, read_gen at_p]
    | some m =>
      cases at_m : read h retained m with
      | none => simp [noteParent, at_m] at ok
      | some rm =>
        cases source with
        | none => simp [noteParent, at_m] at ok; simp [← ok, read_gen at_m]
        | some p =>
          cases at_p : read h retained p with
          | none => simp [noteParent, at_m, at_p] at ok
          | some rp =>
            simp [noteParent, at_m, at_p] at ok
            simp [← ok, read_gen at_m, read_gen at_p]

theorem noteParents_error {retained : Nat → Bool} {e : Entry} {rest : List Entry}
    {missing : Nat} (refused : noteParents (read h retained) e rest = .error missing) :
    read h retained missing = none ∧ Reaches h e.commit missing := by
  unfold noteParents at refused
  split at refused
  · rename_i none_at
    cases refused
    exact ⟨none_at, .refl _⟩
  · rename_i r found
    have real := (read_some found).2
    have one : ∀ {parent : Option Nat} {xs : List Entry},
        noteParent (read h retained) e parent xs = .error missing →
        read h retained missing = none ∧ parent = some missing := by
      intro parent xs refused
      unfold noteParent at refused
      split at refused
      · cases refused
      · split at refused
        · rename_i none_at; cases refused; exact ⟨none_at, rfl⟩
        · cases refused
    split at refused
    · rename_i why
      cases refused
      have ⟨gone, at_m⟩ := one why
      exact ⟨gone, .parent ⟨r, real, .inl at_m⟩⟩
    · have ⟨gone, at_s⟩ := one refused
      exact ⟨gone, .parent ⟨r, real, .inr at_s⟩⟩

theorem isOpen_false {entries : List Entry} (closed : isOpen entries = false) :
    ∀ f ∈ entries, f.below = true := by
  intro f mem
  unfold isOpen at closed
  have := List.any_eq_false.mp closed f mem
  simpa using this

/-- Once only the newest commit could matter and it is an answer, so are its
parents settled: they lie below it. -/
theorem settled_after_last {e : Entry} {rest : List Entry}
    (common : e.common = true) (settled : ∀ f ∈ rest, f.below = true) :
    ∀ f ∈ listParents h e rest, f.below = true := by
  have noted : ∀ {g c : Nat} {xs : List Entry}, (∀ f ∈ xs, f.below = true) →
      ∀ f ∈ note (parentEntry e g c) xs, f.below = true := by
    intro g c xs all
    induction xs with
    | nil => simp [note, parentEntry, common]
    | cons x xs ih =>
      have x_below := all x (List.mem_cons_self ..)
      have xs_below : ∀ f ∈ xs, f.below = true := fun f mem => all f (List.mem_cons_of_mem _ mem)
      unfold note
      intro f mem
      split at mem
      · rcases List.mem_cons.mp mem with rfl | old
        · simp [parentEntry, common]
        · exact all f old
      · split at mem
        · rcases List.mem_cons.mp mem with rfl | old
          · simp [join, x_below]
          · exact xs_below f old
        · rcases List.mem_cons.mp mem with rfl | old
          · exact x_below
          · exact ih xs_below f old
  unfold listParents
  split
  · exact settled
  · dsimp only
    split <;> split <;> first
      | exact settled
      | exact noted settled
      | exact noted (noted settled)

/-! ## The walk -/

/-- What each outcome of a walk means. -/
def Outcome (h : History) (retained : Nat → Bool) (t s : Nat) :
    Except Denial (List Nat) → Prop
  | .ok bases => bases ≠ [] ∧ ∀ c, c ∈ bases ↔ MaximalCommon h t s c
  | .error (.historyUnavailable missing) =>
    read h retained missing = none ∧ (Reaches h t missing ∨ Reaches h s missing)
  | .error .emptyIntersection => ∀ c, ¬ Common h t s c
  | .error .walkBudgetExhausted => True

/-- Where two commits have a common ancestor they have a maximal one. -/
theorem maximal_exists (topo : Topological h) {c : Nat} (common : Common h t s c) :
    ∃ d, MaximalCommon h t s d := by
  have below : ∀ n c, Common h t s c → gen h t - gen h c ≤ n → ∃ d, MaximalCommon h t s d := by
    intro n
    induction n with
    | zero =>
      intro c common near
      refine ⟨c, common, fun d d_common reach => ?_⟩
      rcases reach.older topo with same | older
      · exact same
      · rcases d_common.1.older topo with same | older'
        · rw [← same] at older; omega
        · omega
    | succ n ih =>
      intro c common near
      by_cases maximal : MaximalCommon h t s c
      · exact ⟨c, maximal⟩
      · have : ∃ d, Common h t s d ∧ Reaches h d c ∧ d ≠ c := by
          refine Classical.byContradiction fun none_above => maximal ⟨common, ?_⟩
          intro d d_common reach
          exact Classical.byContradiction fun different =>
            none_above ⟨d, d_common, reach, different⟩
        obtain ⟨d, d_common, reach, different⟩ := this
        refine ih d d_common ?_
        rcases reach.older topo with same | older
        · exact (different same).elim
        · rcases d_common.1.older topo with same | older'
          · rw [← same] at older ⊢; omega
          · omega
  exact below _ c common (Nat.le_refl _)

theorem settle_outcome (topo : Topological h) {retained : Nat → Bool}
    (walking : Walking h t s frontier passed)
    (settled : ∀ f ∈ frontier, f.below = true) : Outcome h retained t s (settle passed) := by
  have exact := settled_exact topo walking settled
  unfold settle
  split
  · rename_i empty
    intro c common
    obtain ⟨d, maximal⟩ := maximal_exists topo common
    have := (exact d).mpr maximal
    rw [empty] at this
    cases this
  · rename_i some_answer
    exact ⟨some_answer, exact⟩

theorem walk_outcome (topo : Topological h) (retained : Nat → Bool) (budget : Nat)
    (frontier passed : List Entry) (walking : Walking h t s frontier passed)
    (from_an_end : ∀ f ∈ frontier, f.fromTarget = true ∨ f.fromSource = true) :
    Outcome h retained t s (walk (read h retained) budget frontier passed) := by
  induction budget generalizing frontier passed with
  | zero =>
    unfold walk
    split
    · trivial
    · rename_i closed
      exact settle_outcome topo walking (isOpen_false (by simpa using closed))
  | succ budget ih =>
    unfold walk
    split
    · cases frontier with
      | nil => rename_i opened; simp [isOpen] at opened
      | cons e rest =>
        dsimp only
        have next := walking.step topo
        split
        · rename_i last
          simp only [Bool.and_eq_true, Bool.not_eq_true'] at last
          exact settle_outcome topo next
            (settled_after_last last.1 (isOpen_false last.2))
        · split
          · rename_i missing refused
            have ⟨gone, reach⟩ := noteParents_error refused
            refine ⟨gone, ?_⟩
            rcases from_an_end e (List.mem_cons_self ..) with ft | fs
            · exact .inl ((walking.sound e.commit .target
                (.inl ⟨e, List.mem_cons_self .., rfl, ft⟩)).trans reach)
            · exact .inr ((walking.sound e.commit .source
                (.inl ⟨e, List.mem_cons_self .., rfl, fs⟩)).trans reach)
          · rename_i after listed
            rw [noteParents_ok listed]
            refine ih _ _ next ?_
            have e_end := from_an_end e (List.mem_cons_self ..)
            have rest_end : ∀ f ∈ rest, f.fromTarget = true ∨ f.fromSource = true :=
              fun f mem => from_an_end f (List.mem_cons_of_mem _ mem)
            exact listParents_from_an_end e_end rest_end
    · rename_i closed
      exact settle_outcome topo walking (isOpen_false (by simpa using closed))
where
  listParents_from_an_end {e : Entry} {rest : List Entry}
      (mine : e.fromTarget = true ∨ e.fromSource = true)
      (theirs : ∀ f ∈ rest, f.fromTarget = true ∨ f.fromSource = true) :
      ∀ f ∈ listParents h e rest, f.fromTarget = true ∨ f.fromSource = true := by
    have noted : ∀ {g c : Nat} {xs : List Entry},
        (∀ f ∈ xs, f.fromTarget = true ∨ f.fromSource = true) →
        ∀ f ∈ note (parentEntry e g c) xs, f.fromTarget = true ∨ f.fromSource = true := by
      intro g c xs all
      induction xs with
      | nil => simpa [note, parentEntry] using mine
      | cons x xs ih =>
        have x_end := all x (List.mem_cons_self ..)
        have xs_end : ∀ f ∈ xs, f.fromTarget = true ∨ f.fromSource = true :=
          fun f mem => all f (List.mem_cons_of_mem _ mem)
        unfold note
        intro f mem
        split at mem
        · rcases List.mem_cons.mp mem with rfl | old
          · exact mine
          · exact all f old
        · split at mem
          · rcases List.mem_cons.mp mem with rfl | old
            · rcases x_end with a | b
              · exact .inl (by simp [join, a])
              · exact .inr (by simp [join, b])
            · exact xs_end f old
          · rcases List.mem_cons.mp mem with rfl | old
            · exact x_end
            · exact ih xs_end f old
    unfold listParents
    split
    · exact theirs
    · dsimp only
      split <;> split <;> first
        | exact theirs
        | exact noted theirs
        | exact noted (noted theirs)

theorem begin_walking {rt rs : Commit} {retained : Nat → Bool}
    (at_t : read h retained t = some rt) (at_s : read h retained s = some rs) :
    Walking h t s
      (note ⟨rs.generation, s, false, true, false⟩
        [⟨rt.generation, t, true, false, false⟩]) [] := by
  have one : Exact h [⟨rt.generation, t, true, false, false⟩] := by
    intro x mem
    simp only [List.mem_singleton] at mem
    subst mem
    exact read_gen at_t
  have noted := marked_note ⟨rs.generation, s, false, true, false⟩
    [⟨rt.generation, t, true, false, false⟩]
  refine
    { sorted := sorted_note (List.pairwise_singleton ..) one (read_gen at_s)
      exact := exact_note one (read_gen at_s)
      exactPassed := by intro x mem; cases mem
      order := by intro p mem; cases mem
      unique := by intro p mem; cases mem
      sound := ?_
      startTarget := .inl ((noted t .target).mpr (.inl ⟨_, List.mem_singleton.mpr rfl, rfl, rfl⟩))
      startSource := .inl ((noted s .source).mpr (.inr ⟨rfl, rfl⟩))
      closed := by intro p mem; cases mem }
  rintro c m (listed | ⟨x, mem, _⟩)
  · rcases (noted c m).mp listed with ⟨x, mem, at_c, bears⟩ | ⟨at_c, bears⟩
    · simp only [List.mem_singleton] at mem
      subst mem
      cases m <;> simp [Entry.bears] at bears
      exact at_c ▸ .refl _
    · cases m <;> simp [Entry.bears] at bears
      exact at_c ▸ .refl _
  · cases mem

/-- The whole contract of `maximal_common_ancestors`. -/
theorem merge_base_exact (topo : Topological h) (retained : Nat → Bool) (t s budget : Nat) :
    Outcome h retained t s (maximalCommonAncestors (read h retained) t s budget) := by
  unfold maximalCommonAncestors
  split
  · rename_i gone
    exact ⟨gone, .inl (.refl _)⟩
  · rename_i rt at_t
    split
    · rename_i gone
      exact ⟨gone, .inr (.refl _)⟩
    · rename_i rs at_s
      refine walk_outcome topo retained budget _ _ (begin_walking at_t at_s) ?_
      intro f mem
      simp only [note] at mem
      split at mem
      · simp only [List.mem_cons, List.not_mem_nil, or_false] at mem
        rcases mem with rfl | rfl <;> simp
      · split at mem <;> simp only [List.mem_cons, List.not_mem_nil, or_false] at mem
        · subst mem; simp [join]
        · rcases mem with rfl | rfl <;> simp

theorem walk_exact (topo : Topological h) {retained : Nat → Bool} {t s budget : Nat}
    {bases : List Nat}
    (answered : maximalCommonAncestors (read h retained) t s budget = .ok bases) (c : Nat) :
    c ∈ bases ↔ MaximalCommon h t s c := by
  have outcome := merge_base_exact topo retained t s budget
  rw [answered] at outcome
  exact outcome.2 c

theorem walk_unavailable (topo : Topological h) {retained : Nat → Bool}
    {t s budget missing : Nat}
    (refused : maximalCommonAncestors (read h retained) t s budget
      = .error (.historyUnavailable missing)) :
    read h retained missing = none ∧ (Reaches h t missing ∨ Reaches h s missing) := by
  have outcome := merge_base_exact topo retained t s budget
  rw [refused] at outcome
  exact outcome

theorem walk_empty (topo : Topological h) {retained : Nat → Bool} {t s budget : Nat}
    (refused : maximalCommonAncestors (read h retained) t s budget
      = .error .emptyIntersection) (c : Nat) : ¬ Common h t s c := by
  have outcome := merge_base_exact topo retained t s budget
  rw [refused] at outcome
  exact outcome c

/-- 1 is the root, 2 and 3 its children, and 4 and 5 merge them both ways. -/
def crissCross : History
  | 1 => some ⟨0, none, none⟩
  | 2 => some ⟨1, some 1, none⟩
  | 3 => some ⟨1, some 1, none⟩
  | 4 => some ⟨2, some 2, some 3⟩
  | 5 => some ⟨2, some 3, some 2⟩
  | _ => none

/-- A question with two answers, and each way of not answering one. -/
theorem criss_cross_has_two :
    maximalCommonAncestors (read crissCross (fun _ => true)) 4 5 9 = .ok [2, 3] ∧
    maximalCommonAncestors (read crissCross (fun _ => true)) 4 5 1
      = .error .walkBudgetExhausted ∧
    maximalCommonAncestors (read crissCross (fun c => c != 3)) 4 5 9
      = .error (.historyUnavailable 3) ∧
    maximalCommonAncestors (read (fun c => if c < 2 then some ⟨0, none, none⟩ else none)
      (fun _ => true)) 0 1 9 = .error .emptyIntersection :=
  ⟨rfl, rfl, rfl, rfl⟩

end SemanticGit.MergeBaseExact
