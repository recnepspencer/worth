//! Naming an edge must preserve its relation's target and cleanup rules.
use worth_authz::Ability;
use worth_home::{Home, ReplayActor, ReplayAs};
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    NameInput, NameSpec, NamingBatch, NamingScheme, OfRelation, RelationDecl, RelationEdge,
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
    let catalog = ScopeKey::__from_raw_storage(2);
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
fn moving_a_link_target_with_or_without_a_name_needs_no_access_to_the_source() {
    for named in [false, true] {
        let (home, from, to, name) = named_link();
        let dest = ScopeKey::__from_raw_storage(3);
        let curator = principal(2);
        admit(&home, curator, dest, &[Ability::Read, Ability::Write]);
        admit(&home, principal(1), dest, &[Ability::Read]);
        if !named {
            let mut batch = NamingBatch::<OfRelation>::new();
            batch.retire(NameInput::Existing(name));
            home.act(MAIN, |tx| tx.name(&batch)).unwrap();
        }
        let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
        tx.move_scope(to, dest).unwrap();
        home.commit(tx).into_result().unwrap();
        let mut landed = home.begin(MAIN, None).unwrap();
        assert_eq!(landed.scope_of(to).unwrap(), Some(dest));
        assert_eq!(landed.targets(LINK, from).unwrap(), [to]);
        let view = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(
            view.relation_name_of(RelationEdge::new(LINK, from, to))
                .unwrap(),
            named.then_some(name)
        );
        home.undo(&home.expected_head(MAIN).unwrap(), Some(curator))
            .unwrap();
        home.expected_head(MAIN)
            .and_then(|head| home.redo(&head, &head, Some(curator.into())))
            .unwrap();
    }
}

#[test]
fn replaying_a_named_link_target_move_needs_no_write_on_the_source() {
    let (home, from, to, name) = named_link();
    let curator = principal(2);
    let dest = ScopeKey::__from_raw_storage(3);
    admit(&home, curator, dest, &[Ability::Read, Ability::Write]);
    admit(&home, curator, SCOPE, &[Ability::Read]);
    let by = ReplayActor::Principal(ReplayAs {
        actor: curator.into(),
        source: MAIN,
    });
    home.act(MAIN, |tx| tx.move_scope(to, dest)).unwrap();
    let change = home.branch(MAIN).unwrap().head();
    home.undo(&home.expected_head(MAIN).unwrap(), Some(curator))
        .unwrap();
    let picked = home.cherry_pick(MAIN, change, by, None).unwrap();
    let check = |scope| {
        assert_eq!(
            home.begin(MAIN, None).unwrap().scope_of(to).unwrap(),
            Some(scope)
        );
        let view = home.view(MAIN, curator, None).unwrap();
        assert_eq!(
            view.relation_name_of(RelationEdge::new(LINK, from, to))
                .unwrap(),
            Some(name)
        );
    };
    check(dest);
    home.revert_commit(MAIN, picked.commit().unwrap(), by, None)
        .unwrap();
    check(ScopeKey::__from_raw_storage(2));
}

#[test]
fn a_repeated_preserve_before_a_move_still_requires_holder_disclosure() {
    let (home, from, to, name) = named_link();
    let writer = principal(1);
    let dest = ScopeKey::__from_raw_storage(3);
    admit(&home, writer, dest, &[Ability::Write]);
    let mut batch = NamingBatch::<OfRelation>::new();
    batch.preserve(NameInput::Existing(name), RelationEdge::new(LINK, from, to));
    home.act(MAIN, |tx| tx.name(&batch)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
    tx.name(&batch).unwrap();
    tx.move_scope(from, dest).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(worth_relational::Error::Authz(_))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn grouped_moves_of_a_named_target_require_write_at_the_intermediate_scope() {
    let (home, _, to, _) = named_link();
    let curator = principal(2);
    let middle = ScopeKey::__from_raw_storage(3);
    let dest = ScopeKey::__from_raw_storage(4);
    admit(&home, curator, dest, &[Ability::Write]);
    for scope in [middle, dest] {
        home.act(MAIN, |tx| {
            tx.set_undo_group(7);
            tx.move_scope(to, scope)
        })
        .unwrap();
    }
    assert!(matches!(
        home.undo(&home.expected_head(MAIN).unwrap(), Some(curator)),
        Err(worth_relational::Error::Authz(_))
    ));
    admit(&home, curator, middle, &[Ability::Write]);
    home.undo(&home.expected_head(MAIN).unwrap(), Some(curator))
        .unwrap();
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, Some(curator.into())))
        .unwrap();
}

