//! Independent source, class and page observations on real branch heads.
mod draft;
pub(super) mod floor;
mod floor_access;
mod interleavings;
mod media;
mod subjects;
mod unreconciled_conflicts;
use super::co_disclosure_world::{CELL, CELLS, HIDDEN, SHEET};
use super::fixture::{admit, clock, config, open, principal, SCOPE};
use std::sync::Arc;
use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_home::{Home, HomeConfig, ReplayActor};
use worth_id::{EntityId, HomeId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, ReadView, Schema, SchemaBuilder, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{encode_column, Value};

pub(super) const OWNER: SchemaAspectId = SchemaAspectId::new(10);
pub(super) const BUCKET: SchemaAspectId = SchemaAspectId::new(11);
pub(super) const PRICE: SchemaAspectId = SchemaAspectId::new(12);
const MEMO: SchemaAspectId = SchemaAspectId::new(13);
pub(super) const SUM: SchemaAspectId = SchemaAspectId::new(14);

pub(super) fn builder() -> SchemaBuilder {
    priced(FieldPolicy::Open)
}

fn priced(policy: FieldPolicy) -> SchemaBuilder {
    let mut b = CELLS
        .declare(Schema::builder().table(SHEET).table(CELL))
        .policy(CELLS.inherited(RebacPolicy::new()));
    for field in [OWNER, BUCKET, MEMO] {
        b = b.aspect(AspectDecl::field(field, CELL, FieldPolicy::Open));
    }
    b.aspect(AspectDecl::field(PRICE, CELL, policy))
}

pub(super) struct Amount;
impl worth_relational::ReductionSource for Amount {
    type Summary = worth_value::ExactSum<i64>;
    const SIGNED: Option<fn(&Self::Summary) -> Option<(u64, i128)>> = Some(|sum| sum.total());
    fn leaf(values: &[Value]) -> Result<Self::Summary, Error> {
        let [Value::Int(amount)] = values else {
            return Err(Error::Schema("expected amount"));
        };
        Ok(Self::Summary::of(*amount))
    }
}
pub(super) fn measure(unit: &'static str) -> worth_relational::ReductionPlan {
    worth_relational::ReductionPlan::new::<Amount>(SUM, unit, vec![OWNER, BUCKET, PRICE], 1, 0)
}
pub(super) fn read(
    head: &ReadView,
    pin: &ReadView,
    owner: EntityId,
    bucket: i64,
) -> Result<worth_value::Whole<worth_value::ExactSum<i64>>, Error> {
    head.reduction(pin, 0, owner, &[Value::Int(bucket)])
}
fn complete(head: &ReadView, pin: &ReadView, owner: EntityId, bucket: i64) -> (u64, i128) {
    let worth_value::Whole::Known(sum) = read(head, pin, owner, bucket).unwrap() else {
        panic!("expected complete reduction")
    };
    sum.total().unwrap()
}
#[test]
fn class_groups_refuse_independently_linked_picks_and_standing() {
    for (pick, standing) in [(PRICE, MEMO), (MEMO, PRICE)] {
        let schema = builder()
            .pick_within(pick, standing, OWNER)
            .reduction(measure("bank.cent"))
            .build();
        assert!(matches!(
            schema,
            Err(Error::Schema(
                "a class reduction cannot read a linked pick or its standing"
            ))
        ));
    }
}

pub(super) fn schema() -> Schema {
    builder().reduction(measure("bank.cent")).build().unwrap()
}

pub(super) fn setup(disk: &RamDisk) -> (Home, EntityId) {
    let home = open(disk, schema(), &clock());
    admit(&home, principal(1), SCOPE, &[Ability::Read]);
    let owner = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    (home, owner)
}

pub(super) fn insert(
    tx: &mut Tx,
    owner: EntityId,
    bucket: i64,
    amount: i64,
) -> Result<EntityId, Error> {
    let row = tx.create_child(CELL, owner)?;
    tx.put(row, OWNER, vec![Value::Entity(owner)])?;
    tx.put(row, BUCKET, vec![Value::Int(bucket)])?;
    tx.put(row, PRICE, vec![Value::Int(amount)])?;
    Ok(row)
}
pub(super) fn view(home: &Home) -> ReadView {
    home.view(MAIN, principal(1), None).unwrap()
}
pub(super) fn total(home: &Home, owner: EntityId, bucket: i64) -> (u64, i128) {
    let pin = view(home);
    complete(&pin, &pin, owner, bucket)
}

#[test]
fn only_the_class_projection_can_write_a_group() {
    let fake = DerivedDecl::tracked(SUM, |reads, row| {
        for aspect in [OWNER, BUCKET, PRICE] {
            reads.get(row, aspect)?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Int(0); 3]))
    });
    assert!(builder()
        .derived(fake)
        .reduction(measure("bank.cent"))
        .build()
        .is_err());
    let (home, owner) = setup(&RamDisk::new());
    let (row, other) = home
        .act(MAIN, |tx| {
            Ok((insert(tx, owner, 7, 42)?, tx.create_owner(SHEET, SCOPE)?))
        })
        .unwrap()
        .0;
    let old = view(&home);
    assert!(matches!(old.get(row, SUM), Err(Error::UnknownAspect(SUM))));
    assert!(matches!(
        old.fields(row, &[SUM]),
        Err(Error::UnknownAspect(SUM))
    ));
    for attempt in 0..7 {
        let result = home.act(MAIN, |tx| match attempt {
            0 => tx.put(
                row,
                SUM,
                vec![Value::Entity(owner), Value::Int(7), Value::Int(0)],
            ),
            1 => tx.remove(row, SUM),
            2 => tx.put(row, OWNER, vec![Value::Entity(other)]),
            3 => tx.remove(row, PRICE),
            4 => tx.put(row, PRICE, vec![Value::UInt(3)]),
            5 => tx.move_scope(row, HIDDEN),
            _ => {
                tx.unrelate(CELLS.via, row, owner)?;
                tx.relate(CELLS.via, row, other)
            }
        });
        assert!(result.is_err(), "attempt {attempt}");
        assert_eq!(view(&home).commit(), old.commit());
        assert_eq!(total(&home, owner, 7), (1, 42));
        assert_eq!(total(&home, other, 7), (0, 0));
    }
}

