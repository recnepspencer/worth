use worth_query_decl::{Fault};
use worth_query_decl::lowering::{RuleChanges};

// The failure a decision remembers is out of the rule's reach: it can
// neither be made nor cleared.
fn forget(changes: &mut RuleChanges<'_>) {
    changes.fault = Fault::default();
}

fn main() {}
