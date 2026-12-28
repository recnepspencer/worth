//! Read fences for a settled phase.

use crate::commit::Tx;
use crate::derived::{signal, DerivedState};
use crate::rows::{RowKey, Scope};
use crate::Error;
use worth_signal::{NodeId, SettledRead};

/// Records every read the `touched` nodes rest on in the transaction's
/// read set, empty results and absent rows included, so the writer fence
/// re-checks them as if the action had read them itself. A read of another
/// output is a read of that output's row.
pub(super) fn fence_reads(
    tx: &mut Tx,
    state: &DerivedState,
    touched: &[NodeId],
) -> Result<(), Error> {
    // Consecutive formula evaluations often read the same owner and
    // field at the same positions. Only skip a key already fenced here.
    let mut fenced = [None; 8];
    for &node in touched {
        for region in state.regions(node)? {
            tx.probes
                .get_mut()
                .push(region.fence(&tx.schema, &tx.indexes, tx.rows.base())?);
        }
    }
    let mut fence = tx.rows.settlement_reads();
    for node in touched {
        let reads = state.graph.recorded_reads(*node).map_err(signal)?;
        for (at, reading) in reads.enumerate() {
            let key = match reading {
                SettledRead::Row { key, .. } => key,
                // Fenced above by asking its index again.
                SettledRead::Region { .. } => continue,
                SettledRead::Node { node, .. } => {
                    let Some(key) = state.output_of(node) else {
                        continue;
                    };
                    key
                }
                SettledRead::Range { keys, .. } => {
                    let (low, high) = (keys.low, keys.high);
                    // Rank postings live only in the graph source. Direct authored
                    // ranks live in their own table inside the owner's cluster;
                    // inherited ranks (emitted or rank-parent child tables) depend
                    // on a parent rank in another table, so retain the owner-cluster
                    // fence for tables that inherit rank.
                    if low.scope() == Scope::Volatile {
                        let tables = [low.entity().table(), high.entity().table()];
                        let range = if tables
                            .into_iter()
                            .any(|table| tx.schema.inherits_rank(table))
                        {
                            RowKey::cluster_range(Scope::Branch, low.cluster())
                        } else {
                            RowKey::tables_range(Scope::Branch, low.cluster(), tables)
                        };
                        fence.range(*range.start(), *range.end())?;
                    } else {
                        fence.range(low, high)?;
                    }
                    continue;
                }
            };
            // A posting is reached through its fenced prefix.
            if key.scope() == Scope::Volatile {
                continue;
            }
            if let Some(prior) = fenced.get_mut(at)
                && prior.replace(key) == Some(key)
            {
                continue;
            }
            fence.point(key)?;
        }
    }
    Ok(())
}
