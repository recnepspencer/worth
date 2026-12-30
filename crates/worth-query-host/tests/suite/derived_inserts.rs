//! Required lookups over the keys of rows with computed fields.
use super::fixture::{config, principal, text, EDITOR};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthQuery,
    WorthSchema,
};
use worth_query_host::{Acted, Home, QueryPlan, RamDisk, RamMedia, Run};

#[derive(WorthSchema)]
#[worth(entity = "orders.line", unique(number), unique(sku, revision))]
pub struct Line {
    pub number: i64,
    pub sku: BoundedString<16>,
    pub revision: i64,
    pub quantity: i64,
    #[worth(derived = "quantity * unit_price")]
    pub amount: i64,
    pub unit_price: i64,
    #[worth(derived = "quantity == 3")]
    pub full: bool,
}

#[derive(WorthAction)]
#[worth(action = "orders.add", writes(Line))]
pub struct Add {}

#[derive(WorthQuery)]
#[worth(query(name = "orders.number", from = Line, public, require_index))]
pub struct Number {
    pub number: i64,
}

#[derive(WorthQuery)]
#[worth(query(name = "orders.prefix", from = Line, public, require_index))]
pub struct Prefix {
    #[worth(cmp = "starts_with")]
    pub sku: BoundedString<16>,
}

#[derive(WorthQuery)]
#[worth(query(name = "orders.exact", from = Line, public, require_index))]
pub struct Pair {
    pub sku: BoundedString<16>,
    pub revision: i64,
}

worth_program! {
    pub struct Orders;
    name: "orders",
    entities: [Line],
    queries: [Number, Prefix, Pair],
    actions: [Add],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn unique_probes_narrow_candidates_and_return_spine_computed_values() {
    let home = Home::<Orders>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act::<Add, _>(Run::Fresh, editor.principal(), None, |w| {
            for (number, sku, revision) in [(1, "red", 1), (2, "red", 2), (3, "blue", 1)] {
                let row = NewLine {
                    number,
                    sku: text(sku),
                    revision,
                    quantity: 3,
                    unit_price: 25,
                }
                .build()?;
                assert_eq!((row.amount, row.full), (0, false));
                w.insert(row)?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    let one = pin.query(Number { number: 2 }).unwrap();
    assert!(matches!(one.plan(), QueryPlan::Ordered { .. }));
    assert_eq!(pin.rows_projected(), 1);
    let row = one.rows()[0].view().unwrap();
    assert_eq!((row.number, row.amount, row.full), (2, 75, true));
    let prefix = pin.query(Prefix { sku: text("re") }).unwrap();
    assert!(matches!(prefix.plan(), QueryPlan::Ordered { .. }));
    assert_eq!(prefix.rows().len(), 2);
    assert_eq!(pin.rows_projected(), 3);
    let exact = pin
        .query(Pair {
            sku: text("red"),
            revision: 2,
        })
        .unwrap();
    assert_eq!(exact.plan(), prefix.plan());
    assert_eq!(exact.rows().len(), 1);
    assert_eq!(exact.rows()[0].entity(), one.rows()[0].entity());
}

worth_program! {
    pub struct PrefixOrders;
    name: "orders",
    entities: [Line],
    queries: [Number, Prefix],
    actions: [Add],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn adding_an_earlier_query_sharing_a_unique_probe_preserves_the_directory() {
    use super::directory_open::{in_directory, layout_digest};
    use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};

    // The composite probe's query label moves from orders.prefix to
    // orders.exact, crossing the single-field probe orders.number.
    in_directory("shared-unique-probe", |path| {
        let (home, _) = Home::<PrefixOrders>::directory(path, CreateOnly, config())
            .open()
            .unwrap();
        let who = principal(&home, "editor", EDITOR);
        let (line, _) = home
            .session(who)
            .unwrap()
            .act::<Add, _>(Run::Fresh, who, None, |w| {
                w.insert(
                    NewLine {
                        number: 7,
                        sku: text("red"),
                        revision: 2,
                        quantity: 3,
                        unit_price: 25,
                    }
                    .build()?,
                )
            })
            .and_then(Acted::executed)
            .unwrap();
        home.checkpoint().unwrap();
        let before = layout_digest(path, home.storage(), 1);
        drop(home);

        let (home, report) = Home::<Orders>::directory(path, ExistingOnly, config())
            .open()
            .unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, home.storage(), 2), before);
        let pin = home.session(who).unwrap().pin().unwrap();
        let prefix = pin.query(Prefix { sku: text("re") }).unwrap();
        let exact = pin
            .query(Pair {
                sku: text("red"),
                revision: 2,
            })
            .unwrap();
        assert_eq!(exact.plan(), prefix.plan());
        for page in [prefix, exact, pin.query(Number { number: 7 }).unwrap()] {
            assert!(matches!(page.plan(), QueryPlan::Ordered { .. }));
            assert_eq!(page.rows().len(), 1);
            assert_eq!(page.rows()[0].entity(), line.id());
        }
    });
}
