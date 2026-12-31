//! Inspect real archives containing individual group posting shapes.
use super::fixture::{clock, open, schema, LABEL, NODE};
use std::sync::Arc;
use worth_home::inspect_checkpoint;
use worth_id::EntityId;
use worth_relational::{cell, Error, RowKey, SystemCluster, MAIN};
use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits};
use worth_value::{InlineBytes, Value};

fn inspect(fields: Vec<Value>) -> Result<(), Error> {
    let home = open(&RamDisk::new(), schema(), &clock());
    let key = RowKey::system(SystemCluster::Groups, EntityId::new(NODE, 1, 0), LABEL);
    home.act(MAIN, |tx| tx.edit_draft().put(key, cell(fields.clone())))
        .unwrap();
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits: RecoveryLimits::default(),
    };
    let release = [3; 32];
    let receipt = home.backup(&mut archive, request, release).unwrap();
    let base = archive.verify(receipt.id, request.limits).unwrap();
    inspect_checkpoint(
        &base,
        receipt.cut.home,
        request.deployment,
        release,
        &schema(),
        request.limits,
    )
    .map(drop)
}

#[test]
fn only_false_denotes_world_and_only_a_boolean_controls_participation() {
    use Value::{Bool, Entity, UInt};
    let member = || Entity(EntityId::new(NODE, 2, 0));
    inspect(vec![member(), Bool(false), Bool(false)]).unwrap();
    inspect(vec![Bool(false), member(), Bool(true)]).unwrap();
    for fields in [
        vec![Bool(true), member(), Bool(true)],
        vec![member(), Bool(true), Bool(false)],
        vec![UInt(0), member(), Bool(false)],
        vec![member(), UInt(1), Bool(true)],
        vec![member(), member(), UInt(1)],
        vec![member(), Bool(false)],
        vec![member(), UInt(0), Value::Bytes(InlineBytes::default())],
    ] {
        assert_eq!(
            inspect(fields),
            Err(Error::Corrupt("group occupancy posting"))
        );
    }
}

#[test]
fn backup_rejects_missing_or_substituted_writer_material() {
    use worth_store::Media;
    let home = open(&RamDisk::new(), schema(), &clock());
    let disk = RamDisk::new();
    let media = Arc::new(RamMedia::new(&disk));
    let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly).unwrap();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits: RecoveryLimits::default(),
    };
    let receipt = home.backup(&mut archive, request, [3; 32]).unwrap();
    archive.verify(receipt.id, request.limits).unwrap();
    let object = media
        .list("")
        .unwrap()
        .into_iter()
        .find(|s| s.ends_with("-birth"))
        .unwrap();
    assert!(disk.corrupt(&object, 0, &[22; 32]));
    assert!(archive.verify(receipt.id, request.limits).is_err());
    media.remove(&object).unwrap();
    assert!(archive.verify(receipt.id, request.limits).is_err());
}
