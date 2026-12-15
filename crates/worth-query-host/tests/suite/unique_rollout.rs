//! A unique key rolled out over rows written before it existed: reconciling
//! the branch refuses while two untouched rows share a value, and once it
//! lands every untouched row holds its claim, so a later row taking its
//! value refuses.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, Error, RolloutPosture, Schema, Tx, UniqueDecl, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphBreach, ManualClock, Timestamp, Value};

const TICKET: TableId = TableId::new(1);
/// `[number: Int]`.
const NUMBER: SchemaAspectId = SchemaAspectId::new(1);

fn program(keyed: bool) -> Schema {
    let builder = Schema::builder().table(TICKET).aspect(AspectDecl::fields(
        NUMBER,
        TICKET,
        &[FieldPolicy::Open],
    ));
    match keyed {
        false => builder,
        true => builder.unique(UniqueDecl::new(NUMBER, 0)),
    }
    .build()
    .unwrap()
}

fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone())
}

fn file(tx: &mut Tx, number: i64) -> Result<EntityId, Error> {
    let ticket = tx.create(TICKET, 0, ScopeKey::new(0))?;
    tx.put(ticket, NUMBER, vec![Value::Int(number)])?;
    Ok(ticket)
}

fn breaks_uniqueness<R: std::fmt::Debug>(result: Result<R, Error>) {
    assert!(
        matches!(
            result,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "{result:?}"
    );
}

/// The home under the keyed program over tickets numbered `numbers`, all
/// filed before the key existed, and the tickets.
fn rolled_out(numbers: &[i64]) -> (Home, Vec<EntityId>) {
    let (disk, clock) = (
        RamDisk::new(),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
    );
    let before = Home::open(RamMedia::new(&disk), program(false), config(&clock))
        .unwrap()
        .0;
    let tickets = numbers
        .iter()
        .map(|number| before.act(MAIN, |tx| file(tx, *number)).unwrap().0)
        .collect();
    before.close().unwrap();
    drop(before);
    let config = config(&clock).rollout(RolloutPosture::Ratchet);
    let after = Home::open(RamMedia::new(&disk), program(true), config)
        .unwrap()
        .0;
    assert_eq!(after.reconciliation_status().unwrap().pending, vec![MAIN]);
    (after, tickets)
}

#[test]
fn reconciling_refuses_untouched_rows_that_share_a_new_unique_value() {
    let (home, tickets) = rolled_out(&[7, 7, 8]);
    breaks_uniqueness(home.reconcile_branch(MAIN));
    assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);
    home.act(MAIN, |tx| tx.delete(tickets[0]).map(drop))
        .unwrap();
    home.reconcile_branch(MAIN).unwrap();
    assert!(home.reconciliation_status().unwrap().pending.is_empty());
}

#[test]
fn a_reconciled_branch_claims_every_untouched_row() {
    let (home, _) = rolled_out(&[7, 8]);
    home.reconcile_branch(MAIN).unwrap();
    breaks_uniqueness(home.act(MAIN, |tx| file(tx, 8)));
    home.act(MAIN, |tx| file(tx, 9)).unwrap();
}
