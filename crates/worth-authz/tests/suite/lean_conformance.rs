//! Executable conformance with the Lean models in `proofs/lean/authz`: each
//! fixture is read from the Lean source, run through production, and compared
//! with the vector Lean proves by `decide`.

use worth_authz::{
    Ability, AbilityId, Aggregate, AggregateValue, Audience, Authorizer, ClosureDelta,
    ClosureIndex, DisclosedOptional, DisclosedRow, Disclosure, FieldPolicy, GrantTarget,
    RebacPolicy, Rights, RowFilter, RowOrder, RowRef, RowShape, SortDirection,
};
use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use super::world::{at, principal, row, FactWorld, MAIN};

const REACHABILITY: &str = include_str!("../../../../proofs/lean/authz/RebacReachability.lean");
const EARLY_EXIT: &str = include_str!("../../../../proofs/lean/authz/RebacEarlyExit.lean");
const DISCLOSURE: &str =
    include_str!("../../../../proofs/lean/authz/FieldDisclosureNonInterference.lean");
const SEPARATION: &str = include_str!("../../../../proofs/lean/authz/BranchDataSeparation.lean");

/// The body of the Lean definition `name`: the rest of its line and the
/// indented lines continuing it.
pub(super) fn definition<'a>(lean: &'a str, name: &str) -> &'a str {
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
pub(super) fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .map(|digits| digits.parse().expect("a number"))
        .collect()
}

/// The abilities of every `[..]` list in a Lean list of lists.
fn ability_lists(text: &str) -> Vec<Vec<Ability>> {
    let lists = text
        .trim()
        .strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'));
    lists
        .expect("a list of lists")
        .split(']')
        .filter(|list| list.contains('['))
        .map(|list| {
            numbers(list)
                .iter()
                .map(|&at| Ability::ALL[at as usize])
                .collect()
        })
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

/// The Lean model's `filterAbove 1 10`: a disclosed amount above ten.
fn amount_above_ten() -> RowFilter {
    RowFilter::new([1], |values| {
        Ok(matches!(values, [Value::Int(amount)] if *amount > 10))
    })
}

/// The Lean fixture's filtered view, as principal 1 observes it in production.
/// The model places a row by its id alone, so each row stands in a scope of
/// its own, the later ids in the lower scopes.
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
                .project(
                    RowRef::new(
                        row(1, *id).entity(),
                        ScopeKey::__from_raw_storage(u64::MAX - id),
                    ),
                    &shape,
                    &values,
                )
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

/// `encodeOptional` of production's projection of one `optionalCases` row:
/// `0` withheld, `1` absent, `2 + v` present `v`.
fn production_optional(case: &[u64]) -> u64 {
    let [read, sensitive, reveal, policy, set, value] = case else {
        panic!("a six-number case");
    };
    let abilities: Vec<Ability> = [
        (*read, Ability::Read),
        (*sensitive, Ability::ReadSensitive),
        (*reveal, Ability::Reveal),
    ]
    .into_iter()
    .filter_map(|(held, ability)| (held == 1).then_some(ability))
    .collect();
    let policy_of = match policy {
        2 => FieldPolicy::Secret,
        1 => FieldPolicy::Sensitive,
        _ => FieldPolicy::Open,
    };
    disclosed_optional(&abilities, policy_of, *set == 1, *value)
}

/// What production discloses of an optional field of `policy` to an audience
/// holding `abilities` on the row, encoded as `encodeOptional`.
fn disclosed_optional(abilities: &[Ability], policy: FieldPolicy, set: bool, value: u64) -> u64 {
    let mut world = FactWorld::new();
    if !abilities.is_empty() {
        world.allow(
            principal(1),
            abilities,
            GrantTarget::Entity(row(1, 0).entity()),
        );
    }
    let declared = match policy {
        FieldPolicy::Capability(gate) => Rights::NONE.with(Ability::Custom(gate)),
        FieldPolicy::Open | FieldPolicy::Sensitive | FieldPolicy::Secret => Rights::NONE,
    };
    let rules = RebacPolicy::new().with_abilities(declared);
    let access = Authorizer::new(&world, &rules)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access)
        .row(row(1, 0), &RowShape::new([policy]))
        .expect("disclosure");
    match disclosure.optional(0, || set.then_some(value)) {
        DisclosedOptional::Withheld => 0,
        DisclosedOptional::Absent => 1,
        DisclosedOptional::Present(value) => 2 + value,
    }
}

