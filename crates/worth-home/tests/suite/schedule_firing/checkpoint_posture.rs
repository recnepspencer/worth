//! Cold opens leave checkpoint rows untouched. Reads and replacements must
//! still detect invalid posture tags, including in an otherwise valid archive.
use super::super::fixture::{checkpoint::corrupt_record, clock, config, open, schema};
use std::sync::Arc;
use worth_home::{inspect_checkpoint, Home, HomeConfig, LaterAuthority};
use worth_id::HomeId;
use worth_relational::{EffectPosture, Error, SchedulePosture, MAIN};
use worth_store::{
    BackupArchive, BackupRequest, Commit, DirectoryMode, Durability, RamDisk, RamMedia,
    RecoveryLimits, Store, StoreConfig, StoreSource,
};

const CORRUPT: Error = Error::Corrupt("home posture row");

fn malformed() -> RamDisk {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    home.set_schedule_posture(SchedulePosture::Paused).unwrap();
    home.set_effect_posture(EffectPosture::Scoped([987654321].into()))
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    // Three UInt fields, each stored in its row: schedule tag, Scoped tag,
    // unique destination.
    let wire = |timer| {
        [timer, 2_u64, 987654321]
            .into_iter()
            .flat_map(|v| [0, 2].into_iter().chain(v.to_le_bytes()))
            .collect::<Vec<_>>()
    };
    corrupt_record(&disk, &wire(3), &wire(99));
    disk
}

fn child() -> HomeConfig {
    HomeConfig::new(HomeId::from_bytes([53; 16]), clock())
}

#[test]
fn a_cold_open_defers_corruption_to_the_first_posture_access() {
    let disk = malformed();
    let home = open(&disk, schema(), &clock());
    assert_eq!(home.tree_loads().unwrap(), 0);
    assert_eq!(home.schedule_posture(), Err(CORRUPT));
    assert_eq!(home.effect_posture(), Err(CORRUPT));
    assert_eq!(home.next_wake(MAIN), Err(CORRUPT));
    assert_eq!(home.fire_due(MAIN), Err(CORRUPT));
    assert_eq!(home.set_effect_posture(EffectPosture::Live), Err(CORRUPT));
    assert_eq!(
        home.set_schedule_posture(SchedulePosture::Running),
        Err(CORRUPT)
    );
    assert_eq!(
        home.environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), child())
            .err(),
        Some(CORRUPT)
    );
}

#[test]
fn a_valid_wal_replacement_cannot_mask_a_bad_checkpoint_posture() {
    let disk = malformed();
    let source = RamDisk::new();
    let home = open(&source, schema(), &clock());
    let id = home.home_id();
    home.set_schedule_posture(SchedulePosture::Running).unwrap();
    drop(home);
    let (_, recovery) = Store::open(RamMedia::new(&source), StoreConfig::new(id)).unwrap();
    let [_, replacement] = recovery.records() else {
        panic!("one posture edit")
    };
    let (store, _) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    assert!(matches!(
        store
            .commit(replacement.payload(), Durability::StrictFullSync, ())
            .unwrap(),
        Commit::Durable(_)
    ));
    drop(store);
    assert_eq!(
        Home::open(RamMedia::new(&disk), schema(), config(&clock())).err(),
        Some(CORRUPT)
    );
}

#[test]
fn offline_inspection_and_isolated_restore_reject_a_bad_checkpoint_posture() {
    let home = open(&malformed(), schema(), &clock());
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits,
    };
    let receipt = home.backup(&mut archive, request, [3; 32]).unwrap();
    let chain = archive.verify_base(receipt.id, limits).unwrap();
    let identity = (receipt.cut.home, [2; 32], [3; 32]);
    assert_eq!(
        inspect_checkpoint(
            chain.base(),
            identity.0,
            identity.1,
            identity.2,
            &schema(),
            limits
        )
        .err(),
        Some(CORRUPT)
    );
    let destination = StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new())));
    let point = chain.point(receipt.cut.through).unwrap();
    assert_eq!(
        Home::restore(
            destination,
            schema(),
            child(),
            identity,
            (&chain, point, limits),
            LaterAuthority::Refuse
        )
        .err(),
        Some(CORRUPT)
    );
}
