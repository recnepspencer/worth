//! BM25 search through declared indexes.

use std::collections::BTreeMap;

use worth_authz::{RowOrder, SortDirection};
use worth_value::CanonicalF64;

use super::entities;
use crate::disclose::{DisclosedEntity, Pinned};
use crate::schema::IndexPlan;
use crate::Error;

/// One search hit: the row as disclosed and its BM25 score.
pub struct Ranked<E> {
    pub(crate) row: DisclosedEntity<E>,
    pub(crate) score: CanonicalF64,
}

impl<E> Ranked<E> {
    pub fn row(&self) -> &DisclosedEntity<E> {
        &self.row
    }

    pub fn score(&self) -> CanonicalF64 {
        self.score
    }
}

/// The `limit` best rows of a declared BM25 index for `terms`, in its
/// declared rank order. Only fields the reader may see feed the terms and
/// corpus statistics, so the ranking itself discloses nothing hidden.
pub(crate) fn search<E>(
    pinned: &Pinned,
    index: &'static str,
    terms: &[&str],
    limit: usize,
) -> Result<Vec<Ranked<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let IndexPlan::Text { aspect, rank } = lowered.plan else {
        return Err(Error::unsupported(
            index,
            "only a BM25 index answers a ranked search",
        ));
    };
    let layout = pinned.core.lowered.layout(lowered.table)?;
    let terms: Vec<String> = terms.iter().map(|term| term.to_lowercase()).collect();
    let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
    // Equal scores break by the declared field, then by entity.
    let (order, resort) = match rank {
        worth_query_decl::RankOrder::RelevanceThen { field } => (
            RowOrder::new().then_by(usize::from(field), SortDirection::Ascending),
            true,
        ),
        worth_query_decl::RankOrder::Relevance => (RowOrder::new(), false),
    };
    // A tie-break decides which of the rows tied at the cut make it, so
    // every row tied with the last one kept is ranked before it decides;
    // a zero limit is refused alike either way.
    let window = if resort && limit > 0 {
        usize::MAX
    } else {
        limit
    };
    pinned.read(|view| {
        let candidates = view.display_sample().map(|sample| view.for_display(sample));
        let source = candidates.as_ref().unwrap_or(view);
        let mut ranked = source.rank(aspect, &terms, window)?;
        if let Some(cut) = limit.checked_sub(1).and_then(|last| ranked.get(last)) {
            let cut = cut.score();
            ranked.retain(|hit| hit.score() >= cut);
        }
        let ids: Vec<_> = ranked.iter().map(|hit| hit.row().entity()).collect();
        let mut rows: BTreeMap<_, _> = entities(source, layout, &ids)?
            .into_iter()
            .map(|row| (row.entity(), row))
            .collect();
        let mut hits = Vec::new();
        for hit in ranked {
            if let Some(row) = rows.remove(&hit.row().entity()) {
                let key = order.key(hit.row().entity(), |field| {
                    row.slots().get(field).and_then(Option::as_ref)
                });
                hits.push((
                    key,
                    Ranked {
                        row,
                        score: hit.score(),
                    },
                ));
            }
        }
        if resort {
            hits.sort_by(|(left_key, left), (right_key, right)| {
                (right.score.cmp(&left.score)).then_with(|| order.compare_keys(left_key, right_key))
            });
        }
        let hits: Vec<_> = hits.into_iter().take(limit).map(|(_, hit)| hit).collect();
        view.collect_selected(hits.iter().map(|hit| hit.row.entity()))?;
        Ok(hits)
    })
}
