//! Read views disclose rows by the audience's rights: scopes, sensitive
//! and secret fields, and history fenced by the head's
//! rights; queries, ranking and index probes never count hidden rows.

use worth_authz::{
    Ability, Aggregate, AggregateValue, DisclosedField, GrantTarget, RowOrder, SortDirection,
};
use worth_id::ScopeKey;
use worth_ptree::Aabb;
use worth_relational::{Select, MAIN};
use worth_value::Value;

use super::fixture::{
    admit, home, label, labelled, principal, text, BOUNDS, LABEL, NODE, NOTE, READINGS, SCOPE,
};

mod ordered;
pub(super) mod secrets;

const ELSEWHERE: ScopeKey = ScopeKey::new(2);

#[test]
fn rows_outside_the_audiences_scopes_are_hidden() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let seen = labelled(&home, "seen", 1);
    let hidden = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, ELSEWHERE)?;
            tx.put(node, LABEL, vec![text("hidden"), Value::Int(1)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    let view = home.view(MAIN, reader, None).unwrap();
    assert!(view.get(seen, LABEL).unwrap().is_some());
    assert!(view.get(hidden, LABEL).unwrap().is_none());
    assert!(!view.exists(hidden).unwrap());
}

#[test]
fn a_historical_view_is_fenced_by_a_revocation_at_the_head() {
    let home = home();
    let reader = principal(4);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = labelled(&home, "old", 1);
    let then = home.branch(MAIN).unwrap().head();
    assert!(home
        .view(MAIN, reader, Some(then))
        .unwrap()
        .get(node, LABEL)
        .unwrap()
        .is_some());
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Scope(SCOPE), grant)?;
        Ok(())
    })
    .unwrap();
    assert!(home
        .view(MAIN, reader, Some(then))
        .unwrap()
        .get(node, LABEL)
        .unwrap()
        .is_none());
}

#[test]
fn selection_orders_pages_and_aggregates_only_visible_rows() {
    let home = home();
    let reader = principal(5);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    for (name, rank) in [("c", 3), ("a", 1), ("b", 2)] {
        labelled(&home, name, rank);
    }
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, ELSEWHERE)?;
        tx.put(node, LABEL, vec![text("z"), Value::Int(100)])
    })
    .unwrap();
    let view = home.view(MAIN, reader, None).unwrap();
    let order = RowOrder::new().then_by(1, SortDirection::Ascending);
    let page = view
        .select(&Select::new(LABEL).order(&order).page(2, None))
        .unwrap();
    let ranks: Vec<_> = page
        .rows()
        .iter()
        .map(|row| row.field(1).and_then(DisclosedField::value).cloned())
        .collect();
    assert_eq!(ranks, vec![Some(Value::Int(1)), Some(Value::Int(2))]);
    let next = view
        .select(&Select::new(LABEL).order(&order).page(2, page.next()))
        .unwrap();
    assert_eq!(next.rows().len(), 1);
    assert_eq!(
        view.aggregate(&Select::new(LABEL), Aggregate::Sum(1))
            .unwrap(),
        AggregateValue::Sum(6)
    );
}

#[test]
fn text_ranking_scores_only_visible_documents() {
    let home = home();
    let reader = principal(6);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let (visible, hidden) = home
        .act(MAIN, |tx| {
            let visible = label(tx, "v", 1);
            tx.put(visible, NOTE, vec![text("quarterly ledger review")])?;
            let hidden = tx.create(NODE, 0, ELSEWHERE)?;
            tx.put(hidden, NOTE, vec![text("ledger ledger ledger")])?;
            Ok((visible, hidden))
        })
        .unwrap()
        .0;
    let ranked = home
        .view(MAIN, reader, None)
        .unwrap()
        .rank(NOTE, &["ledger"], 10)
        .unwrap();
    assert_eq!(
        ranked
            .iter()
            .map(|row| row.row().entity())
            .collect::<Vec<_>>(),
        vec![visible]
    );
    assert_ne!(ranked[0].row().entity(), hidden);
}

