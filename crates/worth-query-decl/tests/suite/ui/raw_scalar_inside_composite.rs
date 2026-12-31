use std::collections::{BTreeMap, BTreeSet};

use worth_query_decl::{BlobField, SecretField, WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

// An alias hides the raw type from the derive's syntax, so the composite's
// own `FieldType` bound must refuse it.
type Text = String;
type Bytes = Vec<u8>;

#[derive(WorthBinaryValue)]
#[worth(name = "acme.pair")]
pub struct Pair<T> {
    pub left: T,
}

#[derive(WorthEntity)]
#[worth(name = "acme.ledger")]
pub struct Ledger {
    pub tags: BTreeSet<Text>,
    pub notes: BTreeMap<u16, Bytes>,
    pub secret: SecretField<Text>,
    pub scan: BlobField<Text>,
    pub pair: Pair<Text>,
}

fn main() {}
