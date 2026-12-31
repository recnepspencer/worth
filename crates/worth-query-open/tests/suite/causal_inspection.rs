//! Observations of real typed fields, both sides of a disclosure boundary.

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::FormulaField;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeRows, Violation,
    WorthEntity, WorthNameRole, WorthNamingScheme, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Home, Pace, Run, Session, SnapshotRead};
use worth_query_open::{CursorKey, FsMedia, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::CausalBudget;
use worth_query_ops::OpsLiveGroupExt;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsDraftAdvancedExt, OpsLiveExt, OpsReadExt};

use super::fixture::{clock, entrant, principal, EDITOR, HOME, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "trace.row")]
pub struct Row {
    pub x: i64,
    #[worth(derived = "x + 1")]
    pub y: i64,
    #[worth(derived = "y + 1")]
    pub z: i64,
}

#[derive(WorthEntity)]
#[worth(name = "trace.detail", disclosed_with = Row)]
pub struct Detail {
    pub parent: EntityRef<Row>,
    #[worth(sensitive, derived = "parent.x + 1")]
    pub hidden: i64,
}

#[derive(WorthEntity)]
#[worth(name = "trace.formulas")]
pub struct Formulas {
    pub x: i64,
    pub a: FormulaField<i64>,
    pub b: FormulaField<i64>,
    pub c: FormulaField<i64>,
}

pub struct HasSource;

impl ::worth_query_decl::__macro::WorthDeclaration for HasSource {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for HasSource {
    const NAME: &'static str = "trace.has_source";
    type Entity = Formulas;

    fn prepare_scope(key: ChangedKey<'_, Formulas>) -> Scope<Formulas> {
        Scope::row(key.entity())
    }

    fn check(_: &Scope<Formulas>, rows: ScopeRows<'_, Formulas>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Formulas::A)?.source().is_empty() {
                return Err(Violation::new("empty formula"));
            }
        }
        Ok(())
    }
}

#[worth_query_host::action(name = "trace.insert_named_row", writes(Row))]
pub fn insert_named_row(w: &mut Draft<'_, Trace, InsertNamedRow>) -> Result<EntityRef<Row>, Error> {
    let row = w.insert(Row { x: 4, y: 0, z: 0 })?;
    w.name_entity(row, "trace.names", b"first")?;
    Ok(row)
}

#[worth_query_host::action(name = "trace.add_details", writes(Detail))]
pub fn add_details(
    w: &mut Draft<'_, Trace, AddDetails>,
    parent: EntityRef<Row>,
) -> Result<EntityRef<Detail>, Error> {
    for _ in 0..9 {
        w.insert(Detail { parent, hidden: 0 })?;
    }
    w.insert(Detail { parent, hidden: 0 })
}

#[derive(WorthQuery)]
#[worth(name = "trace.rows", from = Row, public, order_by(x))]
pub struct Rows;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "trace.roles")]
#[repr(u16)]
pub enum Role {
    Main = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "trace.names", entity = Row, role = Role)]
pub struct Names;

pub struct Increasing;

impl ::worth_query_decl::__macro::WorthDeclaration for Increasing {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for Increasing {
    const NAME: &'static str = "trace.increasing";
    type Entity = Row;

    fn prepare_scope(key: ChangedKey<'_, Row>) -> Scope<Row> {
        Scope::row(key.entity())
    }

    fn check(_: &Scope<Row>, rows: ScopeRows<'_, Row>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Row::X)? >= row.get(Row::Z)? {
                return Err(Violation::new("expected x < z"));
            }
        }
        Ok(())
    }
}

#[worth_query_host::action(name = "trace.program.act_formulas", writes(Row, Detail, Formulas))]
pub fn act_formulas(
    w: &mut worth_query_host::Draft<'_, Trace, ActFormulas>,
) -> Result<worth_query_decl::EntityRef<Formulas>, worth_query_host::Error> {
    w.insert(Formulas {
        x: 7,
        a: FormulaField::new("=x + 1"),
        b: FormulaField::new("=a + 1"),
        c: FormulaField::new("=b + 1"),
    })
}

