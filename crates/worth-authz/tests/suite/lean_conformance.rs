//! Executable conformance with the Lean models in `proofs/lean/authz`: each
//! fixture is read from the Lean source, run through production, and compared
//! with the vector Lean proves by `decide`.

use worth_authz::{
    Ability, Aggregate, AggregateValue, Audience, Authorizer, ClosureDelta, ClosureIndex,
    DisclosedRow, Disclosure, FieldPolicy, GrantTarget, RebacPolicy, RowFilter, RowOrder, RowShape,
    SortDirection,
};
use worth_expr::{
    ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionSchema, ExpressionType,
};
use worth_id::EntityId;
use worth_value::Value;

use super::world::{at, principal, row, FactWorld, MAIN};

const REACHABILITY: &str = include_str!("../../../../proofs/lean/authz/RebacReachability.lean");
const DISCLOSURE: &str =
    include_str!("../../../../proofs/lean/authz/FieldDisclosureNonInterference.lean");

/// The body of the Lean definition `name`: the rest of its line and the
/// indented lines continuing it.
fn definition<'a>(lean: &'a str, name: &str) -> &'a str {
    let start = lean
        .find(&format!("\ndef {name} "))
        .unwrap_or_else(|| panic!("Lean defines {name}"));
    let body = &lean[start + 1..];
    let body = &body[body.find(":=").expect("a body") + 2..];
    let end = body
        .match_indices('\n')
        .map(|(at, _)| at)
        .find(|&at| !body[at + 1..].starts_with(' '))
        .unwrap_or(body.len());
    &body[..end]
}

/// Every natural number in `text`, in order.
fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .map(|digits| digits.parse().expect("a number"))
        .collect()
}

fn pairs(lean: &str, name: &str) -> Vec<(u64, u64)> {
    numbers(definition(lean, name))
        .chunks(2)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

fn node(slot: u64) -> EntityId {
    principal(slot)
}

#[test]
fn closure_after_the_lean_delta_matches_closure_vector() {
    let edges = pairs(REACHABILITY, "fixtureEdges");
    let mut index =
        ClosureIndex::from_edges(edges.iter().map(|&(from, to)| (node(from), node(to))));
    let mut delta = ClosureDelta::new();
    for (from, to) in pairs(REACHABILITY, "fixtureDropped") {
        delta.remove(node(from), node(to));
    }
    for (from, to) in pairs(REACHABILITY, "fixtureFresh") {
        delta.add(node(from), node(to));
    }
    let update = index.apply(&delta).expect("delta applies");
    assert!(
        !update.rebuilt(),
        "the fixture exercises rederivation, not rebuild"
    );
    let produced: Vec<u64> = index
        .pairs()
        .flat_map(|(from, to)| [from.slot(), to.slot()])
        .collect();
    assert_eq!(produced, numbers(definition(REACHABILITY, "closureVector")));
}

/// `fixtureRows` as `(id, abilities, values)`, rights resolved by name.
fn fixture_rows() -> Vec<(u64, Vec<Ability>, Vec<i64>)> {
    definition(DISCLOSURE, "fixtureRows")
        .split('⟨')
        .skip(1)
        .map(|literal| {
            let literal = &literal[..literal.find('⟩').expect("a closed row")];
            let mut parts = literal.splitn(3, ", ");
            let id = parts
                .next()
                .expect("an id")
                .trim()
                .parse()
                .expect("a numeric id");
            let abilities = match parts.next().expect("rights").trim() {
                "readOnly" => vec![Ability::Read],
                "readAll" => vec![Ability::Read, Ability::ReadSensitive],
                "hidden" => vec![],
                other => panic!("unmodelled rights {other}"),
            };
            let values = numbers(parts.next().expect("values"))
                .into_iter()
                .map(|v| v as i64)
                .collect();
            (id, abilities, values)
        })
        .collect()
}

fn amount_above_ten() -> RowFilter {
    let schema = ExpressionSchema::builder()
        .operand("amount", ExpressionType::INT64)
        .expect("operand")
        .build();
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let admitted = ExpressionDraft::parse("amount > 10")
        .expect("parses")
        .admit(&schema, &catalog, profile)
        .expect("admits");
    RowFilter::new(&admitted, &schema, &[("amount", 1)]).expect("binds")
}

/// The Lean fixture's filtered view, as principal 1 observes it in production.
fn production_view() -> Vec<DisclosedRow> {
    let rows = fixture_rows();
    let mut world = FactWorld::new();
    for (id, abilities, _) in &rows {
        if !abilities.is_empty() {
            world.allow(
                principal(1),
                abilities,
                GrantTarget::Entity(row(1, *id).entity()),
            );
        }
    }
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Open, FieldPolicy::Sensitive]);
    let visible = rows
        .iter()
        .filter_map(|(id, _, values)| {
            let values: Vec<Value> = values.iter().map(|&v| Value::Int(v)).collect();
            disclosure
                .project(row(1, *id), &shape, &values)
                .expect("projects")
        })
        .collect();
    amount_above_ten().retain(visible).expect("filters")
}

#[test]
fn production_pages_match_the_lean_page_order_vector() {
    let view = production_view();
    let order = RowOrder::new().then_by(1, SortDirection::Descending);
    let first = order.page(view.clone(), 2, None).expect("first page");
    let second = order.page(view, 2, first.next()).expect("second page");
    let ids: Vec<u64> = first
        .rows()
        .iter()
        .chain(second.rows())
        .map(|disclosed| disclosed.row().entity().slot())
        .collect();
    assert_eq!(ids, numbers(definition(DISCLOSURE, "pageOrderVector")));
}

#[test]
fn production_aggregates_match_the_lean_aggregate_vector() {
    let view = production_view();
    let count = |value| match value {
        AggregateValue::Count(count) => count,
        AggregateValue::Sum(sum) => u64::try_from(sum).expect("a natural sum"),
        other => panic!("unexpected {other:?}"),
    };
    let produced: Vec<u64> = [
        Aggregate::Count,
        Aggregate::Sum(1),
        Aggregate::CountDisclosed(2),
    ]
    .into_iter()
    .map(|aggregate| count(aggregate.over(&view).expect("aggregates")))
    .collect();
    assert_eq!(produced, numbers(definition(DISCLOSURE, "aggregateVector")));
}
