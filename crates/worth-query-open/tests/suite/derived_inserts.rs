//! Required lookups over the keys of rows with computed fields.
use super::directory_open::{in_directory, layout_digest};
use super::fixture::{config, principal, EDITOR};
use worth_query_decl::lowering::{Action, Declares, Entity, ProgramScope};
use worth_query_decl::{
    lowering::IndexKind, worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef,
    ProgramDecl, RebacPolicy, WorthAction, WorthBinaryValue, WorthEntity, WorthProgram, WorthQuery,
    WorthScalar,
};
use worth_query_host::{Acted, Draft, Error, InstalledAction, Run, SnapshotRead};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::QueryPlan;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "orders.sku", max = 16)]
pub struct OrderSku(BoundedString<16>);

fn sku(value: &str) -> OrderSku {
    OrderSku::new(value).unwrap()
}

#[derive(WorthEntity)]
#[worth(name = "orders.line", unique(number), unique(sku, revision))]
pub struct Line {
    pub number: i64,
    pub sku: OrderSku,
    pub revision: i64,
    pub quantity: i64,
    #[worth(derived = "quantity * unit_price")]
    pub amount: i64,
    pub unit_price: i64,
    #[worth(derived = "quantity == 3")]
    pub full: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "orders.line_spec")]
pub struct LineSpec {
    pub number: i64,
    pub sku: OrderSku,
    pub revision: i64,
}

#[derive(WorthAction)]
#[worth(name = "orders.add", writes(Line))]
pub struct Add {
    pub lines: worth_query_decl::BoundedVec<LineSpec, 4096>,
}

impl<P> InstalledAction<P> for Add
where
    P: ProgramScope + Declares<Entity, Line>,
{
    type Output = Vec<EntityRef<Line>>;
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        let mut out = Vec::new();
        for spec in input.lines.as_slice().iter().cloned() {
            let row = NewLine {
                number: spec.number,
                sku: spec.sku,
                revision: spec.revision,
                quantity: 3,
                unit_price: 25,
            }
            .build()?;
            assert_eq!((row.amount, row.full), (0, false));
            out.push(w.insert(row)?);
        }
        Ok(out)
    }
}

#[worth_query_host::action(name = "orders.supply_amount", writes(Line))]
pub fn supply_amount(d: &mut Draft<'_, Orders, SupplyAmount>) -> Result<(), Error> {
    d.insert(Line {
        number: 1,
        sku: sku("red"),
        revision: 1,
        quantity: 3,
        unit_price: 25,
        amount: 999,
        full: false,
    })?;
    Ok(())
}

#[test]
fn authored_insert_refuses_a_supplied_derived_amount() {
    let home =
        worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let result = editor.act(Run::fresh(SupplyAmount {}));
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_DERIVED_WRITE"),
        "{result:?}"
    );
    assert!(editor
        .pin()
        .unwrap()
        .query(Number { number: 1 })
        .unwrap()
        .rows()
        .is_empty());
}

#[derive(WorthQuery)]
#[worth(name = "orders.number", from = Line, public, require_index)]
pub struct Number {
    pub number: i64,
}

#[derive(WorthQuery)]
#[worth(name = "orders.prefix", from = Line, public, require_index)]
pub struct Prefix {
    #[worth(cmp = "starts_with")]
    pub sku: OrderSku,
}

#[derive(WorthQuery)]
#[worth(name = "orders.exact", from = Line, public, require_index)]
pub struct Pair {
    pub sku: OrderSku,
    pub revision: i64,
}

