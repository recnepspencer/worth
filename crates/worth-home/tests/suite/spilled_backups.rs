//! A backup carries a home's long fields and long derived outputs as they
//! are stored. Taken from a home reopened cold, it is inspected without a
//! blob store, and it restores into a fresh home that reads every long
//! value back whole, before and after that home reopens cold.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::{inspect_checkpoint, Home, HomeConfig, LaterAuthority, Restored};
use worth_id::{EntityId, HomeId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Schema, MAIN, SPILL_THRESHOLD_BYTES,
};
use worth_store::{
    BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits, StoreSource,
};
use worth_value::{InlineBytes, ManualClock, Value};

use super::fixture::{clock, open, LABEL, LENGTH as SETTLED, NODE, SCOPE};

const DEPLOYMENT: [u8; 32] = [2; 32];
const RELEASE: [u8; 32] = [3; 32];

fn long(fill: u8) -> Vec<u8> {
    vec![fill; SPILL_THRESHOLD_BYTES]
}

/// `LABEL` is `[name: Text, body: Bytes]`; a producer settles, from its
/// name, a long text in `SETTLED`.
fn schema() -> Schema {
    let policies = [FieldPolicy::Open, FieldPolicy::Open];
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &policies))
        .aspect(AspectDecl::fields(SETTLED, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(SETTLED, &[LABEL], |_, inputs| {
            let Some(Value::Text(name)) = inputs[0].and_then(|fields| fields.first()) else {
                return Ok(DerivedOutput::Inline(Vec::new()));
            };
            let settled = name.repeat(SPILL_THRESHOLD_BYTES / name.len() + 1);
            Ok(DerivedOutput::Inline(vec![Value::text(settled)]))
        }))
        .build()
        .unwrap()
}

fn restored(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HomeId::from_bytes([53; 16]), clock.clone())
}

/// The node's long field and its long settled output, read whole.
fn values(home: &Home, node: EntityId) -> [Option<Vec<Value>>; 2] {
    let mut tx = home.begin(MAIN, None).unwrap();
    [LABEL, SETTLED].map(|aspect| tx.get(node, aspect).unwrap())
}

#[test]
fn a_cold_home_backup_inspects_without_its_blobs_and_restores_its_long_values_whole() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let body = Value::Bytes(InlineBytes::try_new(long(b'q')).unwrap());
    let label = vec![Value::text("solid"), body];
    let node = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, label.clone())?;
            Ok(node)
        })
        .unwrap()
        .0;
    let written = values(&home, node);
    let settled = "solid".repeat(SPILL_THRESHOLD_BYTES / 5 + 1);
    assert_eq!(written, [Some(label), Some(vec![Value::text(settled)])]);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);

    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap();
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: DEPLOYMENT,
        limits,
    };
    let receipt = home.backup(&mut archive, request, RELEASE).unwrap();
    let base = archive.verify(receipt.id, limits).unwrap();
    let cut = receipt.cut;
    let report = inspect_checkpoint(&base, cut.home, DEPLOYMENT, RELEASE, &schema(), limits);
    assert_eq!(
        report.unwrap().blobs,
        2,
        "the long field and the long output"
    );

    let (fresh, chain) = (
        RamDisk::new(),
        archive.verify_base(receipt.id, limits).unwrap(),
    );
    let point = (&chain, chain.point(cut.through).unwrap(), limits);
    let destination = StoreSource::Shared(Arc::new(RamMedia::new(&fresh)));
    let identity = (cut.home, DEPLOYMENT, RELEASE);
    let child = Home::restore(
        destination,
        schema(),
        restored(&time),
        identity,
        point,
        LaterAuthority::Refuse,
    );
    let Restored::Child(child, _) = child.unwrap() else {
        panic!("a home that withdrew nothing restores");
    };
    assert_eq!(values(&child, node), written);
    child.close().unwrap();
    drop(child);
    let destination = StoreSource::Shared(Arc::new(RamMedia::new(&fresh)));
    let reopened = Home::open_isolated(destination, schema(), restored(&time), identity);
    assert_eq!(values(&reopened.unwrap(), node), written, "cold, restored");
    assert_eq!(values(&home, node), written, "cold, at its source");
}