worth_program! {
    pub struct Trace;
    name: "trace.program",



    declare: [Increasing, HasSource, Row, Detail, Formulas, InsertNamedRow, AddDetails, Names, Rows, ActFormulas],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

fn insert(session: &Session<Trace>) -> EntityRef<Row> {
    session
        .act(Run::fresh(InsertNamedRow {}))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 4,
    max_nodes: 5,
};

fn add_private_readers(writer: &Session<Trace>, id: EntityRef<Row>) -> EntityRef<Detail> {
    writer
        .act(Run::fresh(AddDetails { parent: id }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn check_budget_vector(
    absent: &worth_query_host::PinnedSnapshot<Trace>,
    hidden: &worth_query_host::PinnedSnapshot<Trace>,
    id: EntityRef<Row>,
) {
    // Replay the kernel-checked budget, truncation and field ordinals
    // on the actual hidden and absent graphs.
    let model = include_str!("../../../../proofs/lean/signal_equiv/SignalEquiv/Causal.lean");
    let vector = model
        .lines()
        .find_map(|line| line.strip_prefix("def causeVector : List (List Nat) := "))
        .unwrap();
    let mut replay = Vec::new();
    for max_nodes in [0, 1, 2, 5] {
        let budget = CausalBudget {
            max_nodes,
            ..BUDGET
        };
        let answer = hidden.impact(id, Row::X, budget).unwrap();
        assert_eq!(answer, absent.impact(id, Row::X, budget).unwrap());
        let mut row = vec![max_nodes, usize::from(answer.truncated)];
        row.extend(answer.derived.iter().map(|(_, field)| field.index()));
        replay.push(row);
    }
    assert_eq!(format!("{replay:?}"), vector);
}

#[test]
fn hidden_fanout_cannot_consume_a_visible_budget_or_change_truncation() {
    let home =
        worth_query_open::HomeBuilder::<Trace>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let id = insert(&writer);
    let absent = reader.pin().unwrap();
    let expected = absent.impact(id, Row::X, BUDGET).unwrap();
    assert_eq!(
        expected.derived,
        [(id.id(), Row::Y.id()), (id.id(), Row::Z.id())]
    );
    assert!(!expected.truncated);
    let detail = add_private_readers(&writer, id);
    let hidden = reader.pin().unwrap();
    assert_eq!(hidden.impact(id, Row::X, BUDGET).unwrap(), expected);
    check_budget_vector(&absent, &hidden, id);
    assert_eq!(
        hidden.why_derived(detail, Detail::HIDDEN, BUDGET).unwrap(),
        None
    );
    let all = writer.pin().unwrap();
    assert!(all
        .why_derived(detail, Detail::HIDDEN, BUDGET)
        .unwrap()
        .is_some());
    let full = all
        .impact(
            id,
            Row::X,
            CausalBudget {
                max_nodes: 12,
                ..BUDGET
            },
        )
        .unwrap();
    assert_eq!(full.derived.len(), 12);
    assert!(!full.truncated);
    let denied = home
        .session(entrant(&home, "outsider"))
        .unwrap()
        .pin()
        .unwrap();
    assert!(denied.lineage_of(id).unwrap().is_none());
    assert!(denied.why_derived(id, Row::Z, BUDGET).unwrap().is_none());
    let none = denied.impact(id, Row::X, BUDGET).unwrap();
    assert!(none.derived.is_empty() && none.invariants.is_empty() && !none.truncated);
}

fn check_truncation(pin: &worth_query_host::PinnedSnapshot<Trace>, id: EntityRef<Row>) {
    let y = (id.id(), Row::Y.id());
    let z = (id.id(), Row::Z.id());
    let one = CausalBudget {
        max_depth: 1,
        ..BUDGET
    };
    let short = pin.why_derived(id, Row::Z, one).unwrap().unwrap();
    assert_eq!(short.edges, [(z, y)]);
    assert!(short.truncated);
    let short = pin
        .impact(
            id,
            Row::X,
            CausalBudget {
                max_nodes: 1,
                ..BUDGET
            },
        )
        .unwrap();
    assert_eq!(short.derived, [y]);
    assert!(short.truncated);
}

#[test]
fn the_chain_in_both_directions_and_its_name_survive_a_directory_reopen() {
    let dir = std::env::temp_dir().join(format!("worth-causal-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let open = || {
        worth_query_open::HomeBuilder::<Trace>::new(FsMedia::open(&dir).unwrap(), config())
            .open()
            .unwrap()
            .0
    };
    let (actor, id, before) = {
        let home = open();
        let actor = principal(&home, "writer", EDITOR);
        let writer = home.session(actor).unwrap();
        let id = insert(&writer);
        let pin = writer.pin().unwrap();
        let tree = pin.why_derived(id, Row::Z, BUDGET).unwrap().unwrap();
        let (x, y, z) = (
            (id.id(), Row::X.id()),
            (id.id(), Row::Y.id()),
            (id.id(), Row::Z.id()),
        );
        assert_eq!(tree.root, z);
        assert_eq!(tree.edges, [(z, y), (y, x)]);
        assert!(!tree.truncated);
        let forward = pin.impact(id, Row::X, BUDGET).unwrap();
        assert_eq!(forward.derived, [y, z]);
        assert_eq!(forward.invariants, ["trace.increasing"]);
        assert!(!forward.truncated);
        check_truncation(&pin, id);
        let lineage = pin.lineage_of(id).unwrap().unwrap();
        assert_eq!(Some(lineage.name), pin.name_of(id.id()).unwrap());
        drop((pin, writer));
        home.close().unwrap();
        (actor, id, (tree, forward, lineage))
    };
    let home = open();
    let pin = home.session(actor).unwrap().pin().unwrap();
    assert_eq!(pin.why_derived(id, Row::Z, BUDGET).unwrap(), Some(before.0));
    assert_eq!(pin.impact(id, Row::X, BUDGET).unwrap(), before.1);
    assert_eq!(pin.lineage_of(id).unwrap(), Some(before.2));
    drop(pin);
    home.close().unwrap();
    drop(home);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_open_handles_of_the_calling_session_match_the_current_footprint() {
    let home =
        worth_query_open::HomeBuilder::<Trace>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let a = home.session(principal(&home, "a", VIEWER)).unwrap();
    let b = home.session(principal(&home, "b", VIEWER)).unwrap();
    let other = home.session(a.principal()).unwrap();
    let _theirs = b.live(Rows, Pace::immediate()).unwrap();
    let also_theirs = other.live(Rows, Pace::immediate()).unwrap();
    assert!(a.live_impact(Row::X).unwrap().is_empty());
    let mut mine = a.live(Rows, Pace::immediate()).unwrap();
    let streams = a.live_streams().unwrap();
    let page = streams.live(Rows, Pace::immediate()).unwrap();
    let mut sibling = streams.live(Rows, Pace::immediate()).unwrap();
    assert_eq!(
        a.live_impact(Row::X).unwrap(),
        [mine.id(), page.id(), sibling.id()]
    );
    assert_eq!(other.live_impact(Row::X).unwrap(), [also_theirs.id()]);
    sibling.close();
    assert_eq!(a.live_impact(Row::X).unwrap(), [mine.id(), page.id()]);
    let groups = page.grouped(Row::Y, Row::Z);
    assert_eq!(a.live_impact(Row::X).unwrap(), [mine.id()]);
    assert_eq!(a.live_impact(Row::Y).unwrap(), [mine.id(), groups.id()]);
    mine.close();
    assert_eq!(a.live_impact(Row::Y).unwrap(), [groups.id()]);
    drop(groups);
    assert!(a.live_impact(Row::Y).unwrap().is_empty());
}

fn formulas() -> (Home<Trace>, Session<Trace>, EntityRef<Formulas>) {
    let home =
        worth_query_open::HomeBuilder::<Trace>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let (row, _) = writer
        .act(Run::fresh(ActFormulas {}))
        .and_then(Acted::executed)
        .unwrap();
    (home, writer, row)
}

#[test]
fn formula_admission_reads_cannot_hide_the_transitive_value_chain() {
    let (_home, writer, row) = formulas();
    let pin = writer.pin().unwrap();
    assert_eq!(
        pin.formula_value(row, Formulas::C).unwrap(),
        worth_query_decl::lowering::Disclosed::Present(10)
    );
    let [x, a, b, c] = [
        Formulas::X.id(),
        Formulas::A.id(),
        Formulas::B.id(),
        Formulas::C.id(),
    ]
    .map(|f| (row.id(), f));
    let tree = pin.why_derived(row, Formulas::C, BUDGET).unwrap().unwrap();
    assert_eq!(tree.edges, [(c, b), (b, a), (a, x)]);
    assert!(!tree.truncated);
    let short = pin
        .why_derived(
            row,
            Formulas::C,
            CausalBudget {
                max_depth: 2,
                ..BUDGET
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(short.edges, [(c, b), (b, a)]);
    assert!(short.truncated);
}

#[test]
fn formula_impact_includes_the_rule_reading_its_source() {
    let (_home, writer, row) = formulas();
    let report = writer
        .pin()
        .unwrap()
        .impact(row, Formulas::A, BUDGET)
        .unwrap();
    assert_eq!(report.invariants, [HasSource::NAME]);
    assert_eq!(
        report.derived,
        [(row.id(), Formulas::B.id()), (row.id(), Formulas::C.id())]
    );
}
