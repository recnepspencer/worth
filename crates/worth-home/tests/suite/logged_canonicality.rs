//! A logged change has one encoding. Recovery reads back what a change
//! names from its record alone and never re-encodes it to compare, so no
//! second byte string may decode to a change.

use worth_authz::Ability;
use worth_home::{DeleteNote, ForkNote};
use worth_id::HomeId;
use worth_relational::{DurabilityPolicy, EffectIntent, EffectPayload, LoggedDelta, MAIN};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{decode_admitted, encode_column, BlobRef, DecodeBudget, Value};

use super::fixture::{
    admit, clock, open, principal, schema, BOUNDS, LABEL, NODE, NOTE, OWNS, PRIVATE, SCOPE,
};

/// The WAL records of a home that forked, merged, granted, tagged, deleted,
/// uploaded and enqueued an effect.
fn records() -> Vec<Vec<u8>> {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let blob = home.blobs().put(b"named").unwrap();
    let named = BlobRef::new(blob.to_bytes(), blob.to_bytes(), 5);
    let (owner, _) = home
        .act(MAIN, |tx| {
            let owner = tx.create(NODE, 0, SCOPE)?;
            let owned = tx.create(NODE, 0, SCOPE)?;
            tx.put(owner, LABEL, vec![Value::text("owner"), Value::Int(1)])?;
            tx.put(owned, LABEL, vec![Value::text("owned"), Value::Int(2)])?;
            tx.put(owned, NOTE, vec![Value::text("some words")])?;
            tx.put(owned, BOUNDS, (0..6).map(Value::Int).collect())?;
            tx.relate(OWNS, owner, owned)?;
            tx.enqueue_effect(EffectIntent {
                destination: 3,
                operation: 7,
                payload: EffectPayload::Blob(named),
                max_sends: None,
            });
            tx.put_record(principal(2), vec![Value::blob(named), Value::Bool(true)])?;
            Ok(owner)
        })
        .unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| {
        tx.put(owner, LABEL, vec![Value::text("renamed"), Value::Int(3)])
    })
    .unwrap();
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, PRIVATE, vec![Value::Int(1); 3])
    })
    .unwrap();
    home.merge_branch(MAIN, fork, &Default::default(), None)
        .unwrap();
    home.delete_branch(fork, None, DeleteNote::None).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    home.tag_frontier_expected(principal(3), None, head)
        .unwrap();
    let mut upload = home.begin_upload(who).unwrap();
    upload.push(b"bytes").unwrap();
    upload.commit().unwrap();
    home.act(MAIN, |tx| tx.delete(owner)).unwrap();
    disk.crash();
    drop(home);
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (_store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    recovery
        .records()
        .iter()
        .map(|record| record.payload().to_vec())
        .collect()
}

#[test]
fn no_changed_byte_of_a_logged_change_decodes_to_a_change_encoded_otherwise() {
    let decode = |bytes: &[u8]| decode_admitted::<LoggedDelta>(bytes, DecodeBudget::STORED);
    let records = records();
    assert!(records.len() >= 9, "{}", records.len());
    let mut accepted = 0;
    for (n, record) in records.iter().enumerate() {
        let logged = decode(record).unwrap();
        assert_eq!(encode_column(&logged).unwrap().as_bytes(), record);
        for at in 0..record.len() {
            for flip in [1, 2, 0x80, 0xff] {
                let mut changed = record.clone();
                changed[at] ^= flip;
                if let Ok(logged) = decode(&changed) {
                    accepted += 1;
                    let again = encode_column(&logged).unwrap();
                    assert!(
                        again.as_bytes() == changed,
                        "record {n}, byte {at} flipped by {flip:#x}"
                    );
                }
            }
        }
    }
    assert!(accepted > 0, "some bytes are free, such as an integer's");
}
