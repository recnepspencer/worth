//! A two-row page over a derived chain with a sensitive dependent.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, EntityRef, RebacPolicy, Scope, ScopeRows,
    Violation, WorthAction, WorthInvariant, WorthManagedIndex, WorthQuery, WorthSchema,
};
use worth_query_host::{Acted, Home, RamDisk, RamMedia, Run, Session};

use super::fixture::{config, owner};

#[derive(WorthSchema)]
#[worth(entity = "trace.row")]
pub struct Row {
    pub x: i64,
    #[worth(derived = "x + 1")]
    pub y: i64,
    #[worth(derived = "y + 1")]
    pub z: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "trace.detail", disclosed_with = Row)]
pub struct Detail {
    pub parent: EntityRef<Row>,
    #[worth(sensitive, derived = "parent.x + 1")]
    pub hidden: i64,
}

#[derive(WorthQuery)]
#[worth(query = "trace.rows", from = Row, public, order_by(x), limit = 2)]
pub struct Rows;

#[derive(WorthQuery)]
#[worth(query = "trace.at_x", from = Row, public)]
pub struct AtX {
    pub x: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "trace.by_x", on = Row, ordered(x))]
pub struct ByX;

#[derive(WorthAction)]
#[worth(action = "trace.write", writes(Row, Detail))]
pub struct Write {}

pub struct Increasing;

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
    entities: [Row, Detail],
    queries: [Rows, AtX],
    indexes: [ByX],
    rules: [Increasing],
    actions: [Write],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn trace() -> (Home<Trace>, Session<Trace>) {
    let home = Home::<Trace>::open(RamMedia::new(&RamDisk::new()), config())
        .expect("opens")
        .0;
    let writer = owner(&home);
    (home, writer)
}

pub fn insert(writer: &Session<Trace>, value: i64) -> EntityRef<Row> {
    writer
        .act::<Write, _>(Run::Fresh, writer.principal(), None, |draft| {
            draft.insert(Row {
                x: value,
                y: 0,
                z: 0,
            })
        })
        .and_then(Acted::executed)
        .expect("inserts")
        .0
}
