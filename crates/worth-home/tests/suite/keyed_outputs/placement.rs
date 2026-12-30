use super::super::fixture::unbounded_work;
use super::*;
use worth_home::{ForkNote, MergeOptions, ReplayActor};
use worth_id::EntityId;
use worth_relational::{
    ConflictKind, DurabilityPolicy, NameSelection, NameSpec, NamingBatch, NamingScheme, OfRelation,
    RelationEdge, ResolvedName, Side,
};
use worth_value::DeleteRule;

const OTHER: ScopeKey = ScopeKey::__from_raw_storage(7);
fn shipments() -> (Home, EntityId, EntityId) {
    const OWNER: SchemaAspectId = SchemaAspectId::new(41);
    const VIA: u32 = 41;
    let producer = DerivedDecl::tracked(OUTPUT, |r, id| {
        if let Some(value) = r.get(id, SECOND)? {
            r.emit(
                LINE,
                InlineBytes::default(),
                vec![(FIELD, value.to_vec()), (OWNER, vec![Value::Entity(id)])],
            )?;
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(0)]))
    })
    .emits(LINE)
    .disclosed_emission(LINE, OWNER);
    let weak = GraphLaw::OnDelete(DeleteRule::Detach);
    let schema = builder()
        .aspect(AspectDecl::field(OWNER, LINE, FieldPolicy::Open))
        .relation(RelationDecl::new(VIA, LINE, ORDER).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
            GraphLaw::OnDelete(DeleteRule::Cascade),
        ]))
        .policy(
            worth_authz::RebacPolicy::new().inherit_through(worth_authz::RelationKind::new(VIA)),
        )
        .disclosed_with(LINE, ORDER, VIA)
        .derived(producer)
        .relation(RelationDecl::new(1, RECEIPT, LINE).law(GraphLaw::CrossContext))
        .relation(RelationDecl::new(2, LINE, RECEIPT).laws(&[GraphLaw::CrossContext, weak]))
        .relation(RelationDecl::new(3, LINE, LINE).laws(&[GraphLaw::Symmetric, weak]))
        .naming(NamingScheme::new(1))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    admit(&home, principal(1), SCOPE, &[Ability::Read, Ability::Write]);
    admit(&home, principal(1), OTHER, &[Ability::Read]);
    let ((order, receipt), _) = home
        .act(MAIN, |tx| {
            Ok((
                tx.create_owner(ORDER, SCOPE)?,
                tx.create(RECEIPT, 7, OTHER)?,
            ))
        })
        .unwrap();
    (home, order, receipt)
}

fn emit(home: &Home, branch: worth_id::BranchId, order: EntityId) -> EntityId {
    home.act(branch, |tx| tx.put(order, SECOND, vec![Value::UInt(1)]))
        .unwrap();
    home.view(branch, principal(1), None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0]
}

fn reserve(
    home: &Home,
    branch: worth_id::BranchId,
    receipt: EntityId,
    line: EntityId,
    key: &[u8],
) -> worth_relational::RelationName {
    home.act(branch, |tx| {
        tx.relate(1, receipt, line)?;
        let mut b = NamingBatch::<OfRelation>::new();
        b.birth(RelationEdge::new(1, receipt, line), NameSpec::new(1, key));
        Ok(tx.name(&b)?[0][0])
    })
    .unwrap()
    .0
}

#[test]
fn a_checked_stage_moves_the_whole_disclosure_class() {
    let (home, order, _) = shipments();
    let line = emit(&home, MAIN, order);
    home.act(MAIN, |tx| {
        tx.stage(&unbounded_work(), |tx| tx.move_scope(order, OTHER))?;
        assert_eq!(tx.scope_of(line)?, Some(OTHER));
        Ok(())
    })
    .unwrap();
}

#[test]
fn moving_the_owner_refreshes_an_edge_name_without_writing_the_receipt() {
    let (home, order, receipt) = shipments();
    let line = emit(&home, MAIN, order);
    let held = reserve(&home, MAIN, receipt, line, b"reservation");
    let new = ScopeKey::__from_raw_storage(8);
    admit(&home, principal(1), new, &[Ability::Read, Ability::Write]);
    let mut tx = home.begin(MAIN, Some(principal(1).into())).unwrap();
    tx.move_scope(order, new).unwrap();
    home.commit(tx).into_result().unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().scope_of(line).unwrap(),
        Some(new)
    );
    let view = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(
        view.relation_name_of(RelationEdge::new(1, receipt, line))
            .unwrap(),
        Some(held)
    );
}

#[test]
fn an_authored_relation_name_follows_the_surviving_slot() {
    merge_named_edge(true);
}

#[test]
fn an_authored_relation_name_can_arrive_with_its_emitted_endpoint() {
    merge_named_edge(false);
}

fn merge_named_edge(already_placed: bool) {
    let (home, order, receipt) = shipments();
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let source = emit(&home, b, order);
    let held = reserve(&home, b, receipt, source, b"reservation");
    let local = if already_placed {
        let target = emit(&home, MAIN, order);
        assert_ne!(target, source);
        target
    } else {
        home.act(MAIN, |tx| tx.create(RECEIPT, 7, OTHER)).unwrap();
        source
    };
    home.merge_branch(MAIN, b, &MergeOptions::default(), None)
        .unwrap();
    let view = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(
        view.relation_name_of(RelationEdge::new(1, receipt, local))
            .unwrap(),
        Some(held)
    );
    assert_eq!(
        home.begin(MAIN, None).unwrap().targets(1, receipt).unwrap(),
        [local]
    );
}

