use worth_query_decl::lowering::RuleChanges;

// Only a home hands a rule its candidate, with the reads and charges it
// answers for.
fn candidate<'a>() -> RuleChanges<'a> {
    RuleChanges {
        watch: &[],
        reads: &[],
        rows: &[],
        edges: &[],
        lookup: &|_| Ok(None),
        adjacent: &|_, _, _| Ok(Vec::new()),
        charge: &|_| Ok(()),
    }
}

fn main() {}
