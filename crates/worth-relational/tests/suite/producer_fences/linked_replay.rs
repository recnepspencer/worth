//! Replay must defend the invariant even without the original sealed snapshot.
use super::*;
use worth_relational::{
    cell, directory_key, Edge, EmittedEndpoint, Move, NamingScheme, RefOp, ReferenceBreach,
    RootDelta, SystemCluster, UniqueDecl,
};
use worth_value::{encode_column, InlineBytes, WorthBinaryValue};

#[test]
fn recovery_refuses_a_missing_pointer_endpoint_or_either_missing_half_edge() {
    let relation = RelationDecl::new(VIA, MEMBER, TEAM)
        .laws(&[GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        }])
        .linked_by(OWNER, false);
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .table(TEAM)
            .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
            .relation(relation)
            .build()
            .unwrap(),
    );
    let mut tx = db.begin(&db.genesis, 1);
    let scope = ScopeKey::named("membership");
    let member = tx.create(MEMBER, 0, scope).unwrap();
    let team = tx.create(TEAM, 0, scope).unwrap();
    tx.put(member, OWNER, vec![Value::Entity(team)]).unwrap();
    assert_eq!(tx.targets(VIA, member).unwrap(), [team]);
    let (delta, _) = db
        .seal(tx)
        .admit_on_root(&db.genesis, None)
        .unwrap()
        .unwrap();
    let replay = |delta: &RootDelta| {
        apply(
            &db.genesis,
            &db.schema,
            delta,
            LogPosition {
                lsn: 1,
                stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
            },
            None,
        )
    };
    let base = Arc::new(replay(&delta).unwrap());
    for (entity, aspect) in [(member, OWNER.get()), (member, VIA), (team, VIA)] {
        let mut broken = delta.clone();
        let writes = writes(&mut broken);
        let before = writes.len();
        writes.retain(|w| w.key.entity() != entity || w.key.aspect().get() != aspect);
        assert_eq!(before, writes.len() + 1);
        assert!(matches!(
            replay(&broken),
            Err(Error::DanglingReference { .. })
        ));
    }

    // Keep the reverse half but point it at a different source generation.
    let mut corrupt = delta.clone();
    let mirror = writes(&mut corrupt)
        .iter_mut()
        .find(|w| w.key.entity() == team && w.key.aspect().get() == VIA)
        .unwrap();
    assert_eq!(mirror.key.item(), member);
    mirror.key = mirror.key.with_item(member.next_generation().unwrap());
    assert!(matches!(
        replay(&corrupt),
        Err(Error::DanglingReference { .. })
    ));

    // Retain only the target deletion. Neither the pointer nor its edge changed.
    let mut tx = db.begin(&base, 2);
    tx.delete(member).unwrap();
    tx.delete(team).unwrap();
    let (mut removal, _) = db.seal(tx).admit_on_root(&base, None).unwrap().unwrap();
    let writes = writes(&mut removal);
    writes.retain(|w| w.key == worth_relational::directory_key(team));
    assert_eq!(writes.len(), 1);
    let at = LogPosition {
        lsn: 2,
        stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(2)),
    };
    assert!(matches!(
        apply(&base, &db.schema, &removal, at, None),
        Err(Error::DanglingReference { .. })
    ));
}

fn writes(delta: &mut RootDelta) -> &mut Vec<worth_relational::LoggedWrite> {
    let RootDelta::Transaction { ops, .. } = delta else {
        panic!("expected a transaction")
    };
    let [RefOp::PublishCommit(commit)] = ops.as_mut_slice() else {
        panic!("expected a single commit")
    };
    &mut commit.writes
}

const LOT: TableId = TableId::new(30);
const BOOK: SchemaAspectId = SchemaAspectId::new(30);
const DIGEST: SchemaAspectId = SchemaAspectId::new(31);
const LOT_OWNER: u32 = 30;
const LINK: u32 = 31;