fn bounds(low: i64, high: i64) -> Vec<Value> {
    [low, low, low, high, high, high]
        .into_iter()
        .map(Value::Int)
        .collect()
}

#[test]
fn spatial_queries_see_an_actions_uncommitted_boxes() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    let node = label(&mut tx, "boxed", 1);
    tx.put(node, BOUNDS, bounds(0, 10)).unwrap();
    let query = Aabb::new([5, 5, 5], [6, 6, 6]).unwrap();
    assert_eq!(tx.spatial(BOUNDS, &query).unwrap(), vec![node]);
    home.commit(tx).into_result().unwrap();
    let reader = principal(7);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    assert_eq!(
        home.view(MAIN, reader, None)
            .unwrap()
            .spatial(BOUNDS, &query)
            .unwrap(),
        vec![node]
    );
}

#[test]
fn ordered_index_and_arena_answer_from_the_committed_head() {
    let home = home();
    let reader = principal(8);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let (low, high) = (labelled(&home, "low", 2), labelled(&home, "high", 9));
    home.act(MAIN, |tx| {
        tx.put(low, READINGS, vec![Value::Int(4), Value::Int(5)])
    })
    .unwrap();
    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        view.ordered(LABEL, 1, Value::Int(5)..=Value::Int(10))
            .unwrap(),
        vec![high]
    );
    let arena = view.arena(READINGS, 0).unwrap().unwrap();
    assert_eq!(
        (arena.entities(), arena.values()),
        (&[low][..], &[4, 5][..])
    );
}

#[test]
fn why_changed_and_diff_report_visible_history() {
    let home = home();
    let reader = principal(9);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = labelled(&home, "n", 1);
    let first = home.branch(MAIN).unwrap().head();
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![text("n"), Value::Int(2)])
    })
    .unwrap();
    let second = home.branch(MAIN).unwrap().head();
    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        view.why_changed(node, LABEL, 10).unwrap(),
        vec![second, first]
    );
    let diff = view
        .diff_from(&home.view(MAIN, reader, Some(first)).unwrap())
        .unwrap();
    assert!(diff
        .iter()
        .any(|row| row.entity == node && row.aspect == LABEL));
}

#[test]
fn batch_disclosure_preserves_requested_cells_and_omits_hidden_and_absent_rows() {
    use super::fixture::GUARDED;
    use worth_authz::DisclosedOptional;
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let ((a, b, hidden), _) = home
        .act(MAIN, |tx| {
            let a = tx.create(NODE, 0, SCOPE)?;
            let b = tx.create(NODE, 0, SCOPE)?;
            tx.put(a, NOTE, vec![text("a")])?;
            let hidden = tx.create(NODE, 0, ELSEWHERE)?;
            Ok((a, b, hidden))
        })
        .unwrap();
    let view = home.view(MAIN, reader, None).unwrap();
    let absent = worth_id::EntityId::new(NODE, u64::MAX, 0);
    let aspects = [GUARDED, NOTE, NOTE];
    let mut ids = [a, b];
    ids.sort();
    let batch = view
        .fields_many(&[ids[1], hidden, absent, ids[0], b], &aspects)
        .unwrap();
    assert_eq!(view.aspects_read(), 6);
    assert_eq!(view.rows_disclosed(), 2);
    let expected = ids.map(|id| view.fields(id, &aspects).unwrap().unwrap());
    assert_eq!(batch, expected);
    for (row, cells) in batch {
        assert_eq!(cells[0], DisclosedOptional::Withheld);
        assert_eq!(cells[1], cells[2]);
        if row.entity() == a {
            assert_eq!(cells[1], DisclosedOptional::Present(vec![text("a")].into()));
        } else {
            assert_eq!(cells[1], DisclosedOptional::Absent);
        }
    }
    assert!(view.fields_many(&[], &aspects).unwrap().is_empty());
    assert_eq!(view.fields_many(&[a, b], &[]).unwrap().len(), 2);
}
