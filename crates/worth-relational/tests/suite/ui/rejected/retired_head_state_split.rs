use worth_relational::BranchDerived;

fn reject_dual_head_states(head: BranchDerived) {
    match head {
        BranchDerived::Live { .. } | BranchDerived::Cold { .. } => {}
    }
}

fn main() {}
