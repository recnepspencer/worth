/- Assumptions & Code-Path Map
System guarantee: concrete witnesses for GroupSum.group_range_eq_source
and admitted_pin. The signed lists below are also read by worth-relational
crates/worth-home/tests/suite/formal_vectors/groups.rs. Each pair is count then
sum. Negative counts encode a refusal and cannot alias any successful result.
Modeled Rust paths: Home::act (birth, delete, reprice and move), Tx::move_scope,
Home::checkpoint, Home::open and ReadView::group_total. A restored checkpoint
is followed by the same feed transition as a live write.
Assumptions: GroupSum and GroupPin premises. Ids and scopes name corresponding
fixture identities, including both sides of a retained read. The split shape
is one possible reduction, independent of the physical page boundaries.
Unmodeled Rust paths: actual disk frames, fault cuts, generation changes and
release races. See the group_summary media tests and GroupPin.qnt.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors/groups.rs::signed_group_cancellation_preserves_zero_members_and_wide_intermediates
  crates/worth-home/tests/suite/formal_vectors/groups.rs::retained_group_reads_need_the_older_edge_and_current_scope
  crates/worth-home/tests/suite/formal_vectors/groups.rs::cold_group_replay_replaces_the_old_bucket_and_price_once
-/
import GroupPin

namespace GroupSum

def pair : Option Measure → List Int
  | some (n, x) => [n, x]
  | none => [-1, 0]

def observe (h : Head) (b : Int := 7) := pair (range h 1 b)

def zero : Row := { older with amount := 0 }
def low : Row := { newer with amount := Int64.minValue }
def high : Row := { older with memberId := 3, amount := Int64.maxValue }
def one : Row := { older with memberId := 4, amount := 1 }
def negative : Row := { older with memberId := 5, amount := -1 }
def quartet := [zero, low, high, one]
def splitPages := Shape.split 2 .page (.split 1 .page .page)
def full := build quartet splitPages
def wide := feed full [low] [zero, high, one] [] .page
def withoutZero := feed wide [zero] [high, one] [] .page
def balanced := feed withoutZero [] [high, one] [negative] splitPages

def arithmeticVector : List Int :=
  [0, 0, 1, 0, 4, 0, 4, 0, 3, 9223372036854775808,
   2, 9223372036854775808, 3, 9223372036854775807]

theorem arithmetic_conforms :
    observe (build [] .page) ++ observe (build [zero] .page) ++ observe full ++
    observe (build quartet.reverse .page) ++ observe wide ++ observe withoutZero ++
    observe balanced =
    arithmeticVector := by decide

def many := quartet ++ (List.range 64).map fun i =>
  { zero with memberId := Fin.ofNat (2^128) (i + 5) }

def shapeVector : List Int := [68, 0, 68, 0]

set_option maxRecDepth 4096 in
theorem shape_conforms :
    observe (build many (.split 32 .page .page)) ++
    observe (build many.reverse (.split 16 .page (.split 32 .page .page))) = shapeVector := by
  decide

-- Same owner and bucket, same member id. Only the amount changes.
def edited : Row := { older with amount := 70 }
def moved : Row := { edited with bucket := 8, amount := -12 }
def repriced := feed selectedHead [older] [newer] [edited] .page
def changeMemo (r : Row) := if r.memberId = older.memberId then 9 else r.memo
def memoOnly := reuse repriced Row.scope changeMemo
def moveAndReprice (h : Head) := feed h [{ edited with memo := 9 }] [newer]
  [{ moved with memo := 9 }] splitPages

theorem history_reachable :
    Reachable memoOnly ∧ reopen 3 3 memoOnly = some memoOnly ∧ Reachable (moveAndReprice memoOnly) := by
  have priced : Reachable repriced :=
    .incremental deleted_edge_counterexample.1 [older] [newer] [edited] .page (.refl _)
      (by unfold valid; decide)
  have shared : Reachable memoOnly := .shared priced Row.scope changeMemo
  have disk := wire_round_trip 3 _ (reachable_valid _ shared)
  exact ⟨shared, disk, .incremental (.replay shared 3 disk) [{ edited with memo := 9 }]
    [newer] [{ moved with memo := 9 }] splitPages (.refl _) (by unfold valid; decide)⟩

def afterTail := (reopen 3 3 memoOnly).map moveAndReprice

def replayVector : List Int := [2, 40, 2, 10, 2, 10, 1, -60, 1, -12]

theorem replay_conforms :
    observe selectedHead ++ observe repriced ++
    pair ((reopen 3 3 memoOnly).bind fun h => range h 1 7) ++
    pair (afterTail.bind fun h => range h 1 7) ++ pair (afterTail.bind fun h => range h 1 8) =
    replayVector := by decide

def pinRead (a : Access) (s : Edges) : List Int :=
  if !a.nowVisible a.current then [-2, 0]
  else if admitted a both s then observe selectedHead else [-3, 0]

def elsewhere := reuse selectedHead (fun _ => 1) Row.memo
def lost : Access := { localAccess with current := 1 }
def destination : Access := ⟨1, 1, (· == 1), (· == 1)⟩

theorem price_edit_keeps_pin :
    range selectedHead 1 7 = some (2, 40) ∧ range repriced 1 7 = some (2, 10) ∧
    ∀ r ∈ selectedHead.rows.filter (matchesRow 1 7), disclosed localAccess both both r := by
  obtain ⟨history, wf, laws, _⟩ := deleted_edge_counterexample
  have passed := admitted_pin selectedHead history 1 7 localAccess both [] wf laws (by decide)
  exact ⟨passed.1.trans (by decide), by decide, passed.2⟩

def pinVector : List Int := [2, 40, 2, 10, 2, 40, 1, -60, -3, 0, -2, 0, 2, 40]

theorem pin_conforms :
    pinRead localAccess both ++ observe repriced ++ pinRead localAccess both ++
    observe (feed repriced [edited] [newer] [] .page) ++ pinRead localAccess deleted ++
    pinRead lost both ++ (if admitted destination both both then observe elsewhere else [-3, 0]) =
    pinVector := by decide

theorem wire_refusals :
    decode 3 4 (some (1, (1, 0))) = none ∧ decode 3 3 (some (0, (0, 0))) = none ∧
    decode 3 3 (some (1, (2, 0))) = none ∧
    decode 3 3 (some (1, (1, 9223372036854775808))) = none ∧
    decode 3 3 (some (1, (1, -9223372036854775809))) = none := by decide

end GroupSum
