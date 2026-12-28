use super::*;
use worth_relational::{CausalBudget, ReadView};

#[test]
fn a_historical_graph_looks_up_each_rank_once() {
    const N: u64 = 5_000;
    let db = Race::new(ranked_schema());
    let scope = ScopeKey::__from_raw_storage(1);
    let mut members = Vec::new();
    let root = db.seeded(scope, |tx| {
        let team = tx.create_owner(TEAM, scope).unwrap();
        for rank in 1..=N {
            let id = tx.create_child(MEMBER, team).unwrap();
            tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
            members.push(id);
        }
    });
    let view =
        |root, commit| ReadView::at(db.schema.clone(), root, actor().unwrap(), commit).unwrap();
    let head = view(root.clone(), None);
    let mut tx = db.begin(&root, 2);
    tx.put(members[0], TAG, vec![Value::Bool(true)]).unwrap();
    let later = db.publish(&root, &db.seal(tx), 2);
    let old = view(later, Some(head.commit()));
    let budget = CausalBudget {
        max_depth: 3,
        max_nodes: 8,
    };
    for id in members.iter().take(2) {
        assert_eq!(
            old.impact(*id, RANK, budget).unwrap(),
            head.impact(*id, RANK, budget).unwrap()
        );
        assert_eq!(old.causal_rank_lookups(), N);
    }
}
