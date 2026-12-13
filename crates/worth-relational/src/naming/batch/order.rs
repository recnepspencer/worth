//! Checked execution order shared by authored and emitted batches.
use super::{Input, Step};
use crate::kernel::{check_order, kahn, MAX_BATCH};
use crate::Error;

/// The order operations run in: Kahn's order over minted inputs, accepted
/// only after the verified order check.
pub(super) fn mint_order(steps: &[Step]) -> Result<Vec<usize>, Error> {
    let n = steps.len();
    if n > MAX_BATCH {
        return Err(Error::Naming("a naming batch holds at most 16M operations"));
    }
    let mut consumers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (op, step) in steps.iter().enumerate() {
        for input in step.inputs() {
            if let Input::Minted { op: source, .. } = input {
                let Some(consumer) = consumers.get_mut(source) else {
                    return Err(Error::Naming(
                        "a minted input names an operation outside the batch",
                    ));
                };
                consumer.push(op);
            }
        }
    }
    let mut offsets = Vec::with_capacity(n + 1);
    let mut targets = Vec::new();
    offsets.push(0);
    for consumer in &consumers {
        targets.extend_from_slice(consumer);
        offsets.push(targets.len());
    }
    if targets.len() > MAX_BATCH {
        return Err(Error::Naming(
            "a naming batch holds at most 16M minted inputs",
        ));
    }
    let (order, _) =
        kahn(&offsets, &targets, n).ok_or(Error::Naming("minted inputs form a cycle"))?;
    if !check_order(&offsets, &targets, n, &order) {
        return Err(Error::Naming("the mint order failed its check"));
    }
    Ok(order)
}
