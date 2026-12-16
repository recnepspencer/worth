//! A reader refused a long field never opens its blob: the twin homes of
//! `SpillDisclosureSeam.lean`, replayed. One home's withheld field is
//! short. Its twin's is long and its blob has rotted on disk. The reader is
//! handed the same row by both, and each read opens the one blob of the
//! long field the reader may see.

use std::sync::OnceLock;

use worth_authz::{Ability, DisclosedField, DisclosedRow, FieldPolicy};
use worth_id::{EntityId, HomeId, SchemaAspectId};
use worth_relational::{AspectDecl, Error, Schema, MAIN, SPILL_THRESHOLD_BYTES};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::{
    seal_secret, InlineBytes, KmsScope, LocalKmsProvider, SecretBinding, SecretInput, Value,
};

use super::field_merge_vectors::lean_vector;
use super::fixture::{admit, clock, open, principal, NODE, SCOPE};

const LEAN: &str = include_str!("../../../../proofs/lean/store/SpillDisclosureSeam.lean");
const SEGMENTS: &str = "blobs/segments";
const READER: u64 = 1;
/// `[open: Text, sensitive: Bytes, secret: Secret, open: Text]`.
const CARD: SchemaAspectId = SchemaAspectId::new(20);
/// What fills the long field the reader may see, and the one it may not.
const SEEN: u8 = b'v';
const REFUSED: u8 = b'w';
static SECRET: OnceLock<Value> = OnceLock::new();

fn schema() -> Schema {
    let policies = [
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
        FieldPolicy::Open,
    ];
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(CARD, NODE, &policies))
        .build()
        .unwrap()
}

fn long(fill: u8) -> Vec<u8> {
    vec![fill; SPILL_THRESHOLD_BYTES]
}

/// Damages the stored bytes of the blob `fill` fills.
fn rot(disk: &RamDisk, fill: u8) {
    let needle = [fill; 64];
    for file in RamMedia::new(disk).list(SEGMENTS).unwrap() {
        let name = format!("{SEGMENTS}/{file}");
        let bytes = disk.contents(&name).unwrap();
        if let Some(at) = bytes.windows(needle.len()).position(|run| run == needle) {
            assert!(disk.corrupt(&name, at, b"rot"));
            return;
        }
    }
    panic!("no stored blob is filled with {fill}");
}

fn sealed(entity: EntityId) -> Value {
    let kms = KmsScope::new("suite").unwrap();
    let binding = SecretBinding {
        home: HomeId::from_bytes([9; 16]),
        entity,
        aspect: "card",
        field: "secret",
        scope: &kms,
    };
    let provider = LocalKmsProvider::from_master_key([5; 32]);
    let plaintext = SecretInput::new(&"hunter2".to_string()).unwrap();
    Value::secret(seal_secret(&provider, binding, &plaintext).unwrap())
}

/// What the reader is handed for the card of a home reopened cold, whose
/// refused field is long when `spilled`, once the blob `rotted` fills is
/// damaged.
fn read(spilled: bool, rotted: Option<u8>) -> Result<DisclosedRow, Error> {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    // Sealing draws a nonce, so the twins share one sealed secret.
    let secret = SECRET.get_or_init(|| sealed(node)).clone();
    let refused = match spilled {
        true => long(REFUSED),
        false => vec![REFUSED],
    };
    let card = vec![
        Value::text("7"),
        Value::Bytes(InlineBytes::try_new(refused).unwrap()),
        secret,
        Value::text(String::from_utf8(long(SEEN)).unwrap()),
    ];
    home.act(MAIN, |tx| tx.put(node, CARD, card)).unwrap();
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    if let Some(fill) = rotted {
        rot(&disk, fill);
    }
    let view = home.view(MAIN, principal(READER), None)?;
    Ok(view.get(node, CARD)?.expect("the card is visible"))
}

fn code(field: &DisclosedField) -> u64 {
    match field {
        DisclosedField::Withheld => 0,
        DisclosedField::Value(_) | DisclosedField::Revealable(_) => 1,
        DisclosedField::Redacted(_) => 2,
    }
}

/// How many of a home's blobs its read opens: those whose damage it meets.
fn opened(spilled: bool) -> u64 {
    let blobs: &[u8] = match spilled {
        true => &[SEEN, REFUSED],
        false => &[SEEN],
    };
    let met = |fill: &&u8| read(spilled, Some(**fill)).is_err();
    u64::try_from(blobs.iter().filter(met).count()).unwrap()
}

#[test]
fn a_refused_long_field_is_never_opened_and_its_twin_reads_the_same() {
    let short = read(false, None).unwrap();
    let twin = read(true, Some(REFUSED)).unwrap();
    let mut found: Vec<u64> = twin.fields().iter().map(code).collect();
    found.extend([opened(false), opened(true), u64::from(short == twin)]);
    assert_eq!(found, lean_vector(LEAN, "disclosureVector"));
    let Some(DisclosedField::Value(Value::Text(seen))) = twin.field(3) else {
        panic!("the long open field is shown");
    };
    assert_eq!(seen.as_bytes(), long(SEEN));
}
