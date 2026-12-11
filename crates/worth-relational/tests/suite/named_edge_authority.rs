//! Naming an edge must preserve its relation's target and cleanup rules.
use worth_authz::Ability;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    Home, NameInput, NameSpec, NamingBatch, NamingScheme, OfRelation, RelationDecl, RelationEdge,
    RelationName, Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw};

use super::fixture::{admit, clock, open, principal, LINK, NAMES, NODE, OTHER, SCOPE};

fn named_link() -> (Home, EntityId, EntityId, RelationName) {
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .naming(NamingScheme::new(NAMES))
        .relation(
            RelationDecl::new(LINK, NODE, OTHER)
                .target_ability(Ability::Read)
                .laws(&[
                    GraphLaw::CrossContext,
                    GraphLaw::OnDelete(DeleteRule::Detach),
                ]),
        )
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let catalog = ScopeKey::new(2);
    let (writer, curator) = (principal(1), principal(2));
    let edit = &[Ability::Read, Ability::Write];
    admit(&home, writer, SCOPE, edit);
    admit(&home, writer, catalog, &[Ability::Read]);
    admit(&home, curator, catalog, edit);
    let ((from, to, name), _) = home
        .act(MAIN, |tx| {
            let from = tx.create(NODE, 0, SCOPE)?;
            let to = tx.create(OTHER, 0, catalog)?;
            tx.relate(LINK, from, to)?;
            let mut batch = NamingBatch::<OfRelation>::new();
            batch.birth(
                RelationEdge::new(LINK, from, to),
                NameSpec::new(NAMES, b"link"),
            );
            let name = tx.name(&batch)?[0][0];
            Ok((from, to, name))
        })
        .unwrap();
    (home, from, to, name)
}

#[test]
fn explicit_edits_of_a_named_edge_are_not_detach_cleanup() {
    let (home, from, to, name) = named_link();
    let curator = principal(2);
    let mut tx = home.begin(MAIN, Some(curator)).unwrap();
    tx.unrelate(LINK, from, to).unwrap();
    tx.delete(to).unwrap();
    assert!(matches!(
        home.commit(tx, None).into_result(),
        Err(worth_relational::Error::Authz(_))
    ));
    // Editing the name is the actor's write even if deletion also
    // cleans up this edge. Exercise both orders.
    for delete_first in [false, true] {
        let mut tx = home.begin(MAIN, Some(curator)).unwrap();
        let mut batch = NamingBatch::<OfRelation>::new();
        if delete_first {
            tx.delete(to).unwrap();
            let op = batch.birth(
                RelationEdge::new(LINK, from, to),
                NameSpec::new(NAMES, b"other"),
            );
            batch.retire(NameInput::Minted { op, part: 0 });
            tx.name(&batch).unwrap();
        } else {
            batch.retire(NameInput::Existing(name));
            tx.name(&batch).unwrap();
            tx.delete(to).unwrap();
        }
        assert!(
            matches!(
                home.commit(tx, None).into_result(),
                Err(worth_relational::Error::Authz(_))
            ),
            "delete first {delete_first}"
        );
    }
}

#[test]
fn named_edges_preserve_link_and_detach_authority() {
    let (home, from, to, _) = named_link();
    let (writer, curator) = (principal(1), principal(2));
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    tx.unrelate(LINK, from, to).unwrap();
    home.commit(tx, None).into_result().unwrap();
    home.undo(MAIN, None).unwrap();
    let edge = RelationEdge::new(LINK, from, to);
    assert!(home
        .view(MAIN, writer, None)
        .unwrap()
        .relation_name_of(edge)
        .unwrap()
        .is_some());
    let mut tx = home.begin(MAIN, Some(curator)).unwrap();
    tx.delete(to).unwrap();
    home.commit(tx, None).into_result().unwrap();
    assert!(home
        .begin(MAIN, None)
        .unwrap()
        .targets(LINK, from)
        .unwrap()
        .is_empty());
}