fn ledger(bound: bool) -> Race {
    let make = DerivedDecl::tracked(WINNER, |reads, team| {
        let new = reads.get(team, RANK)?.is_some();
        let key = InlineBytes::from_array(&[if new { 8 } else { 7 }]);
        let local = InlineBytes::from_array(&[1]);
        reads.emit(LOT, key.clone(), vec![(BOOK, vec![Value::Entity(team)])])?;
        reads.emit_renewable_birth(LOT, key.clone(), 1, InlineBytes::from_array(&[7]))?;
        reads.emit(
            MEMBER,
            local.clone(),
            vec![(OWNER, vec![Value::Entity(team)])],
        )?;
        reads.emit_link(
            LINK,
            EmittedEndpoint::Local(local),
            EmittedEndpoint::Keyed(key),
        )?;
        Ok(DerivedOutput::Inline(vec![Value::Bool(new)]))
    })
    .terminal_rows(1)
    .emits(LOT)
    .emits(MEMBER)
    .disclosed_emission(LOT, BOOK)
    .disclosed_emission(MEMBER, OWNER)
    .emission_key((LOT, "lot"), InlineBytes::FINGERPRINT, Some(DIGEST), true)
    .emission_key((MEMBER, "posting"), InlineBytes::FINGERPRINT, None, false)
    .emits_link(LINK)
    .reference_field(LINK, "lot");
    let owner = |kind, table| {
        RelationDecl::new(kind, table, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ])
    };
    let mut link = RelationDecl::new(LINK, MEMBER, LOT);
    if bound {
        link = link
            .laws(&[GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            }])
            .linked_by(SCORE, false);
    }
    Race::new(
        Schema::builder()
            .table(TEAM)
            .table(MEMBER)
            .table(LOT)
            .aspect(AspectDecl::field(WINNER, TEAM, FieldPolicy::Open))
            .aspect(AspectDecl::field(TAG, TEAM, FieldPolicy::Open))
            .aspect(AspectDecl::field(RANK, TEAM, FieldPolicy::Open))
            .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(BOOK, LOT, FieldPolicy::Open))
            .aspect(AspectDecl::field(DIGEST, LOT, FieldPolicy::Open))
            .unique(UniqueDecl::new(DIGEST, 0))
            .relation(owner(VIA, MEMBER))
            .relation(owner(LOT_OWNER, LOT))
            .relation(link)
            .policy(
                RebacPolicy::new()
                    .inherit_through(RelationKind::new(VIA))
                    .inherit_through(RelationKind::new(LOT_OWNER)),
            )
            .disclosed_with(MEMBER, TEAM, VIA)
            .disclosed_with(LOT, TEAM, LOT_OWNER)
            .naming(NamingScheme::new(1))
            .derived(make)
            .build()
            .unwrap(),
    )
}

fn position(lsn: u64) -> LogPosition {
    LogPosition {
        lsn,
        stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(lsn)),
    }
}

fn posted(bound: bool) -> (Race, EntityId, Edge, RootDelta, Arc<DbRoot>) {
    let db = ledger(bound);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx.create_owner(TEAM, ScopeKey::named("ledger")).unwrap();
    let (delta, _) = db
        .seal(tx)
        .admit_on_root(&db.genesis, None)
        .unwrap()
        .unwrap();
    let mut delta = encode_column(&delta).unwrap().decode().unwrap();
    let edge = writes(&mut delta)
        .iter()
        .filter_map(|w| Edge::from_row(&w.key))
        .find(|e| e.kind == LINK)
        .unwrap();
    let root = apply(&db.genesis, &db.schema, &delta, position(1), None).unwrap();
    (db, team, edge, delta, Arc::new(root))
}

fn second(db: &Race, root: &Arc<DbRoot>, team: EntityId, field: SchemaAspectId) -> RootDelta {
    let mut tx = db.begin(root, 2);
    tx.put(team, field, vec![Value::UInt(1)]).unwrap();
    let (delta, _) = db.seal(tx).admit_on_root(root, None).unwrap().unwrap();
    let delta = encode_column(&delta).unwrap().decode().unwrap();
    apply(root, &db.schema, &delta, position(2), None).unwrap();
    delta
}

