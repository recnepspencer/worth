//! Emitted-child inherited-rank `earlier()` fencing under concurrent root rank moves.

use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_home::Home;
use worth_id::{SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, ConflictReason, DerivedDecl, DerivedOutput, Error, RelationDecl, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphLaw, InlineBytes, Value};

use super::fixture::{clock, config};

const OWNER: TableId = TableId::new(20);
const STEP: TableId = TableId::new(21);
const EMITTED: TableId = TableId::new(22);

const STEP_OWNER: SchemaAspectId = SchemaAspectId::new(1);
const STEP_RANK: SchemaAspectId = SchemaAspectId::new(2);
const STEP_WATCH: SchemaAspectId = SchemaAspectId::new(3);
const STEP_EMIT: SchemaAspectId = SchemaAspectId::new(4);
const EMIT_OWNER: SchemaAspectId = SchemaAspectId::new(5);
const EMIT_WATCH: SchemaAspectId = SchemaAspectId::new(6);
const EMIT_COUNT: SchemaAspectId = SchemaAspectId::new(7);

const STEP_OF: u32 = 51;
const EMIT_OF: u32 = 52;
const SCOPE_A: ScopeKey = ScopeKey::__from_raw_storage(1);

#[test]
fn inherited_rank_earlier_fence_conflicts_when_emitted_root_moves_across_gap() {
    let (rank_aspect, rank_decl) = DerivedDecl::rank_index(STEP, STEP_RANK, FieldPolicy::Open);
    let child_laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
    ];
    let schema = Schema::builder()
        .table(OWNER)
        .table(STEP)
        .table(EMITTED)
        .aspect(AspectDecl::field(STEP_OWNER, STEP, FieldPolicy::Open))
        .aspect(AspectDecl::field(STEP_RANK, STEP, FieldPolicy::Open))
        .aspect(AspectDecl::field(STEP_WATCH, STEP, FieldPolicy::Open))
        .aspect(AspectDecl::field(STEP_EMIT, STEP, FieldPolicy::Open))
        .aspect(rank_aspect)
        .aspect(AspectDecl::field(EMIT_OWNER, EMITTED, FieldPolicy::Open))
        .aspect(AspectDecl::field(EMIT_WATCH, EMITTED, FieldPolicy::Open))
        .aspect(AspectDecl::field(EMIT_COUNT, EMITTED, FieldPolicy::Open))
        .relation(RelationDecl::new(STEP_OF, STEP, OWNER).laws(&child_laws))
        .relation(RelationDecl::new(EMIT_OF, EMITTED, OWNER).laws(&child_laws))
        .disclosed_with(STEP, OWNER, STEP_OF)
        .disclosed_with(EMITTED, OWNER, EMIT_OF)
        .policy(
            RebacPolicy::new()
                .inherit_through(RelationKind::new(STEP_OF))
                .inherit_through(RelationKind::new(EMIT_OF)),
        )
        .derived(rank_decl.footprint(STEP_RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(
            DerivedDecl::tracked(STEP_EMIT, |reads, subject| {
                let Some(owner) = reads.get(subject, STEP_OWNER)? else {
                    return Ok(DerivedOutput::Absent);
                };
                let watch = reads
                    .get(subject, STEP_WATCH)?
                    .map_or_else(|| vec![Value::Bool(false)], |v| v.to_vec());
                reads.emit(
                    EMITTED,
                    InlineBytes::default(),
                    vec![(EMIT_OWNER, owner.to_vec()), (EMIT_WATCH, watch)],
                )?;
                Ok(DerivedOutput::Absent)
            })
            .ranked(STEP_RANK, STEP_OWNER)
            .emits(EMITTED)
            .disclosed_emission(EMITTED, EMIT_OWNER),
        )
        .derived(
            DerivedDecl::tracked(EMIT_COUNT, |reads, subject| {
                if !matches!(
                    reads.get(subject, EMIT_WATCH)?.as_deref(),
                    Some([Value::Bool(true)])
                ) {
                    return Ok(DerivedOutput::Absent);
                }
                let earlier = reads.earlier()?;
                Ok(DerivedOutput::Inline(vec![Value::UInt(
                    u64::try_from(earlier.len()).unwrap(),
                )]))
            })
            .ranked(STEP_RANK, STEP_OWNER)
            .observes(
                worth_relational::Observed::Aspect(STEP_EMIT),
                worth_relational::Reach::Settled,
            ),
        )
        .build()
        .unwrap();
    let disk = RamDisk::new();
    let home = Home::open(RamMedia::new(&disk), schema, config(&clock()))
        .unwrap()
        .0;
    let (owner, step_3) = home
        .act(MAIN, |tx| {
            let owner = tx.create_owner(OWNER, SCOPE_A)?;
            let step_3 = tx.create_child(STEP, owner)?;
            tx.put(step_3, STEP_OWNER, vec![Value::Entity(owner)])?;
            tx.put(step_3, STEP_RANK, vec![Value::UInt(3)])?;
            Ok((owner, step_3))
        })
        .unwrap()
        .0;

    // Concurrent race:
    // - tx_move lowers step_3 from rank 3 -> 1 (updating step_3 in table STEP and
    //   source_record of its stable emitted child, leaving table EMITTED untouched).
    // - tx_new inserts step_2 at rank 2 whose emitted child calls earlier(), observing 0
    //   earlier emitted children on the opening head.
    // The commit of tx_new MUST conflict rather than persisting stale EMIT_COUNT == 0.
    let mut tx_move = home.begin(MAIN, None).unwrap();
    let mut tx_new = home.begin(MAIN, None).unwrap();

    tx_move
        .put(step_3, STEP_RANK, vec![Value::UInt(1)])
        .unwrap();
    home.commit(tx_move).into_result().unwrap();

    let step_2 = tx_new.create_child(STEP, owner).unwrap();
    tx_new
        .put(step_2, STEP_OWNER, vec![Value::Entity(owner)])
        .unwrap();
    tx_new
        .put(step_2, STEP_WATCH, vec![Value::Bool(true)])
        .unwrap();
    tx_new.put(step_2, STEP_RANK, vec![Value::UInt(2)]).unwrap();
    let conflict = home.commit(tx_new).into_result();
    assert!(
        matches!(
            conflict,
            Err(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "emitted-child earlier() must conflict when a root moves across its rank gap, got {conflict:?}"
    );
}