#[test]
fn explicit_edits_of_a_named_edge_are_not_detach_cleanup() {
    let (home, from, to, name) = named_link();
    let curator = principal(2);
    let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
    tx.unrelate(LINK, from, to).unwrap();
    tx.delete(to).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(worth_relational::Error::Authz(_))
    ));
    // Editing the name is the actor's write even if deletion also cleans
    // up this edge: reading the source does not stand in for writing it.
    admit(&home, curator, SCOPE, &[Ability::Read]);
    let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
    let mut batch = NamingBatch::<OfRelation>::new();
    batch.retire(NameInput::Existing(name));
    tx.name(&batch).unwrap();
    tx.delete(to).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(worth_relational::Error::Authz(_))
    ));
    // Once the target is gone there is no edge left to name.
    let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
    tx.delete(to).unwrap();
    let mut batch = NamingBatch::<OfRelation>::new();
    let other = NameSpec::new(NAMES, b"other");
    let op = batch.birth(RelationEdge::new(LINK, from, to), other);
    batch.retire(NameInput::Minted { op, part: 0 });
    assert!(matches!(
        tx.name(&batch),
        Err(worth_relational::Error::UnknownEntity(gone)) if gone == to
    ));
}

#[test]
fn named_edges_preserve_link_and_detach_authority() {
    let (home, from, to, _) = named_link();
    let (writer, curator) = (principal(1), principal(2));
    let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
    tx.unrelate(LINK, from, to).unwrap();
    home.commit(tx).into_result().unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    let edge = RelationEdge::new(LINK, from, to);
    assert!(home
        .view(MAIN, writer, None)
        .unwrap()
        .relation_name_of(edge)
        .unwrap()
        .is_some());
    let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
    tx.delete(to).unwrap();
    home.commit(tx).into_result().unwrap();
    assert!(home
        .begin(MAIN, None)
        .unwrap()
        .targets(LINK, from)
        .unwrap()
        .is_empty());
}

#[test]
fn transferring_a_name_requires_the_prior_source_even_after_detach() {
    let (home, from, to, name) = named_link();
    let curator = principal(2);
    // Can see both ends of the old link, delete its target and write the
    // replacement, but cannot write the old source.
    admit(&home, curator, SCOPE, &[Ability::Read]);
    let catalog = ScopeKey::__from_raw_storage(2);
    let (replacement, _) = home
        .act(MAIN, |tx| {
            let new_from = tx.create(NODE, 0, catalog)?;
            let new_to = tx.create(OTHER, 0, catalog)?;
            tx.relate(LINK, new_from, new_to)?;
            Ok(RelationEdge::new(LINK, new_from, new_to))
        })
        .unwrap();
    for detach_first in [false, true] {
        let mut tx = home.begin(MAIN, Some(curator.into())).unwrap();
        let mut batch = NamingBatch::<OfRelation>::new();
        if detach_first {
            tx.delete(to).unwrap();
            batch.birth(replacement, NameSpec::new(NAMES, b"link"));
            assert_eq!(tx.name(&batch).unwrap()[0][0], name);
        } else {
            batch.preserve(NameInput::Existing(name), replacement);
            tx.name(&batch).unwrap();
            tx.delete(to).unwrap();
        }
        let result = home.commit(tx).into_result();
        assert!(
            matches!(result, Err(worth_relational::Error::Authz(_))),
            "detach first {detach_first}, got {result:?}"
        );
        let view = home.view(MAIN, curator, None).unwrap();
        assert_eq!(
            view.relation_name_of(RelationEdge::new(LINK, from, to))
                .unwrap(),
            Some(name)
        );
        assert_eq!(view.relation_name_of(replacement).unwrap(), None);
        assert_eq!(
            home.begin(MAIN, None).unwrap().targets(LINK, from).unwrap(),
            [to]
        );
    }
}