#[test]
fn production_capability_fields_match_the_lean_capability_vector() {
    let gate = AbilityId::named("lean.disclosure", "gate");
    let produced: Vec<u64> = numbers(definition(DISCLOSURE, "capabilityCases"))
        .chunks(5)
        .map(|case| {
            let [read, sensitive, held, set, value] = case else {
                panic!("a five-number case");
            };
            let abilities: Vec<Ability> = [
                (*read, Ability::Read),
                (*sensitive, Ability::ReadSensitive),
                (*held, Ability::Custom(gate)),
            ]
            .into_iter()
            .filter_map(|(held, ability)| (held == 1).then_some(ability))
            .collect();
            disclosed_optional(&abilities, FieldPolicy::Capability(gate), *set == 1, *value)
        })
        .collect();
    assert_eq!(
        produced,
        numbers(definition(DISCLOSURE, "capabilityVector"))
    );
}

#[test]
fn production_row_decisions_match_the_lean_separation_vector() {
    let mut world = FactWorld::new();
    for (subject, target, allow, abilities) in
        rights_grants(definition(SEPARATION, "fixtureGrants"))
    {
        let granted: Vec<Ability> = abilities
            .iter()
            .map(|&at| Ability::ALL[at as usize])
            .collect();
        let target = match target {
            0 => GrantTarget::Branch(MAIN),
            _ => GrantTarget::Entity(row(1, 0).entity()),
        };
        match allow {
            true => world.allow(principal(subject), &granted, target),
            false => world.deny(principal(subject), &granted, target),
        };
    }
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let decided: Vec<bool> = ability_lists(definition(SEPARATION, "fixtureNeeds"))
        .iter()
        .map(|needed| {
            access
                .allows(row(1, 0), worth_authz::Rights::of(needed))
                .expect("decision")
        })
        .collect();
    assert_eq!(decided, proved_bools(SEPARATION, "separation_vector"));
}

#[test]
fn production_optional_fields_match_the_lean_optional_vector() {
    let produced: Vec<u64> = numbers(definition(DISCLOSURE, "optionalCases"))
        .chunks(6)
        .map(production_optional)
        .collect();
    assert_eq!(produced, numbers(definition(DISCLOSURE, "optionalVector")));
}

/// The `⟨subject, target, allow, [abilities]⟩` grants written in `text`.
fn rights_grants(text: &str) -> Vec<(u64, u64, bool, Vec<u64>)> {
    text.split('⟨')
        .skip(1)
        .map(|grant| {
            let grant = &grant[..grant.find('⟩').expect("a closed grant")];
            let head: Vec<&str> = grant.splitn(4, ',').map(str::trim).collect();
            let number = |at: usize| head[at].parse::<u64>().expect("a number");
            (number(0), number(1), head[2] == "true", numbers(head[3]))
        })
        .collect()
}

/// The booleans a Lean theorem `name : _ = [..]` proves.
fn proved_bools(lean: &str, name: &str) -> Vec<bool> {
    let line = lean
        .lines()
        .find(|line| line.starts_with(&format!("theorem {name} ")))
        .unwrap_or_else(|| panic!("Lean proves {name}"));
    let list = &line[line.rfind('[').expect("a list") + 1..line.rfind(']').expect("closed")];
    list.split(',').map(|word| word.trim() == "true").collect()
}

/// What production decides on the Lean early-exit fixture, need by need,
/// with the reader's deny voucher answered truthfully.
fn early_exit_decisions(grants: &[(u64, u64, bool, Vec<u64>)]) -> Vec<bool> {
    use super::counting_facts::{CountingFacts, Voucher};
    let mut world = FactWorld::new();
    for depth in 1..5 {
        world.relate(row(1, depth - 1).entity(), row(1, depth).entity());
    }
    for (subject, target, allow, abilities) in grants {
        let granted: Vec<Ability> = abilities
            .iter()
            .map(|&at| Ability::ALL[at as usize])
            .collect();
        let target = GrantTarget::Entity(row(1, *target).entity());
        match allow {
            true => world.allow(principal(*subject), &granted, target),
            false => world.deny(principal(*subject), &granted, target),
        };
    }
    let facts = CountingFacts::new(&world, Voucher::Honest);
    let policy = RebacPolicy::new().inherit_through(super::world::PARENT);
    let access = Authorizer::new(&facts, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    ability_lists(definition(EARLY_EXIT, "exitNeeds"))
        .iter()
        .map(|needed| {
            access
                .allows(row(1, 0), worth_authz::Rights::of(needed))
                .expect("decision")
        })
        .collect()
}

#[test]
fn production_early_exit_matches_the_lean_exit_vectors() {
    let allows = rights_grants(definition(EARLY_EXIT, "exitAllows"));
    let mut denies = allows.clone();
    denies.extend(rights_grants(definition(EARLY_EXIT, "exitDenies")));
    assert_eq!(allows.len(), 3);
    assert_eq!(
        early_exit_decisions(&allows),
        proved_bools(EARLY_EXIT, "early_exit_vector")
    );
    assert_eq!(
        early_exit_decisions(&denies),
        proved_bools(EARLY_EXIT, "deny_vector")
    );
}
