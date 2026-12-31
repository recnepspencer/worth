//! A two-row page over a derived chain with a sensitive dependent.

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeRows, Violation,
    WorthEntity, WorthIndex, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, owner};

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

#[derive(WorthQuery)]
#[worth(name = "trace.rows", from = Row, public, order_by(x), limit = 2)]
pub struct Rows;

#[derive(WorthQuery)]
#[worth(name = "trace.at_x", from = Row, public)]
pub struct AtX {
    pub x: i64,
}

#[derive(WorthIndex)]
#[worth(name = "trace.by_x", on = Row, ordered(x))]
pub struct ByX;

#[worth_query_host::action(name = "trace.insert_row", writes(Row))]
pub fn insert_row(d: &mut Draft<'_, Trace, InsertRow>, x: i64) -> Result<EntityRef<Row>, Error> {
    d.insert(Row { x, y: 0, z: 0 })
}

#[worth_query_host::action(name = "trace.set_row_x", writes(Row::X))]
pub fn set_row_x(
    d: &mut Draft<'_, Trace, SetRowX>,
    row: EntityRef<Row>,
    x: i64,
) -> Result<(), Error> {
    d.set(row, Row::X, x)
}

#[worth_query_host::action(name = "trace.insert_detail", writes(Detail))]
pub fn insert_detail(
    d: &mut Draft<'_, Trace, InsertDetail>,
    parent: EntityRef<Row>,
) -> Result<EntityRef<Detail>, Error> {
    d.insert(Detail { parent, hidden: 0 })
}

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

worth_program! {
    pub struct Trace;
    name: "trace.program",



    declare: [
        Increasing, ByX, Row, Detail, InsertRow, SetRowX, InsertDetail, Rows, AtX,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn trace() -> (Home<Trace>, Session<Trace>) {
    let home =
        worth_query_open::HomeBuilder::<Trace>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .expect("opens")
            .0;
    let writer = owner(&home);
    (home, writer)
}

pub fn insert(writer: &Session<Trace>, value: i64) -> EntityRef<Row> {
    writer
        .act(Run::fresh(InsertRow { x: value }))
        .and_then(Acted::executed)
        .expect("inserts")
        .0
}
