use std::collections::{BTreeMap, BTreeSet};

use worth_query_decl::WorthSchema;

// An alias hides the raw type from the derive's syntax, so the collection's
// own `FieldType` bound must refuse it.
type Text = String;
type Bytes = Vec<u8>;

#[derive(WorthSchema)]
#[worth(entity = "acme.ledger")]
pub struct Ledger {
    pub tags: BTreeSet<Text>,
    pub notes: BTreeMap<u16, Bytes>,
}

fn main() {}
