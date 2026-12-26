use worth_relational::{BranchDerived, HeadState};

fn reject_dual_head_states(head: BranchDerived) {
    let _ = HeadState::Live;
    let _ = HeadState::Cold;
    match head {
        BranchDerived::Live { .. } | BranchDerived::Cold { .. } => {}
    }
}

fn main() {}
