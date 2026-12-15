//! Whether a transaction's audience may act on a row it cannot see answers
//! exactly as for a row that does not exist: both disclose, so a grant
//! boundary between the transaction's opening and its seal refuses either
//! alike, rather than refusing only the attempt that asked about a row
//! that exists.

use std::sync::Arc;

use worth_authz::{Ability, Audience, Grant, GrantTarget, Rights};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{CommitSeq, EntityId, HomeId, RecoveryEpoch, ScopeKey, Stamp, TableId};
use worth_relational::{
    admit, apply, ActOp, Admission, ConflictReason, DbRoot, Error, Fence, Holder, LogPosition,
    Pages, Prepared, Schema, SnapshotPins, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Timestamp;

const PART: TableId = TableId::new(20);
const SECOND: i64 = 1_000_000;
const READER: EntityId = EntityId::new(TableId::new(90), 1, 0);

struct World {
    schema: Schema,
    store: Store,
    admission: Arc<Admission>,
    pins: Arc<SnapshotPins>,
}

impl World {
    fn new() -> Self {
        let home = HomeId::from_bytes([7; 16]);
        let (store, _) =
            Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
        Self {
            schema: Schema::builder().table(PART).build().unwrap(),
            store,
            admission: Arc::default(),
            pins: Arc::default(),
        }
    }

    fn begin(&self, root: &Arc<DbRoot>, actor: Option<Audience>, nonce: u64) -> Tx {
        let pass = admit::<ActOp>(&self.admission).unwrap();
        let holder = Holder::admit(
            &self.admission,
            worth_relational::Role::Session,
            Fence::SessionThenPublication,
        )
        .unwrap();
        let pins = (holder, &self.pins);
        Tx::new(
            self.schema.clone(),
            root.clone(),
            MAIN,
            actor,
            (&pass, nonce),
            pins,
        )
        .unwrap()
    }

    /// The head after a system transaction registers the reader, grants it
    /// reads of scope one until the fifth second, and places a row in scope
    /// two, which the reader may never see; and that row.
    fn seeded(&self) -> (Arc<DbRoot>, EntityId) {
        let pages = Pages::recovering(self.store.checkpoint_reader().unwrap());
        let genesis = Arc::new(DbRoot::genesis(&self.schema, self.store.home(), &pages).unwrap());
        let mut seed = self.begin(&genesis, None, 1);
        seed.set_principal(READER, true).unwrap();
        let lapsing = Grant::allow(
            EntityId::new(TableId::new(95), 1, 0),
            READER,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(ScopeKey::new(1)),
        );
        seed.grant(&lapsing.expiring_at(Timestamp::from_unix_micros(5 * SECOND)))
            .unwrap();
        let hidden = seed.create(PART, 0, ScopeKey::new(2)).unwrap();
        let prepared = Prepared::seal_tx(
            seed,
            None,
            ExecutionRequestPolicy::Serial,
            self.store.blobs(),
        )
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(&genesis, None).unwrap().unwrap();
        let at = LogPosition {
            lsn: 1,
            stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
        };
        let head = apply(&genesis, &self.schema, &delta, at, snapshot).unwrap();
        (Arc::new(head), hidden)
    }
}

/// Asks whether the reader may read `target`, then refreshes the
/// transaction's authority after the reader's grant has lapsed.
fn asked_across_the_lapse(target: impl FnOnce(EntityId) -> EntityId) -> (bool, Result<(), Error>) {
    let world = World::new();
    let (head, hidden) = world.seeded();
    let opened = Audience::new(READER, MAIN, Timestamp::from_unix_micros(SECOND));
    let mut tx = world.begin(&head, Some(opened), 2);
    let permitted = tx.permits(Ability::Read, target(hidden)).unwrap();
    let refreshed = tx.refresh_authority(Timestamp::from_unix_micros(10 * SECOND));
    (permitted, refreshed)
}

#[test]
fn an_absent_row_and_a_hidden_one_are_refused_alike_when_a_grant_lapses_before_seal() {
    for (world, target) in [
        (
            "absent",
            (|_| EntityId::new(PART, 99, 0)) as fn(EntityId) -> EntityId,
        ),
        ("hidden", |hidden| hidden),
    ] {
        let (permitted, refreshed) = asked_across_the_lapse(target);
        assert!(!permitted, "{world}: the reader may not read it");
        assert!(
            matches!(
                refreshed,
                Err(Error::Conflict(ConflictReason::ReadSetChanged))
            ),
            "{world}: {refreshed:?}"
        );
    }
}
