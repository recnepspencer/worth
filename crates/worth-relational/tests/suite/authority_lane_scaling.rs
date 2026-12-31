//! Authority-lane scaling and branch-grant change detection.

use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{CommitSeq, EntityId, HomeId, RecoveryEpoch, Stamp, TableId};
use worth_relational::{
    admit, apply, ActOp, Admission, DbRoot, Fence, Holder, LogPosition, Pages, Prepared, Schema,
    SnapshotPins, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{Clock, SystemClock, Timestamp};

const PRINCIPALS: TableId = TableId::new(90);
const GRANTS: TableId = TableId::new(95);

struct World {
    schema: Schema,
    store: Store,
    admission: Arc<Admission>,
    pins: Arc<SnapshotPins>,
    lsn: u64,
}

impl World {
    fn new() -> Self {
        let schema = Schema::builder().build().unwrap();
        let home = HomeId::from_bytes([19; 16]);
        let (store, _) =
            Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
        Self {
            schema,
            store,
            admission: Arc::default(),
            pins: Arc::default(),
            lsn: 0,
        }
    }

    fn genesis(&self) -> Arc<DbRoot> {
        let pages = Pages::recovering(self.store.checkpoint_reader().unwrap());
        Arc::new(DbRoot::genesis(&self.schema, self.store.home(), &pages).unwrap())
    }

    fn commit(&mut self, root: &Arc<DbRoot>, edit: impl FnOnce(&mut Tx)) -> Arc<DbRoot> {
        self.lsn += 1;
        let pass = admit::<ActOp>(&self.admission).unwrap();
        let holder = Holder::admit(
            &self.admission,
            worth_relational::Role::Session,
            Fence::SessionThenPublication,
        )
        .unwrap();
        let mut tx = Tx::new(
            self.schema.clone(),
            root.clone(),
            MAIN,
            None,
            (
                &pass,
                worth_relational::TxNonce::new(
                    self.lsn,
                    [0; 32],
                    worth_store::BirthKey::new([19; 32]),
                ),
            ),
            (holder, &self.pins),
        )
        .unwrap();
        edit(&mut tx);
        let prepared = Prepared::seal_tx(
            tx,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            self.store.blobs(),
            &|| Ok(Timestamp::UNIX_EPOCH),
        )
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(root, None).unwrap().unwrap();
        let at = LogPosition {
            lsn: self.lsn,
            stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(self.lsn)),
        };
        Arc::new(apply(root, &self.schema, &delta, at, snapshot).unwrap())
    }
}

#[test]
fn branch_grant_change_invalidates_authority_unchanged() {
    let mut world = World::new();
    let root = world.genesis();
    let alice = EntityId::new(PRINCIPALS, 1, 0);
    let root = world.commit(&root, |tx| {
        tx.set_principal(alice, true).unwrap();
    });
    let grant_id = EntityId::new(GRANTS, 1, 0);
    let granted = world.commit(&root, |tx| {
        tx.grant(&Grant::allow(
            grant_id,
            alice,
            Rights::of(&[Ability::Read, Ability::Enter]),
            GrantTarget::Branch(MAIN),
        ))
        .unwrap();
    });
    assert!(
        !granted.authority_unchanged(&root, [MAIN]).unwrap(),
        "adding a branch-only grant must invalidate authority_unchanged"
    );
    let revoked = world.commit(&granted, |tx| {
        tx.revoke(GrantTarget::Branch(MAIN), grant_id).unwrap();
    });
    assert!(
        !revoked.authority_unchanged(&granted, [MAIN]).unwrap(),
        "revoking a branch-only grant must invalidate authority_unchanged"
    );
    // Unchanged authority returns true.
    assert!(revoked.authority_unchanged(&revoked, [MAIN]).unwrap());
}

fn measure_authority_updates(principals: u64, updates: u64) -> std::time::Duration {
    let mut world = World::new();
    let mut root = world.genesis();
    root = world.commit(&root, |tx| {
        for slot in 1..=principals {
            tx.set_principal(EntityId::new(PRINCIPALS, slot, 0), true)
                .unwrap();
        }
    });
    // Force AuthorityLanes to build once on the populated home.
    let _ = root.authority.of(&root.home_rows).unwrap();
    let target = EntityId::new(PRINCIPALS, 1, 0);
    let timer = SystemClock::default();
    let start = timer.monotonic();
    for step in 0..updates {
        let active = step % 2 == 1;
        root = world.commit(&root, |tx| {
            tx.set_principal(target, active).unwrap();
        });
    }
    let _ = root.authority.of(&root.home_rows).unwrap();
    timer.monotonic().saturating_duration_since(start)
}

#[test]
fn authority_write_scales_logarithmically_across_many_principals() {
    // Warm up once before measuring.
    let _ = measure_authority_updates(100, 10);
    let small = measure_authority_updates(500, 120);
    let large = measure_authority_updates(5_000, 120);
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    assert!(
        ratio < 4.0,
        "10x principal population (500 -> 5000) should scale near O(log N), got ratio {ratio:.2}x (small={small:?}, large={large:?})"
    );
}
