use std::collections::{BTreeMap, BTreeSet};

use worth_query_decl::{BlobField, SecretField, WorthBinaryValue, WorthSchema};

// An alias hides the raw type from the derive's syntax, so the composite's
// own `FieldType` bound must refuse it.
type Text = String;
type Bytes = Vec<u8>;

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.pair")]
pub struct Pair<T> {
    pub left: T,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.ledger")]
pub struct Ledger {
    pub tags: BTreeSet<Text>,
    pub notes: BTreeMap<u16, Bytes>,
    pub secret: SecretField<Text>,
    pub scan: BlobField<Text>,
    pub pair: Pair<Text>,
}

fn main() {}
