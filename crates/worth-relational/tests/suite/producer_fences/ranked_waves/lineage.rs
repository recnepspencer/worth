//! One owner's subjects exchange names across ranks. Each invisible
//! peer belongs to a different audience despite having the same scope.
use super::*;
use worth_value::WorthBinaryValue;

const SIDE: u16 = 1;
const NAMED: SchemaAspectId = SchemaAspectId::new(65);
const SEEN: SchemaAspectId = SchemaAspectId::new(66);

fn labels() -> Schema {
    let names = NamingScheme::entity(
        "ranked",
        "labels",
        1,
        "sides",
        ITEM,
        vec![(SIDE, u64::FINGERPRINT)],
    );
    let scheme = names.id();
    let make = DerivedDecl::tracked(WINNER, move |reads, id| {
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let score = reads.get(id, SCORE)?.unwrap();
        let [Value::Int(state)] = *score else {
            panic!()
        };
        let key = |n: u8| RawBytes::try_new([n]).unwrap();
        // The parent starts at rank one. Its two sides live at different
        // ranks. Rank two then absorbs the side at rank one in place.
        let slot = match state {
            1 => 0,
            2 => 1,
            3..=5 => 2,
            _ => return Ok(DerivedOutput::Absent),
        };
        reads.emit(ITEM, key(slot), vec![(PARENT, vec![Value::Entity(owner)])])?;
        match state {
            1 => reads.emit_birth(ITEM, key(0), scheme, key(42))?,
            2 | 3 => reads.emit_split(ITEM, key(slot), key(0), (scheme, SIDE), &u64::from(slot))?,
            4 => reads.emit_merge_keeping(ITEM, key(2), key(2), [key(1)].into())?,
            5 => reads.emit_retirement(ITEM, key(2))?,
            _ => unreachable!(),
        }
        for kind in [STRONG, WEAK] {
            reads.emit_link(
                kind,
                EmittedEndpoint::Live(id),
                EmittedEndpoint::Local(key(slot)),
            )?;
        }
        Ok(DerivedOutput::Inline(score.to_vec()))
    });
    let label = DerivedDecl::tracked(NAMED, |reads, id| {
        let value = reads
            .name_of(id)?
            .map_or(Value::Bool(false), |n| Value::Name(n.id().into()));
        Ok(DerivedOutput::Inline(vec![value]))
    });
    let seen = DerivedDecl::tracked(SEEN, |reads, id| {
        let visible = match reads.follow(id, TAG, 0)? {
            Some(peer) => reads.get(peer, SCORE).ok().flatten().is_some(),
            None => false,
        };
        Ok(DerivedOutput::Inline(vec![Value::Bool(visible)]))
    });
    ranked()
        .table(ITEM)
        .naming(names)
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(SEEN, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(NAMED, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(PARENT, ITEM, FieldPolicy::Open))
        .relation(RelationDecl::new(VIA_ITEM, ITEM, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .policy(
            RebacPolicy::new()
                .inherit_through(RelationKind::new(VIA))
                .inherit_through(RelationKind::new(VIA_ITEM)),
        )
        .disclosed_with(ITEM, TEAM, VIA_ITEM)
        .relation(
            RelationDecl::new(STRONG, MEMBER, ITEM).laws(&[GraphLaw::OnDelete(DeleteRule::Block)]),
        )
        .relation(
            RelationDecl::new(WEAK, MEMBER, ITEM).laws(&[GraphLaw::OnDelete(DeleteRule::Detach)]),
        )
        .derived(
            make.emits(ITEM)
                .disclosed_emission(ITEM, PARENT)
                .emits_link(STRONG)
                .emits_link(WEAK)
                .ranked(RANK, OWNER),
        )
        .derived(seen.ranked(RANK, OWNER))
        .derived(label)
        .build()
        .unwrap()
}

#[test]
fn split_kept_parent_and_retirement_preserve_links_and_disclosure() {
    let mut twins = Twins::new(labels());
    let ids = twins.commit(|tx| {
        let owner = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let other = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let ids = [
            insert(tx, owner, 1, 1),
            insert(tx, owner, 2, 0),
            insert(tx, other, 3, 0),
        ];
        for id in [ids[0], ids[1]] {
            tx.put(id, TAG, vec![Value::Entity(ids[0])]).unwrap();
        }
        ids
    });
    // Same scope, different owner. Even a callback swallowing the error
    // cannot land a false answer, under either scheduler.
    let refusal = twins.refusal(|tx| {
        tx.put(ids[2], TAG, vec![Value::Entity(ids[0])]).unwrap();
    });
    assert!(matches!(refusal, Error::ProducerDefect {
        defect: worth_relational::ProducerDefect::OutsideClass, subject, ..
    } if subject == ids[2]));
    let inspect = |twins: &Twins| {
        let mut tx = twins.db.begin(&twins.roots[1], 100);
        assert_eq!(tx.get(ids[1], SEEN).unwrap().unwrap(), [Value::Bool(true)]);
        assert_eq!(tx.get(ids[2], SEEN).unwrap().unwrap(), [Value::Bool(false)]);
        ids.map(|id| {
            let strong = tx.targets(STRONG, id).unwrap();
            assert_eq!(strong, tx.targets(WEAK, id).unwrap());
            assert!(strong.len() <= 1);
            strong
                .first()
                .map(|&row| (row, tx.get(row, NAMED).unwrap().unwrap()[0].clone()))
        })
    };
    assert!(matches!(
        inspect(&twins),
        [Some((_, Value::Name(_))), None, None]
    ));
    let step = |twins: &mut Twins, a, b| {
        twins.commit(|tx| {
            tx.put(ids[0], SCORE, vec![Value::Int(a)]).unwrap();
            tx.put(ids[1], SCORE, vec![Value::Int(b)]).unwrap();
        });
        inspect(twins)
    };
    let split = step(&mut twins, 2, 3);
    assert!(matches!(
        split,
        [Some((_, Value::Name(_))), Some((_, Value::Name(_))), None]
    ));
    assert_ne!(split[0].as_ref().unwrap().1, split[1].as_ref().unwrap().1);
    let kept = split[1].clone().unwrap();
    assert_eq!(step(&mut twins, 0, 4), [None, Some(kept.clone()), None]);
    assert_eq!(
        step(&mut twins, 0, 5),
        [None, Some((kept.0, Value::Bool(false))), None]
    );
}
