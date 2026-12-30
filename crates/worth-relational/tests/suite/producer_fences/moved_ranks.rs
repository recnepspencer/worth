//! A label outlives its retired name. When another member bears that name
//! again it takes the label over, in the wave its first member drops it. A
//! gauge of the label, already waiting at the old rank, runs at the new one.
use super::*;
use worth_relational::NamingScheme;
use worth_value::{Footprint, InlineBytes};

const LABEL: TableId = TableId::new(61);
const LABEL_OWNER: SchemaAspectId = SchemaAspectId::new(61);
const MADE: SchemaAspectId = SchemaAspectId::new(62);
const RAISED: SchemaAspectId = SchemaAspectId::new(63);
const GAUGED: SchemaAspectId = SchemaAspectId::new(64);
const NAMES: u32 = 61;
const LABEL_VIA: u32 = 61;

/// A member emits no label at a score of zero, a named one at one, and one
/// whose name retired at two.
fn labels() -> Schema {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let own = |rank: &[Value]| match rank {
        [Value::UInt(rank)] => Footprint::Keys(vec![*rank]),
        _ => Footprint::All,
    };
    let make = DerivedDecl::tracked(MADE, |reads, id| {
        let score = reads.get(id, SCORE)?.unwrap().to_vec();
        if score != [Value::Int(0)] {
            let key = InlineBytes::default();
            let owner = reads.follow(id, OWNER, 0)?.unwrap();
            let fields = vec![(LABEL_OWNER, vec![Value::Entity(owner)])];
            reads.emit(LABEL, key.clone(), fields)?;
            if score == [Value::Int(1)] {
                let birth = InlineBytes::try_new(*b"label").unwrap();
                reads.emit_birth(LABEL, key, NAMES, birth)?;
            } else {
                reads.emit_retirement(LABEL, key)?;
            }
        }
        Ok(DerivedOutput::Inline(
            reads.get(id, RANK)?.unwrap().to_vec(),
        ))
    });
    let raise = DerivedDecl::tracked(RAISED, |reads, id| {
        Ok(DerivedOutput::Inline(
            reads.get(id, SCORE)?.unwrap().to_vec(),
        ))
    });
    let gauge = DerivedDecl::tracked(GAUGED, |reads, _| {
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            reads.rank()?.unwrap(),
        )]))
    });
    let open = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    let vias = [VIA, LABEL_VIA].map(RelationKind::new).into_iter();
    members()
        .policy(vias.fold(RebacPolicy::new(), RebacPolicy::inherit_through))
        .table(LABEL)
        .naming(NamingScheme::new(NAMES))
        .relation(RelationDecl::new(LABEL_VIA, LABEL, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .disclosed_with(LABEL, TEAM, LABEL_VIA)
        .aspect(field)
        // Members never share a key, so both make their labels in one wave.
        .derived(posting.footprint(RANK, move |rank| Ok(own(rank).into())))
        .aspect(open(RANK, MEMBER))
        .aspect(open(LABEL_OWNER, LABEL))
        .aspect(open(MADE, MEMBER))
        .aspect(open(RAISED, MEMBER))
        .aspect(open(GAUGED, LABEL))
        .derived(
            make.emits(LABEL)
                .disclosed_emission(LABEL, LABEL_OWNER)
                .ranked(RANK, OWNER),
        )
        .derived(
            raise
                .ranked(RANK, OWNER)
                .footprint(MADE, move |rank| Ok(own(rank).into())),
        )
        .derived(gauge.ranked(RANK, OWNER).observes(
            worth_relational::Observed::Aspect(RAISED),
            worth_relational::Reach::Settled,
        ))
        .build()
        .unwrap()
}

#[test]
fn a_waiting_gauge_follows_its_label_to_the_rank_that_takes_it_over() {
    for ranks in [[1, 3], [3, 1]] {
        let db = Race::new(labels());
        let place = ScopeKey::__from_raw_storage(1);
        let mut members = [ACTOR; 2];
        let mut root = db.seeded(place, |tx| {
            let team = tx.create_owner(TEAM, place).unwrap();
            let rows = members.iter_mut().zip([(ranks[0], 1), (ranks[1], 0)]);
            for (member, (rank, score)) in rows {
                *member = tx.create_child(MEMBER, team).unwrap();
                tx.put(*member, OWNER, vec![Value::Entity(team)]).unwrap();
                tx.put(*member, RANK, vec![Value::UInt(rank)]).unwrap();
                tx.put(*member, SCORE, vec![Value::Int(score)]).unwrap();
            }
        });
        let label = |root: &Arc<DbRoot>| {
            let actor = actor().unwrap();
            let view = worth_relational::ReadView::at(db.schema.clone(), root.clone(), actor, None);
            let labels = view.unwrap().entities(LABEL, None).unwrap();
            assert_eq!(labels.len(), 1);
            labels[0]
        };
        let before = label(&root);
        for (lsn, scores, rank) in [(2, [2, 0], ranks[0]), (3, [0, 1], ranks[1])] {
            // A graph rebuilt from rows holds every node, all waiting.
            let mut lost = (*root).clone();
            lost.derived = Default::default();
            root = Arc::new(lost);
            let mut tx = db.begin(&root, lsn);
            for (id, score) in members.into_iter().zip(scores) {
                tx.put(id, SCORE, vec![Value::Int(score)]).unwrap();
            }
            root = db.publish(&root, &db.seal(tx), lsn);
            assert_eq!(label(&root), before, "the label kept its identity");
            let gauged = db.begin(&root, 9).get(before, GAUGED).unwrap().unwrap();
            assert_eq!(gauged.to_vec(), [Value::UInt(rank)]);
        }
    }
}
