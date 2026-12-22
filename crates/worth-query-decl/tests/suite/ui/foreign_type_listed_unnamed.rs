//! Only the crate that owns a type may list it without its name.

use worth_query_decl::{CratePrivate, TableId};

impl CratePrivate for TableId {}

fn main() {}
