use worth_exec::ExecutionRequestPolicy;
use worth_relational::{settle_unsealed, Error, Tx};

// Settling a draft spends the work of the request that asked for it, so a
// policy alone, which bounds and cancels nothing, does not settle one.
fn settle(tx: &mut Tx) -> Result<(), Error> {
    settle_unsealed(tx, ExecutionRequestPolicy::Serial)
}

fn main() {}