#[test]
fn class_move_changes_the_audience_at_the_fanout_limit() {
    let (home, owner) = setup(&RamDisk::new());
    admit(&home, principal(2), HIDDEN, &[Ability::Read]);
    home.act(MAIN, |tx| {
        for _ in 0..512 {
            insert(tx, owner, 7, -1)?;
        }
        Ok(())
    })
    .unwrap();
    let before = view(&home);
    assert_eq!(total(&home, owner, 7), (512, -512));
    home.act(MAIN, |tx| tx.move_scope(owner, HIDDEN)).unwrap();
    assert_eq!(
        read(&view(&home), &before, owner, 7),
        Ok(worth_value::Whole::Undisclosed)
    );
    let shown = || {
        let head = home.view(MAIN, principal(2), None).unwrap();
        complete(&head, &head, owner, 7)
    };
    assert_eq!(shown(), (512, -512));
    home.act(MAIN, |tx| insert(tx, owner, 7, 1)).unwrap();
    assert!(home.act(MAIN, |tx| tx.move_scope(owner, SCOPE)).is_err());
    assert_eq!(shown(), (513, -511));
    assert!(!view(&home).exists(owner).unwrap());
}

#[test]
fn cold_prefix_reuses_pages_and_denied_requests_never_enter_the_tree() {
    let disk = RamDisk::new();
    let (home, owner) = setup(&disk);
    admit(&home, principal(2), HIDDEN, &[Ability::Read]);
    let row = home
        .act(MAIN, |tx| {
            let first = insert(tx, owner, 7, i64::MAX)?;
            for i in 0..256 {
                insert(tx, owner, 7, if i % 2 == 0 { 1 } else { -1 })?;
            }
            insert(tx, owner, 8, i64::MIN)?;
            Ok(first)
        })
        .unwrap()
        .0;
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock());
    let hidden = home.view(MAIN, principal(2), None).unwrap();
    let pin = view(&home);
    let missing = EntityId::new(SHEET, owner.slot(), u32::MAX);
    for id in [owner, missing] {
        assert!(!hidden.exists(id).unwrap());
        let before = home.tree_loads().unwrap();
        assert!(!hidden.exists(id).unwrap());
        hidden.require_on_branch(Ability::Enter).unwrap();
        let loads = home.tree_loads().unwrap();
        assert_eq!(
            read(&hidden, &hidden, id, 7),
            Ok(worth_value::Whole::Undisclosed)
        );
        assert_eq!(
            home.tree_loads().unwrap() - loads,
            loads - before,
            "only entry and placement reads"
        );
    }
    assert!(pin.exists(owner).unwrap());
    pin.require_on_branch(Ability::Enter).unwrap();
    let loads = home.tree_loads().unwrap();
    assert_eq!(complete(&pin, &pin, owner, 7), (257, i128::from(i64::MAX)));
    assert!(home.tree_loads().unwrap() > loads);
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(row, MEMO, vec![Value::Int(1)]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 0);
    home.act(MAIN, |tx| {
        tx.put(row, PRICE, vec![Value::Int(0)])?;
        tx.put(row, PRICE, vec![Value::Int(i64::MAX)])
    })
    .unwrap();
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(-1)]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 1);
    home.checkpoint().unwrap();
    assert_eq!(total(&home, owner, 7), (257, -1));
    assert_eq!(
        complete(&view(&home), &pin, owner, 7),
        (257, i128::from(i64::MAX))
    );
}

