//! Whether a read may run at all follows from the schema. A missing or
//! withheld row cannot turn a refusal into an empty answer.
use super::*;
use worth_id::EntityId;
use worth_relational::{DerivedReads, EdgeDirection, EmittedEndpoint, Unproduced};

const GUEST: TableId = TableId::new(22);
const HOST: SchemaAspectId = SchemaAspectId::new(31);
const PLACE: SchemaAspectId = SchemaAspectId::new(32);
const LATER: SchemaAspectId = SchemaAspectId::new(33);
const VISITS: u32 = 21;
const KNOWS: u32 = 22;

const ABSENT: EntityId = EntityId::new(GUEST, 900, 0);
const FOREIGN: EntityId = EntityId::new(TEAM, 901, 0);

/// The outcome of one read by a ranked producer at stage one.
fn sealed(
    ranked: bool,
    place: FieldPolicy,
    read: impl Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<(), Unproduced> + Send + Sync + 'static,
) -> Result<(), String> {
    let (by_rank, ranks) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let (by_place, places) = DerivedDecl::rank_index(GUEST, PLACE, place);
    let reader = DerivedDecl::tracked(WINNER, move |reads, subject| {
        read(reads, subject)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
    });
    let reader = if ranked {
        reader.ranked(RANK, OWNER)
    } else {
        reader
    };
    let later = DerivedDecl::tracked(LATER, |_, _| Ok(DerivedOutput::Inline(vec![Value::Int(0)])));
    let schema = members()
        .table(GUEST)
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(LATER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(HOST, GUEST, FieldPolicy::Open))
        .aspect(AspectDecl::field(PLACE, GUEST, place))
        .relation(RelationDecl::new(VISITS, GUEST, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .relation(RelationDecl::new(KNOWS, MEMBER, GUEST))
        .policy([VIA, VISITS].into_iter().fold(RebacPolicy::new(), |p, r| {
            p.inherit_through(RelationKind::new(r))
        }))
        .disclosed_with(GUEST, TEAM, VISITS)
        .index(IndexDecl::Ordered {
            aspect: LATER,
            field: 0,
        })
        .partition_index(LATER, OWNER)
        .aspect(by_rank)
        .aspect(by_place)
        .derived(ranks.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(places)
        .derived(reader.reads_indexes())
        .derived(if ranked {
            later.ranked(RANK, OWNER).observes(
                worth_relational::Observed::Aspect(WINNER),
                worth_relational::Reach::Settled,
            )
        } else {
            later.ranked(RANK, OWNER)
        })
        .build()
        .unwrap();
    let db = Race::new(schema);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let id = tx.create_child(MEMBER, team).unwrap();
    tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
    tx.put(id, RANK, vec![Value::UInt(10)]).unwrap();
    match Prepared::seal_tx(
        tx,
        None,
        None,
        ExecutionRequestPolicy::Serial,
        db.store.blobs(),
        &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
    ) {
        Ok(_) => Ok(()),
        Err(Error::Producer(reason)) => Err(reason),
        Err(other) => panic!("{other:?}"),
    }
}

/// Catching the refusal must not let the producer publish either.
fn out_of_order(
    read: impl Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<(), Unproduced>
        + Copy
        + Send
        + Sync
        + 'static,
) {
    for caught in [false, true] {
        let outcome = sealed(true, FieldPolicy::Open, move |reads, id| {
            let result = read(reads, id);
            if caught {
                Ok(())
            } else {
                result
            }
        });
        assert!(
            outcome
                .as_ref()
                .is_err_and(|r| r.contains("strict predecessor order")),
            "{outcome:?}"
        );
    }
}

#[test]
fn a_foreign_cluster_does_not_hide_an_out_of_order_scan() {
    out_of_order(|reads, _| reads.scan_cluster(77, LATER, |_, _| {}).map(drop));
}

#[test]
fn a_foreign_partition_does_not_hide_a_probe_of_a_later_stage() {
    out_of_order(|reads, _| reads.probe_owned(FOREIGN, LATER, neighbor(false)).map(drop));
    out_of_order(|reads, _| {
        reads
            .probe_owned_first(FOREIGN, LATER, neighbor(false))
            .map(drop)
    });
}

#[test]
fn an_index_refuses_a_question_it_cannot_answer_for_any_partition() {
    let refused = |foreign: bool| {
        sealed(true, FieldPolicy::Open, move |reads, id| {
            let own = reads.follow(id, OWNER, 0)?.unwrap();
            let owner = if foreign { FOREIGN } else { own };
            reads
                .probe_owned(owner, SCORE, IndexQuery::Stab(Value::Int(0)))
                .map(drop)
        })
    };
    for foreign in [false, true] {
        assert!(refused(foreign).is_err_and(|r| r.contains("probe requires its index")));
    }
}

#[test]
fn an_absent_row_does_not_hide_a_withheld_rank() {
    for read in [
        |reads: &mut DerivedReads<'_, '_>, _| reads.exists(ABSENT).map(drop),
        |reads: &mut DerivedReads<'_, '_>, _| reads.get(ABSENT, HOST).map(drop),
        |reads: &mut DerivedReads<'_, '_>, id| {
            reads.neighbors(KNOWS, EdgeDirection::Out, id).map(drop)
        },
    ] {
        let outcome = sealed(true, FieldPolicy::Sensitive, read);
        assert!(outcome.is_err_and(|r| r.contains("disclose more widely")));
        // The ceiling needs no rank from a row that is not there.
        assert_eq!(sealed(true, FieldPolicy::Open, read), Ok(()));
        // An unranked producer never reads it.
        assert_eq!(sealed(false, FieldPolicy::Sensitive, read), Ok(()));
    }
}

#[test]
fn an_absent_row_does_not_supply_a_value_nothing_produces() {
    let outcome = sealed(false, FieldPolicy::Open, |reads, _| {
        reads.produced(ABSENT, HOST).map(drop)
    });
    assert!(outcome.is_err_and(|r| r.contains("no producer for this row aspect")));
    let absent = EntityId::new(MEMBER, 900, 0);
    let settled = sealed(false, FieldPolicy::Open, move |reads, _| {
        assert!(reads.produced(absent, LATER)?.is_none());
        Ok(())
    });
    assert_eq!(settled, Ok(()));
}

#[test]
fn the_end_of_an_earlier_rows_link_is_not_itself_a_later_read() {
    const CHOICE: SchemaAspectId = SchemaAspectId::new(34);
    const CHOSEN: u32 = 23;
    let (by_rank, ranks) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let count = DerivedDecl::tracked(WINNER, |reads, _| {
        let mut reached = 0;
        for earlier in reads.earlier()? {
            reached += reads.walk(CHOSEN, EdgeDirection::Out, earlier)?.len() as u64;
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(reached)]))
    });
    let choose = DerivedDecl::tracked(CHOICE, |reads, id| {
        let team = reads.follow(id, OWNER, 0)?.unwrap();
        let ends = (EmittedEndpoint::Live(id), EmittedEndpoint::Live(team));
        reads.emit_link(CHOSEN, ends.0, ends.1)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
    });
    let schema = members()
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(CHOICE, MEMBER, FieldPolicy::Open))
        .relation(RelationDecl::new(CHOSEN, MEMBER, TEAM))
        .aspect(by_rank)
        .derived(ranks.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(count.ranked(RANK, OWNER))
        .derived(choose.emits_link(CHOSEN).ranked(RANK, OWNER).observes(
            worth_relational::Observed::Aspect(WINNER),
            worth_relational::Reach::Settled,
        ))
        .build()
        .unwrap();
    let db = Race::new(schema);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let ids = [1, 2].map(|rank| {
        let id = tx.create_child(MEMBER, team).unwrap();
        tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        id
    });
    let head = db.publish(&db.genesis, &db.seal(tx), 1);
    let reached = ids.map(|id| db.begin(&head, 2).get(id, WINNER).unwrap().unwrap());
    assert_eq!(
        reached.map(|cell| cell.to_vec()),
        [[Value::UInt(0)], [Value::UInt(2)]]
    );
}
