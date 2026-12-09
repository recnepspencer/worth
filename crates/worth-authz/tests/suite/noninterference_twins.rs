//! S8 non-interference: twin worlds differing only in what a principal may
//! not observe give that principal bit-identical filters, orders, pages,
//! cursors, aggregates, BM25 rankings, and a silent release fence.

use worth_authz::{
    Aggregate, AggregateValue, Audience, Authorizer, DisclosedRow, Disclosure, FieldPolicy, Page,
    RankedRow, RebacPolicy, ReleaseFence, RowChange, RowFilter, RowOrder, ScopedCorpus,
    SortDirection, TextDocument,
};
use worth_expr::{
    ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionSchema, ExpressionType,
};
use worth_id::EntityId;
use worth_value::Value;

use super::twin_worlds::{
    alice, base_rows, bob, declared_view, facts, shape, twin_for, Rows, AMOUNT, NOTE, TITLE,
};
use super::world::{at, FactWorld, Seed, MAIN};

/// Everything a principal can observe of a world through this crate.
#[derive(Debug, PartialEq)]
struct Observation {
    visible: Vec<DisclosedRow>,
    pages: Vec<Page>,
    aggregates: Vec<AggregateValue>,
    ranking: Vec<RankedRow>,
}

fn filter() -> RowFilter {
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
    RowFilter::new(&admitted, &schema, &[("amount", AMOUNT)]).expect("binds")
}

fn corpus(rows: &Rows) -> ScopedCorpus {
    let mut corpus = ScopedCorpus::new(FieldPolicy::Open).expect("open field indexes");
    for (&at, values) in rows {
        let Value::Text(text) = &values[TITLE] else {
            unreachable!("titles are text")
        };
        let Ok(()) = corpus.upsert(TextDocument::new(at, text.split(' ')));
    }
    corpus
}

fn observe(who: EntityId, world: &FactWorld, rows: &Rows) -> Observation {
    let policy = RebacPolicy::new();
    let access = Authorizer::new(world, &policy)
        .access(Audience::new(who, MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let visible: Vec<DisclosedRow> = rows
        .iter()
        .filter_map(|(&at, values)| disclosure.project(at, &shape(), values).expect("projects"))
        .collect();
    let matching = filter().retain(visible.clone()).expect("filters");
    let order = RowOrder::new()
        .then_by(AMOUNT, SortDirection::Descending)
        .then_by(TITLE, SortDirection::Ascending);
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = order
            .page(matching.clone(), 3, cursor.as_ref())
            .expect("pages");
        cursor = page.next().cloned();
        pages.push(page);
        if cursor.is_none() {
            break;
        }
    }
    let aggregates = [
        Aggregate::Count,
        Aggregate::CountDisclosed(NOTE),
        Aggregate::Sum(AMOUNT),
        Aggregate::Min(AMOUNT),
        Aggregate::Max(TITLE),
    ]
    .iter()
    .map(|aggregate| aggregate.over(&matching).expect("aggregates"))
    .collect();
    let ranking = corpus(rows)
        .rank(&["alpha", "omega", "alpha"], &disclosure, 5)
        .expect("ranks");
    Observation {
        visible,
        pages,
        aggregates,
        ranking,
    }
}

fn changes<'a>(
    before: &'a Rows,
    after: &'a Rows,
    shape: &'a worth_authz::RowShape,
) -> Vec<RowChange<'a>> {
    let mut keys: Vec<_> = before.keys().chain(after.keys()).copied().collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter_map(|at| match (before.get(&at), after.get(&at)) {
            (Some(old), Some(new)) if old == new => None,
            (Some(old), Some(new)) => Some(RowChange::updated(at, shape, old, new)),
            (Some(old), None) => Some(RowChange::deleted(at, shape, old)),
            (None, Some(new)) => Some(RowChange::inserted(at, shape, new)),
            (None, None) => None,
        })
        .collect()
}

fn wakes(who: EntityId, world: &FactWorld, before: &Rows, after: &Rows) -> bool {
    let policy = RebacPolicy::new();
    let access = Authorizer::new(world, &policy)
        .access(Audience::new(who, MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let shape = shape();
    ReleaseFence::with_unchanged_rights(&disclosure)
        .wakes(&changes(before, after, &shape))
        .expect("fence decides")
}

#[test]
fn twins_differing_in_hidden_data_look_identical_to_each_principal() {
    let world = facts();
    let mut hidden_matches = 0;
    for run in 1..=8 {
        let mut seed = Seed(0x7_1135 + run);
        let rows = base_rows(&mut seed);
        for who in [alice(), bob()] {
            let twin = twin_for(who, &rows, &mut seed);
            assert_ne!(rows, twin, "the twin changes something");
            let (original, mirrored) = (observe(who, &world, &rows), observe(who, &world, &twin));
            assert!(!original.visible.is_empty() && !original.ranking.is_empty());
            assert_eq!(original, mirrored, "run {run}: hidden data reached {who:?}");
            hidden_matches += twin
                .iter()
                .filter(|(at, values)| {
                    declared_view(who, **at).is_none()
                        && matches!(&values[TITLE], Value::Text(text) if text.contains("alpha"))
                })
                .count();
        }
    }
    assert!(
        hidden_matches > 0,
        "hidden documents matching the query were exercised"
    );
}

#[test]
fn a_hidden_only_commit_releases_no_wake() {
    let world = facts();
    let mut seed = Seed(0x0f_e2ce);
    let rows = base_rows(&mut seed);
    for who in [alice(), bob()] {
        let twin = twin_for(who, &rows, &mut seed);
        assert!(!changes(&rows, &twin, &shape()).is_empty());
        assert!(
            !wakes(who, &world, &rows, &twin),
            "a hidden-only commit woke {who:?}"
        );
    }
}

#[test]
fn a_commit_to_an_observed_field_wakes_only_its_observers() {
    let world = facts();
    let mut seed = Seed(0xa11c);
    let rows = base_rows(&mut seed);
    let mut edited = rows.clone();
    let shared = super::world::row(4, 3);
    edited.get_mut(&shared).expect("row exists")[AMOUNT] = Value::Int(1_000);
    assert!(wakes(alice(), &world, &rows, &edited));
    assert!(
        !wakes(bob(), &world, &rows, &edited),
        "bob cannot see scope 4"
    );
}

#[test]
fn ranking_uses_visible_statistics_whichever_partition_path_runs() {
    let mut whole = facts();
    let mut seed = Seed(0xb25);
    let rows = base_rows(&mut seed);
    let ranked = |world: &FactWorld| observe(alice(), world, &rows).ranking;
    let by_partition = ranked(&whole);
    // A deny on a scope-4 row's ancestor-free entity forces scope 4 row by
    // row; with nothing actually denied to alice the ranking is unchanged.
    whole.deny(
        super::world::principal(99),
        &[worth_authz::Ability::Read],
        worth_authz::GrantTarget::Entity(super::world::row(4, 0).entity()),
    );
    assert!(worth_authz::FactReader::scope_has_row_denies(
        &whole,
        worth_id::ScopeKey::new(4)
    ));
    assert_eq!(ranked(&whole), by_partition);
}