fn removed_target(bound: bool) {
    let (db, team, edge, _, root) = posted(bound);
    let mut delta = second(&db, &root, team, TAG);
    *writes(&mut delta) = vec![worth_relational::LoggedWrite::authored(
        directory_key(edge.to),
        None,
    )];
    let error = apply(&root, &db.schema, &delta, position(2), None).err();
    assert!(
        matches!(&error,Some(Error::BrokenReference(b)) if b.subject==team && b.field=="lot" && b.breach==ReferenceBreach::Withdrawn),
        "{error:?}"
    );
}

#[test]
fn replay_protects_a_clean_bound_request() {
    removed_target(true);
}

#[test]
fn replay_protects_a_clean_unbound_request() {
    removed_target(false);
}

#[test]
fn replay_rejects_a_changed_association() {
    bad_suffix(false);
}

#[test]
fn replay_rejects_a_missing_association() {
    bad_suffix(true);
}

fn bad_suffix(omit: bool) {
    let (db, _, edge, mut bad, _) = posted(false);
    let slot = writes(&mut bad)
        .iter_mut()
        .find(|w| w.key.cluster() == SystemCluster::Emissions.id() && w.key.item() == edge.from)
        .unwrap();
    let mut fields = slot.after.as_ref().unwrap().fields().unwrap().to_vec();
    assert!(
        matches!(fields.as_slice(),[_,_,Value::UInt(n),Value::Entity(id),_] if *n==u64::from(LINK) && *id==edge.to)
    );
    if omit {
        fields.truncate(1);
    } else {
        fields[4] = Value::Bytes(InlineBytes::from_array(&[8]));
    }
    slot.after = Some(cell(fields));
    let error = apply(&db.genesis, &db.schema, &bad, position(1), None).err();
    assert!(
        matches!(error, Some(Error::Corrupt("replayed producer reference"))),
        "{error:?}"
    );
}

#[test]
fn replay_rejects_removing_both_halves_of_a_requested_edge() {
    missing_pair(false);
}

#[test]
fn replay_checks_removed_edges_without_a_cached_head() {
    missing_pair(true);
}

fn missing_pair(cold: bool) {
    let (db, team, edge, _, root) = posted(false);
    let mut delta = second(&db, &root, team, TAG);
    let mut root = Arc::try_unwrap(root).ok().unwrap();
    if cold {
        root.derived = Default::default();
    }
    *writes(&mut delta) = edge
        .keys()
        .map(|key| worth_relational::LoggedWrite::authored(key, None))
        .to_vec();
    let error = apply(&root, &db.schema, &delta, position(2), None).err();
    assert!(
        matches!(error, Some(Error::Corrupt("replayed producer reference"))),
        "{error:?}"
    );
}

#[test]
fn replay_accepts_an_explicit_bound_rekey_without_a_cached_head() {
    let (db, team, edge, _, root) = posted(true);
    let rekey = second(&db, &root, team, RANK);
    // Simulate a lost cache on the later head, then actually move the
    // reference back. Undo cannot reconstruct the prior derived graph.
    let edit = second(&db, &root, team, TAG);
    let mut later = apply(&root, &db.schema, &edit, position(2), None).unwrap();
    later.derived = Default::default();
    let undo = RootDelta::transaction(
        vec![RefOp::MoveRef {
            branch: MAIN,
            movement: Move::Undo {
                to: root.reference(MAIN).unwrap().head,
            },
        }],
        vec![],
    );
    let cold = apply(&later, &db.schema, &undo, position(3), None).unwrap();
    assert!(cold.derived.checkpoint_heads().entries().next().is_none());
    let landed = apply(&cold, &db.schema, &rekey, position(4), None).unwrap();
    let mut tx = db.begin(&Arc::new(landed), 5);
    assert_eq!(tx.targets(LINK, edge.from).unwrap(), [edge.to]);
}
