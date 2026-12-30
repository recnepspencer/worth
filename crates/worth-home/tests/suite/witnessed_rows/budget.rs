//! A settlement budget counts work on hidden rows, the one thing about them
//! that is told. The refusal says only that the budget was spent.
use std::collections::BTreeSet;
use std::num::NonZeroU64;

use worth_exec::{ExecutionBudget, ExecutionStop};
use worth_home::CommitOutcome;
use worth_relational::{IndexDecl, IndexQuery, PairEnd, PairInputs, Stop};

use super::*;

const SPOT: SchemaAspectId = SchemaAspectId::new(4);
const LEFT: SchemaAspectId = SchemaAspectId::new(5);
const RIGHT: SchemaAspectId = SchemaAspectId::new(6);

/// Parts standing at one spot settle a row for each two of them.
fn joined() -> SchemaBuilder {
    let end = PairEnd {
        table: PART,
        index: SPOT,
        keys: vec![SPOT],
        status: None,
    };
    let pairs = PairInputs {
        version: 1,
        row_version: 1,
        pad: None,
        ends: [end.clone(), end],
        sides: [LEFT, RIGHT],
        fields: BTreeSet::from([SPOT]),
        detail: BTreeSet::new(),
        payload: None,
    };
    let join = DerivedDecl::tracked(OUTPUT, |reads, left| {
        let Some(spot) = reads.pair_key(left, SPOT)? else {
            return Ok(DerivedOutput::Absent);
        };
        let key = spot[0].ordered_key().unwrap();
        let same = IndexQuery::Neighbor {
            end: Some(key.clone()),
            key,
            predecessor: false,
            inclusive: true,
        };
        for right in reads.pair_partners(same)? {
            if right > left {
                let ends = [left, right];
                let key = ends.map(EntityId::to_le_bytes).concat();
                let named = [LEFT, RIGHT].into_iter().zip(ends);
                let fields = named.map(|(side, end)| (side, vec![Value::Entity(end)]));
                let key = InlineBytes::try_new(key).unwrap();
                reads.emit_witnessed(PAIR, key, fields.collect(), BTreeSet::from(ends))?;
            }
        }
        Ok(DerivedOutput::Absent)
    });
    let open = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    Schema::builder()
        .table(PART)
        .table(PAIR)
        .aspect(open(OUTPUT, PART))
        .aspect(open(SPOT, PART))
        .aspect(open(LEFT, PAIR))
        .aspect(open(RIGHT, PAIR))
        .index(IndexDecl::Ordered {
            aspect: SPOT,
            field: 0,
        })
        .derived(join.emits(PAIR).pairs(pairs))
}

fn stand(tx: &mut Tx, owner: ScopeKey) -> Result<EntityId, Error> {
    let part = tx.create(PART, 4, owner)?;
    tx.put(part, SPOT, vec![Value::UInt(7)])?;
    Ok(part)
}

/// Stands one part where `hidden` others already do, within 40 units.
fn insert_among(hidden: usize) -> Result<(), Error> {
    let home = opened(joined());
    home.act(MAIN, |tx| {
        (0..hidden).try_for_each(|_| stand(tx, DENIED).map(|_| ()))
    })
    .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    let most = |units| NonZeroU64::new(units).unwrap();
    tx.set_budget(ExecutionBudget::bounded(most(40), NonZeroU64::MAX));
    stand(&mut tx, OWNERS[0]).unwrap();
    match home.commit(tx) {
        CommitOutcome::Committed(_) => Ok(()),
        CommitOutcome::ProvenNoEffect(refused) => Err(refused),
        CommitOutcome::Indeterminate(error) => panic!("{error:?}"),
    }
}

#[test]
fn a_commit_over_its_budget_says_only_that() {
    insert_among(0).unwrap();
    let refused = [60, 90].map(|hidden| insert_among(hidden).unwrap_err());
    let told = refused.map(|refused| {
        assert_eq!(
            refused.interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        format!("{refused:?} {refused} {:?}", refused.spec())
    });
    assert_eq!(told[0], told[1]);
}
