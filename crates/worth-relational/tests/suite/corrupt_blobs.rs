//! A blob whose stored bytes rotted on disk is refused with the typed
//! `CorruptBlob`, naming the chunk, wherever the home reads it — here an
//! index extractor feeding on the blob's bytes — never with an untyped
//! storage error or a silently wrong value.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use worth_authz::FieldPolicy;
use worth_id::SchemaAspectId;
use worth_relational::{AspectDecl, Error, Extractor, Home, IndexDecl, Schema, MAIN};
use worth_store::FsMedia;
use worth_value::{BlobRef, Value};

use super::fixture::{clock, config, NODE, SCOPE};

/// `[document: Blob]`, multikey-indexed by its byte length.
const DOC: SchemaAspectId = SchemaAspectId::new(20);

fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(DOC, NODE, &[FieldPolicy::Open]))
        .index(IndexDecl::Multikey { aspect: DOC })
        .extract(
            DOC,
            Extractor::new(|input| match input.fields().first() {
                Some(Value::Blob(blob)) => {
                    let bytes = input.blob(blob)?;
                    Ok(vec![Value::Int(i64::try_from(bytes.len()).unwrap())])
                }
                _ => Ok(Vec::new()),
            }),
        )
        .build()
        .unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("worth-relational")
        .join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Stores `bytes` (one chunk) and answers the reference a row holds.
fn stored(home: &Home, bytes: &[u8]) -> BlobRef {
    let id = home.store().blobs().put(bytes).unwrap();
    let content: [u8; 32] = Sha256::digest(bytes).into();
    BlobRef::new(content, id.to_bytes(), u64::try_from(bytes.len()).unwrap())
}

/// The segment file holding the one stored copy of `bytes`, and where.
fn stored_at(dir: &Path, bytes: &[u8]) -> (PathBuf, usize) {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir.join("blobs/segments")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "seg") {
            continue;
        }
        let stored = std::fs::read(&path).unwrap();
        let hits = (0..=stored.len().saturating_sub(bytes.len()))
            .filter(|&at| stored[at..].starts_with(bytes));
        found.extend(hits.map(|at| (path.clone(), at)));
    }
    let [one] = found.as_slice() else {
        panic!("one stored copy, found {found:?}");
    };
    one.clone()
}

fn attach(home: &Home, blob: BlobRef) -> Result<(), Error> {
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, DOC, vec![Value::blob(blob)])
    })
    .map(drop)
}

#[test]
fn a_blob_flipped_on_disk_is_refused_as_corrupt_naming_its_chunk() {
    let dir = scratch("corrupt-blob");
    let home = Home::open(FsMedia::open(&dir).unwrap(), schema(), config(&clock()))
        .unwrap()
        .0;
    let (healthy, rotted) = (vec![7u8; 4096], vec![9u8; 4096]);
    attach(&home, stored(&home, &healthy)).unwrap();
    let blob = stored(&home, &rotted);
    let (file, at) = stored_at(&dir, &rotted);
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[at + 100] ^= 0x01;
    std::fs::write(&file, bytes).unwrap();
    let refused = attach(&home, blob).unwrap_err();
    let chunk = hex(&Sha256::digest(&rotted));
    assert!(
        matches!(&refused, Error::CorruptBlob { chunk: named } if *named == chunk),
        "{refused:?}"
    );
    assert_eq!(refused.spec().code, "REL_CORRUPT_BLOB");
    // The rotted chunk was moved aside; reading it again stays corrupt.
    assert!(matches!(
        attach(&home, blob),
        Err(Error::CorruptBlob { .. })
    ));
}

#[test]
fn contiguous_blob_extraction_refuses_oversized_input_before_indexing() {
    let dir = scratch("extract-limit");
    let home = Home::open(FsMedia::open(&dir).unwrap(), schema(), config(&clock()))
        .unwrap()
        .0;
    let blob = stored(&home, &vec![7; (4 << 20) + 1]);
    assert!(
        matches!(attach(&home,blob),Err(Error::Store(worth_store::Error::TooLarge{bytes,limit})) if bytes==limit+1 && limit==4<<20)
    );
}
