//! One branch moves an entity to another partition while the other deletes
//! it. Keeping the move keeps the entity whole, links included, as keeping
//! an edit does; taking the delete leaves nothing of it.

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, ScopeKey};
use worth_relational::{
    cluster_of, AspectDecl, ConflictKind, DurabilityPolicy, RelationDecl, Resolutions, Schema,
    Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw, Value};

use super::fixture::{clock, open, text, LABEL, LINK, NODE, SCOPE};

const ELSEWHERE: ScopeKey = ScopeKey::new(2);

/// Labelled nodes whose links may cross partitions and go with either end.
fn linking() -> Home {
    let laws = [
        GraphLaw::CrossContext,
        GraphLaw::OnDelete(DeleteRule::Detach),
    ];
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(LINK, NODE, NODE).laws(&laws))
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    open(&RamDisk::new(), schema, &clock())
}

/// `first -> moved -> last` on `MAIN`, then a fork of it.
fn linked(home: &Home) -> ([EntityId; 3], BranchId) {
    let nodes = home.act(MAIN, |tx| {
        let mut made = [None; 3];
        for (slot, name) in made.iter_mut().zip(["first", "moved", "last"]) {
            let node = tx.create(NODE, cluster_of(SCOPE), SCOPE)?;
            tx.put(node, LABEL, vec![text(name)])?;
            *slot = Some(node);
        }
        let nodes = made.map(Option::unwrap);
        tx.relate(LINK, nodes[0], nodes[1])?;
        tx.relate(LINK, nodes[1], nodes[2])?;
        Ok(nodes)
    });
    let durable = DurabilityPolicy::PowerLossDurable;
    (
        nodes.unwrap().0,
        home.fork(MAIN, durable, ForkNote::None).unwrap(),
    )
}

/// Where the middle node is and its label, with every link into and out of it.
type Held = (Option<(ScopeKey, Vec<Value>)>, Vec<(EntityId, EntityId)>);

fn held(home: &Home, [first, node, _]: [EntityId; 3]) -> Held {
    let mut tx = home.begin(MAIN, None).unwrap();
    let placed = tx.scope_of(node).unwrap();
    let mut links = Vec::new();
    for from in [Some(first), placed.map(|_| node)].into_iter().flatten() {
        links.extend((tx.targets(LINK, from).unwrap().into_iter()).map(|to| (from, to)));
    }
    let label = placed.map(|scope| (scope, tx.get(node, LABEL).unwrap().unwrap()));
    (label, links)
}

/// Merges `fork` into `MAIN`, every conflict settled for `side`. Taking
/// the delete shows the rows the move carried along in a second preview.
fn merge_keeping(home: &Home, fork: BranchId, side: Side) {
    let mut options = MergeOptions::default();
    for _ in 0..2 {
        let preview = home
            .preview_merge(MAIN, fork, &options.resolutions)
            .unwrap();
        for conflict in &preview.conflicts {
            assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
            options.resolutions.choose(conflict, side);
        }
    }
    assert_ne!(
        options.resolutions,
        Resolutions::new(),
        "the delete and the move conflict"
    );
    home.merge_branch(MAIN, fork, &options, None).unwrap();
}

#[test]
fn an_entity_one_branch_moved_and_the_other_deleted_is_kept_or_goes_whole() {
    for mover in [Side::Target, Side::Source] {
        for kept in [Side::Target, Side::Source] {
            let home = linking();
            let (nodes, fork) = linked(&home);
            let (moves, deletes) = match mover {
                Side::Target => (MAIN, fork),
                Side::Source => (fork, MAIN),
            };
            home.act(moves, |tx| tx.move_scope(nodes[1], ELSEWHERE))
                .unwrap();
            home.act(deletes, |tx| tx.delete(nodes[1])).unwrap();
            merge_keeping(&home, fork, kept);
            let [first, moved, last] = nodes;
            let expected = if kept == mover {
                let links = vec![(first, moved), (moved, last)];
                (Some((ELSEWHERE, vec![text("moved")])), links)
            } else {
                (None, Vec::new())
            };
            assert_eq!(
                held(&home, nodes),
                expected,
                "{mover:?} moved, {kept:?} kept"
            );
        }
    }
}