#[test]
fn replay_adoption_and_environment_copy_all_follow_source_fields() {
    let (home, owner) = setup(&RamDisk::new());
    let row = home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0;
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| tx.put(row, BUCKET, vec![Value::Int(8)]))
        .unwrap();
    assert_eq!(total(&home, owner, 7), (1, 100));
    let adopted = home
        .adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(total(&home, owner, 8), (1, 100));
    home.act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(70)]))
        .unwrap();
    home.revert_commit(MAIN, adopted, ReplayActor::System, None)
        .unwrap();
    assert_eq!(total(&home, owner, 7), (1, 70));
    home.cherry_pick(MAIN, adopted, ReplayActor::System, None)
        .unwrap();
    let fork = home
        .environment_fork(
            Arc::new(RamMedia::new(&RamDisk::new())),
            HomeConfig::new(HomeId::from_bytes([42; 16]), clock()),
        )
        .unwrap()
        .0;
    assert_eq!(total(&fork, owner, 8), (1, 70));
    assert_eq!(total(&fork, owner, 7), (0, 0));
}

#[test]
fn binding_is_checked_for_both_wal_and_checkpoint_suffix() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let (home, owner) = setup(&disk);
        let row = home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0;
        if checkpoint {
            home.checkpoint().unwrap();
        }
        home.act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(70)]))
            .unwrap();
        let next_epoch = home.epoch().next().unwrap();
        drop(home);
        disk.crash();
        let before = media::image(&disk, "");
        for change in 0..3 {
            let mut b = builder();
            let mut index = measure("bank.cent");
            match change {
                0 => index = measure("bank.dollar"),
                1 => {
                    index = worth_relational::ReductionPlan::new::<Amount>(
                        SUM,
                        "bank.cent",
                        vec![OWNER, PRICE, BUCKET],
                        1,
                        0,
                    )
                }
                _ => {
                    b = b.derived(DerivedDecl::new(MEMO, &[], |_, _| {
                        Ok(DerivedOutput::Absent)
                    }))
                }
            }
            let bad = b.reduction(index).build().unwrap();
            assert!(matches!(
                Home::open(RamMedia::new(&disk), bad, config(&clock())),
                Err(Error::Schema("incompatible index or derived declarations"))
            ));
            assert_eq!(media::image(&disk, ""), before);
        }
        let home = open(&disk, schema(), &clock());
        assert_eq!(home.epoch(), next_epoch);
        assert_eq!(total(&home, owner, 7), (1, 70));
        home.act(MAIN, |tx| tx.put(row, PRICE, vec![Value::Int(-2)]))
            .unwrap();
        assert_eq!(total(&home, owner, 7), (1, -2));
    }
}

#[test]
fn member_keys_frame_the_address_and_sums_preserve_their_unit() {
    use worth_value::{ExactSum, WorthBinaryValue};
    let id = EntityId::new(CELL, 1, 2);
    let key = encode_column(&vec![Value::Int(i64::MIN)])
        .unwrap()
        .into_vec();
    let member = ((id, key.clone()), (Vec::<Vec<u8>>::new(), id));
    // Two ids, two vector lengths, the encoded key and the column tag.
    assert_eq!(
        encode_column(&member).unwrap().as_bytes().len(),
        40 + key.len() + 8
    );
    assert_eq!(
        encode_column(&ExactSum::<i64>::of(i64::MAX))
            .unwrap()
            .as_bytes()
            .len(),
        8 + 1 + 8 + 16
    );
    assert_ne!(ExactSum::<u64>::FINGERPRINT, ExactSum::<i64>::FINGERPRINT);
}

#[test]
fn page_shape_and_insertion_order_do_not_change_signed_cancellation() {
    for reverse in [false, true] {
        let (home, owner) = setup(&RamDisk::new());
        let mut amounts = [0, i64::MIN, i64::MAX, 1];
        if reverse {
            amounts.reverse();
        }
        let mut minimum = None;
        for batch in 0..4 {
            home.act(MAIN, |tx| {
                for _ in 0..32 {
                    for amount in amounts {
                        let row = insert(tx, owner, i64::MIN, amount)?;
                        if amount == i64::MIN {
                            minimum = Some(row);
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(total(&home, owner, i64::MIN), (128 * (batch + 1), 0));
        }
        home.act(MAIN, |tx| tx.delete(minimum.unwrap())).unwrap();
        assert_eq!(total(&home, owner, i64::MIN), (511, 1_i128 << 63));
    }
}

#[test]
fn a_group_cannot_use_another_home_or_a_detached_basis_as_its_head() {
    let (home, owner) = setup(&RamDisk::new());
    let (other, twin) = setup(&RamDisk::new());
    assert_eq!(owner, twin);
    let pin = view(&home);
    let detached = pin.basis();
    assert!(matches!(
        read(&pin, &view(&other), owner, 7),
        Err(Error::ForeignView)
    ));
    assert!(matches!(
        read(&detached, &detached, owner, 7),
        Err(Error::ForeignView)
    ));
}
