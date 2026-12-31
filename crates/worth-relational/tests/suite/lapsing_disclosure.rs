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
    Pages, Prepared, ReadView, RelationDecl, Schema, SnapshotPins, Tx, MAIN,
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
    fn new(schema: Schema) -> Self {
        let home = HomeId::from_bytes([7; 16]);
        let (store, _) =
            Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
        Self {
            schema,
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
            (
                &pass,
                worth_relational::TxNonce::new(
                    nonce,
                    [0; 32],
                    worth_store::BirthKey::new([19; 32]),
                ),
            ),
            pins,
        )
        .unwrap()
    }

    /// Register the reader and grant reads of scope one until the fifth second.
    fn seeded<T>(&self, populate: impl FnOnce(&mut Tx) -> T) -> (Arc<DbRoot>, T) {
        let pages = Pages::recovering(self.store.checkpoint_reader().unwrap());
        let genesis = Arc::new(DbRoot::genesis(&self.schema, self.store.home(), &pages).unwrap());
        let mut seed = self.begin(&genesis, None, 1);
        seed.set_principal(READER, true).unwrap();
        let lapsing = Grant::allow(
            EntityId::new(TableId::new(95), 1, 0),
            READER,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
        );
        seed.grant(&lapsing.expiring_at(Timestamp::from_unix_micros(5 * SECOND)))
            .unwrap();
        let rows = populate(&mut seed);
        let prepared = Prepared::seal_tx(
            seed,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            self.store.blobs(),
            &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
        )
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(&genesis, None).unwrap().unwrap();
        let at = LogPosition {
            lsn: 1,
            stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
        };
        let head = apply(&genesis, &self.schema, &delta, at, snapshot).unwrap();
        (Arc::new(head), rows)
    }
}

/// Asks whether the reader may read `target`, then refreshes the
/// transaction's authority after the reader's grant has lapsed.
fn asked_across_the_lapse(target: impl FnOnce(EntityId) -> EntityId) -> (bool, Result<(), Error>) {
    let world = World::new(Schema::builder().table(PART).build().unwrap());
    let (head, hidden) =
        world.seeded(|tx| tx.create(PART, 0, ScopeKey::__from_raw_storage(2)).unwrap());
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

const LINK: u32 = 1;

/// The first view sees only the first part, the second sees both, and
/// the third sees only the second part.
fn staggered_grants(related: bool) -> ([EntityId; 2], [ReadView; 3]) {
    let schema = Schema::builder()
        .table(PART)
        .relation(RelationDecl::new(LINK, PART, PART).law(worth_value::GraphLaw::CrossContext))
        .build()
        .unwrap();
    let world = World::new(schema);
    let (root, (from, to)) = world.seeded(|tx| {
        let from = tx.create(PART, 0, ScopeKey::__from_raw_storage(1)).unwrap();
        let to = tx.create(PART, 0, ScopeKey::__from_raw_storage(2)).unwrap();
        if related {
            tx.relate(LINK, from, to).unwrap();
        }
        let grant = Grant::allow(
            EntityId::new(TableId::new(95), 2, 0),
            READER,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(to),
        );
        tx.grant(&grant.starting_at(Timestamp::from_unix_micros(2 * SECOND)))
            .unwrap();
        (from, to)
    });
    let at = |second| {
        let audience = Audience::new(READER, MAIN, Timestamp::from_unix_micros(second * SECOND));
        ReadView::at(world.schema.clone(), root.clone(), audience, None).unwrap()
    };
    ([from, to], [at(1), at(2), at(5)])
}

#[test]
fn edge_diff_tracks_grant_boundaries_without_a_branch_write() {
    use worth_relational::{EdgeChangeKind, EdgeDiff};

    let ([from, to], [early, both, late]) = staggered_grants(true);
    let edge = |change| EdgeDiff {
        kind: LINK,
        from,
        to,
        change,
    };
    assert_eq!(
        both.edge_diff_from(&early).unwrap(),
        [edge(EdgeChangeKind::Added)]
    );
    assert_eq!(
        late.edge_diff_from(&both).unwrap(),
        [edge(EdgeChangeKind::Removed)]
    );
    assert!(late.edge_diff_from(&early).unwrap().is_empty());
}

#[test]
fn a_stored_endpoint_choice_requires_both_rows_in_each_contributing_view() {
    use worth_relational::{DerivedChoice, DerivedDispute, Resolutions, PRESENCE};
    use worth_value::{decode_admitted, DecodeBudget, WorthBinaryValue};

    let ([a, b], [early, both, late]) = staggered_grants(false);
    // Read a stored question with a visible subject. Independent grants
    // isolate the endpoint check from the producer's own disclosure class.
    for (subject, restricted) in [(a, early), (b, late)] {
        let mut bytes = DerivedDispute::FINGERPRINT
            .wire_tag()
            .to_le_bytes()
            .to_vec();
        bytes.extend(subject.to_le_bytes());
        bytes.extend(PRESENCE.get().to_le_bytes());
        bytes.extend(LINK.to_le_bytes());
        bytes.extend(a.min(b).to_le_bytes());
        bytes.extend(a.max(b).to_le_bytes());
        bytes.push(1);
        let dispute: DerivedDispute = decode_admitted(&bytes, DecodeBudget::STORED).unwrap();
        let mut choices = Resolutions::new();
        choices
            .choose_derived(dispute, DerivedChoice::FirstBeforeSecond)
            .unwrap();
        choices.require_disclosed([&both, &both]).unwrap();
        for views in [[&restricted, &both], [&both, &restricted]] {
            assert!(!dispute.visible(&views).unwrap());
            assert!(matches!(
                choices.require_disclosed(views),
                Err(Error::MergePlanChanged)
            ));
        }
    }
}