#[test]
fn continuation_after_source_deletion_needs_only_the_declared_target_ability() {
    let (home, from, to, name) = named_link();
    let writer = principal(1);
    let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
    tx.delete(from).unwrap();
    let new_from = tx.create(NODE, 0, SCOPE).unwrap();
    tx.relate(LINK, new_from, to).unwrap();
    let replacement = RelationEdge::new(LINK, new_from, to);
    let mut batch = NamingBatch::<OfRelation>::new();
    batch.birth(replacement, NameSpec::new(NAMES, b"link"));
    assert_eq!(tx.name(&batch).unwrap()[0][0], name);
    home.commit(tx).into_result().unwrap();
    let view = home.view(MAIN, writer, None).unwrap();
    assert_eq!(view.relation_name_of(replacement).unwrap(), Some(name));
    assert_eq!(
        view.relation_name_of(RelationEdge::new(LINK, from, to))
            .unwrap(),
        None
    );
}

#[test]
fn adoption_requires_prior_source_write_to_transfer_a_name_during_detach() {
    let (home, _, to, name) = named_link();
    let curator = principal(2);
    admit(&home, curator, SCOPE, &[Ability::Read]);
    let catalog = ScopeKey::__from_raw_storage(2);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| {
        let from = tx.create(NODE, 0, catalog)?;
        let replacement = tx.create(OTHER, 0, catalog)?;
        tx.relate(LINK, from, replacement)?;
        let mut batch = NamingBatch::<OfRelation>::new();
        batch.preserve(
            NameInput::Existing(name),
            RelationEdge::new(LINK, from, replacement),
        );
        tx.name(&batch)?;
        tx.delete(to)
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let result = home.adopt_gesture(gesture, ReplayActor::Principal(curator.into()), None);
    assert!(
        matches!(result, Err(worth_relational::Error::Authz(_))),
        "{result:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_frozen_class_guards_edge_names_at_the_source_only() {
    use super::fixture::NOTE;
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, Error};
    use worth_value::{InlineBytes, Value};

    let released = Value::Bytes(InlineBytes::try_new(vec![1]).unwrap());
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .naming(NamingScheme::new(NAMES))
        // An ordinary cascading graph within a table has no owned_by
        // parent table. Frozen membership remains per node.
        .relation(RelationDecl::new(LINK, NODE, NODE).laws(&[
            GraphLaw::Owned,
            GraphLaw::Acyclic,
            GraphLaw::Cardinality {
                max_out: None,
                max_in: Some(1),
            },
        ]))
        .frozen_when(NODE, NOTE, released.clone(), |old, new, changed| {
            !changed || !(old || new)
        })
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let ((first, middle, last), _) = home
        .act(MAIN, |tx| {
            let first = tx.create(NODE, 0, SCOPE)?;
            let middle = tx.create(NODE, 0, SCOPE)?;
            let last = tx.create(NODE, 0, SCOPE)?;
            tx.relate(LINK, first, middle)?;
            tx.relate(LINK, middle, last)?;
            Ok((first, middle, last))
        })
        .unwrap();
    home.act(MAIN, |tx| tx.put(middle, NOTE, vec![released.clone()]))
        .unwrap();
    let name = |from, to, occurrence: &[u8]| {
        let mut batch = NamingBatch::<OfRelation>::new();
        batch.birth(
            RelationEdge::new(LINK, from, to),
            NameSpec::new(NAMES, occurrence),
        );
        home.act(MAIN, |tx| tx.name(&batch))
    };
    let head = home.branch(MAIN).unwrap().head();
    assert!(matches!(name(middle, last, b"out"), Err(Error::Frozen {owner}) if owner == middle));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    name(first, middle, b"in").unwrap();
}