macro_rules! orders {
    ($program:ident, [$($query:ident),+]) => {
        worth_program! {
            pub struct $program;
            name: "orders",



    declare: [Line, Add, SupplyAmount, $($query),+],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    };
}

orders!(Orders, [Number, Prefix, Pair]);
orders!(PrefixOrders, [Number, Prefix]);

#[test]
fn unique_probes_narrow_candidates_and_return_spine_computed_values() {
    let home =
        worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act(Run::fresh(Add {
            lines: worth_query_decl::BoundedVec::new(
                [(1, "red", 1), (2, "red", 2), (3, "blue", 1)]
                    .into_iter()
                    .map(|(number, s, revision)| LineSpec {
                        number,
                        sku: sku(s),
                        revision,
                    })
                    .collect(),
            )
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    let one = pin.query(Number { number: 2 }).unwrap();
    assert!(matches!(one.plan(), QueryPlan::Ordered { .. }));
    assert_eq!(pin.rows_projected(), 1);
    let row = one.rows()[0].view().unwrap();
    assert_eq!((row.number, row.amount, row.full), (2, 75, true));
    let prefix = pin.query(Prefix { sku: sku("re") }).unwrap();
    assert!(matches!(prefix.plan(), QueryPlan::Ordered { .. }));
    assert_eq!(prefix.rows().len(), 2);
    assert_eq!(pin.rows_projected(), 3);
    let exact = pin
        .query(Pair {
            sku: sku("red"),
            revision: 2,
        })
        .unwrap();
    assert_eq!(exact.plan(), prefix.plan());
    assert_eq!(exact.rows().len(), 1);
    assert_eq!(exact.rows()[0].entity(), one.rows()[0].entity());
}

fn checkpoint_line<P>(path: &std::path::Path) -> (EntityId, EntityId, [u8; 32])
where
    P: WorthProgram + Declares<Action, Add> + Declares<Entity, Line>,
    P::Parts: worth_query_open::InstallParts<P>,
{
    let (home, _) = worth_query_open::HomeBuilder::<P>::directory(path, CreateOnly, config())
        .open()
        .unwrap();
    let who = principal(&home, "editor", EDITOR);
    let (lines, _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Add {
            lines: worth_query_decl::BoundedVec::new(vec![LineSpec {
                number: 7,
                sku: sku("red"),
                revision: 2,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let line = lines[0];
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let before = layout_digest(path, &home, 1);
    drop(home);

    (who, line.id(), before)
}

#[test]
fn adding_an_earlier_query_sharing_a_unique_probe_preserves_the_directory() {
    // The composite probe's query label moves from orders.prefix to
    // orders.exact, crossing the single-field probe orders.number.
    in_directory("shared-unique-probe", |path| {
        let (who, line, before) = checkpoint_line::<PrefixOrders>(path);
        let (home, report) =
            worth_query_open::HomeBuilder::<Orders>::directory(path, ExistingOnly, config())
                .open()
                .unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, &home, 2), before);
        let pin = home.session(who).unwrap().pin().unwrap();
        let prefix = pin.query(Prefix { sku: sku("re") }).unwrap();
        let exact = pin
            .query(Pair {
                sku: sku("red"),
                revision: 2,
            })
            .unwrap();
        assert_eq!(exact.plan(), prefix.plan());
        for page in [prefix, exact, pin.query(Number { number: 7 }).unwrap()] {
            assert!(matches!(page.plan(), QueryPlan::Ordered { .. }));
            assert_eq!(page.rows().len(), 1);
            assert_eq!(page.rows()[0].entity(), line);
        }
    });
}

#[derive(WorthQuery)]
#[worth(name = "orders.lookup", from = Line, public, require_index)]
pub struct Lookup {
    pub number: i64,
    pub sku: OrderSku,
}

#[derive(WorthQuery)]
#[worth(name = "orders.prefix", from = Line, public, require_index)]
pub struct RenamedLookup {
    pub number: i64,
    pub sku: OrderSku,
}

#[derive(WorthQuery)]
#[worth(name = "orders.lookup", from = Line, public, require_index)]
pub struct RenamedPrefix {
    #[worth(cmp = "starts_with")]
    pub sku: OrderSku,
}

orders!(OnlyPrefix, [Prefix]);
orders!(WithLookup, [Lookup, Prefix]);
orders!(SwappedNames, [RenamedLookup, RenamedPrefix]);

#[test]
fn adding_or_renaming_a_query_with_two_possible_keys_reuses_the_required_probe() {
    in_directory("alternative-unique-keys", |path| {
        let (who, line, before) = checkpoint_line::<OnlyPrefix>(path);
        let (home, report) =
            worth_query_open::HomeBuilder::<WithLookup>::directory(path, ExistingOnly, config())
                .open()
                .unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, &home, 2), before);
        {
            let pin = home.session(who).unwrap().pin().unwrap();
            let page = pin
                .query(Lookup {
                    number: 7,
                    sku: sku("red"),
                })
                .unwrap();
            assert_eq!(
                page.plan(),
                pin.query(Prefix { sku: sku("re") }).unwrap().plan()
            );
            assert_eq!(page.rows()[0].entity(), line);
        }
        drop(home);

        let (home, report) =
            worth_query_open::HomeBuilder::<SwappedNames>::directory(path, ExistingOnly, config())
                .open()
                .unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, &home, 3), before);
        let pin = home.session(who).unwrap().pin().unwrap();
        let page = pin
            .query(RenamedLookup {
                number: 7,
                sku: sku("red"),
            })
            .unwrap();
        assert_eq!(
            page.plan(),
            pin.query(RenamedPrefix { sku: sku("re") }).unwrap().plan()
        );
        assert_eq!(page.rows()[0].entity(), line);

        for program in [
            ProgramDecl::of::<OnlyPrefix>(),
            ProgramDecl::of::<WithLookup>(),
            ProgramDecl::of::<SwappedNames>(),
        ] {
            let program = program.unwrap();
            assert_eq!(program.indexes().len(), 1);
            let probe = program.indexes()[0];
            assert_eq!(probe.on(), "orders.line");
            assert_eq!(probe.kind(), IndexKind::Ordered { fields: &[1, 2] });
        }
    });
}