#[test]
fn outgoing_and_symmetric_weak_edges_detach_on_both_sides() {
    let (home, order, receipt) = shipments();
    let first = emit(&home, MAIN, order);
    home.act(MAIN, |tx| {
        let other = tx.create_owner(ORDER, SCOPE)?;
        tx.put(other, SECOND, vec![Value::UInt(1)])
    })
    .unwrap();

    let other = home
        .view(MAIN, principal(1), None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()
        .into_iter()
        .find(|id| *id != first)
        .unwrap();
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(b, |tx| {
        tx.relate(2, first, receipt)?;
        tx.relate(3, first, other)
    })
    .unwrap();
    home.act(MAIN, |tx| tx.remove(order, SECOND)).unwrap();
    home.merge_branch(MAIN, b, &MergeOptions::default(), None)
        .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(tx.targets(2, first).unwrap().is_empty());
    assert!(tx.targets(3, first).unwrap().is_empty());
    assert!(tx.targets(3, other).unwrap().is_empty());
}

#[test]
fn picking_an_edge_removal_conflicts_with_an_independent_local_name() {
    pick_removal(true);
}

#[test]
fn picking_an_edge_removal_detaches_the_unnamed_local_edge() {
    pick_removal(false);
}

fn pick_removal(named: bool) {
    let (home, order, receipt) = shipments();
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let source = emit(&home, b, order);
    home.act(b, |tx| tx.relate(1, receipt, source)).unwrap();
    home.act(b, |tx| tx.unrelate(1, receipt, source)).unwrap();
    let local = emit(&home, MAIN, order);
    assert_ne!(source, local);
    let removal = home.branch(b).unwrap().head();
    if named {
        let held = reserve(&home, MAIN, receipt, local, b"reservation");
        let head = home.branch(MAIN).unwrap().head();
        assert!(matches!(
            home.cherry_pick(MAIN, removal, ReplayActor::System, None),
            Err(Error::MergeConflicts { conflicts: 1 })
        ));
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
        let view = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(
            view.relation_name_of(RelationEdge::new(1, receipt, local))
                .unwrap(),
            Some(held)
        );
        assert_eq!(
            home.begin(MAIN, None).unwrap().targets(1, receipt).unwrap(),
            [local]
        );
    } else {
        home.act(MAIN, |tx| tx.relate(1, receipt, local)).unwrap();
        home.cherry_pick(MAIN, removal, ReplayActor::System, None)
            .unwrap();
        assert!(home
            .begin(MAIN, None)
            .unwrap()
            .targets(1, receipt)
            .unwrap()
            .is_empty());
    }
}

#[test]
fn choosing_the_source_cannot_discard_a_remapped_edge_or_its_name() {
    let (home, order, receipt) = shipments();
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let source = emit(&home, b, order);
    reserve(&home, b, receipt, source, b"reservation");
    let local = emit(&home, MAIN, order);
    assert_ne!(local, source);
    home.act(MAIN, |tx| tx.delete(receipt)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let mut opts = MergeOptions::default();
    let before = home
        .preview_merge(MAIN, b, &opts.resolutions, &unbounded_work())
        .unwrap();
    assert_eq!(before.conflicts.len(), 2, "{before:?}");
    for conflict in &before.conflicts {
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
        opts.resolutions.choose(conflict, Side::Source);
    }
    let after = home
        .preview_merge(MAIN, b, &opts.resolutions, &unbounded_work())
        .unwrap();
    assert_eq!(after.conflicts, before.conflicts);
    assert!(matches!(
        home.merge_branch(MAIN, b, &opts, None),
        Err(Error::MergeConflicts { conflicts: 2 })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_source_choice_keeps_the_name_on_the_remapped_relation() {
    let (home, order, receipt) = shipments();
    let source = emit(&home, MAIN, order);
    home.act(MAIN, |tx| tx.relate(1, receipt, source)).unwrap();
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let incoming = reserve(&home, b, receipt, source, b"reservation");
    home.act(MAIN, |tx| {
        tx.unrelate(1, receipt, source)?;
        tx.remove(order, SECOND)
    })
    .unwrap();
    let local = emit(&home, MAIN, order);
    assert_ne!(source, local);
    let existing = reserve(&home, MAIN, receipt, local, b"local");
    let mut opts = MergeOptions::default();
    let preview = home
        .preview_merge(MAIN, b, &opts.resolutions, &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1, "{preview:?}");
    let conflict = &preview.conflicts[0];
    assert_eq!(conflict.kind(), ConflictKind::HolderCollision);
    opts.resolutions.choose(conflict, Side::Source);
    home.merge_branch(MAIN, b, &opts, None).unwrap();
    let view = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(
        view.relation_name_of(RelationEdge::new(1, receipt, local))
            .unwrap(),
        Some(incoming)
    );
    assert!(matches!(
        view.resolve(existing, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
}
