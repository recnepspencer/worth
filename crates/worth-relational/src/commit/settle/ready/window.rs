//! The ranks one dispatch may start as concurrent speculative chains.
use std::collections::BTreeSet;

use super::{after, OrderedReady, FIRST};
use crate::derived::wave::OrderKey;
use crate::derived::DerivedState;
use crate::schema::Schema;
use crate::Error;

/// Orders one dispatch looks at for each chain it could start. Crossed or
/// waiting ranks beyond them wait for a later dispatch.
const LOOKAHEAD: usize = 4;

impl OrderedReady {
    pub(super) fn speculation_window(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        width: usize,
    ) -> Result<Vec<OrderKey>, Error> {
        let mut window: Vec<OrderKey> = Vec::new();
        let mut seen_clusters = BTreeSet::new();
        let mut from = Some(FIRST);
        for _ in 0..width.saturating_mul(LOOKAHEAD) {
            let Some(at) = from else { break };
            let Some((order, nodes)) = self.next_ready(state, schema, at)? else {
                break;
            };
            if order.0 == 0 {
                return Ok(Vec::new());
            }
            if order.0 > 1 {
                break;
            }
            from = after(order);
            if window.last().is_some_and(|last| last.1 == order.1) {
                continue;
            }
            let clusters: Vec<u64> = nodes
                .iter()
                .filter_map(|&n| state.output_of(n).map(|k| k.cluster()))
                .collect();
            let crossed = nodes.iter().any(|&n| state.crossed(n));
            if crossed && clusters.iter().any(|c| seen_clusters.contains(c)) {
                continue;
            }
            seen_clusters.extend(clusters);
            window.push(order);
            if window.len() == width {
                break;
            }
        }
        Ok(window)
    }
}
