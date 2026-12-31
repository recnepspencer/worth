//! What a reader is told, written without the entity ids twins mint
//! apart: a live page's frames (each row entering with its position and
//! disclosed fields, each update's patch by the position of its row, each
//! row leaving by its position), and a query's pages walked by cursor to
//! the last.

use worth_query_decl::lowering::{Declares, Query, WorthQuery};
use worth_query_host::{
    DisclosedEntity, Frame, PinnedSnapshot, QueryOptions, QueryPage, RowDelta, SnapshotRead,
};

use super::lens::e;

/// The most pages a walk follows before calling its cursors endless.
const WALK: usize = 256;

/// A row's disclosed fields, its entity id aside: its debug rendering
/// after the id. Were that rendering to change, the id would stay in, and
/// twins would differ loudly rather than compare less.
pub fn fields<E>(row: &DisclosedEntity<E>) -> String {
    let full = format!("{row:?}");
    match full.split_once("slots: ") {
        Some((_, slots)) => slots.trim_end_matches(" }").to_owned(),
        None => full,
    }
}

/// Brings `rows`, what the frames before built, to `frame`: its kind, and
/// what it told.
pub fn apply<E>(
    frame: Frame<QueryPage<E>, Vec<RowDelta<E>>>,
    rows: &mut Vec<DisclosedEntity<E>>,
) -> (&'static str, Vec<String>) {
    match frame {
        Frame::Reset(page) => {
            *rows = page.into_rows();
            ("reset", rows.iter().map(fields).collect())
        }
        Frame::Delta(deltas) => {
            let told = (deltas.into_iter())
                .map(|delta| {
                    let told = delta_told(&delta, rows);
                    delta.apply(rows);
                    told
                })
                .collect();
            ("delta", told)
        }
        Frame::Pending { until } => ("pending", vec![format!("until {until:?}")]),
        Frame::Quiet => ("quiet", Vec::new()),
    }
}

/// What `delta` tells a consumer holding `rows`.
fn delta_told<E>(delta: &RowDelta<E>, rows: &[DisclosedEntity<E>]) -> String {
    let at = |entity| rows.iter().position(|row| row.entity() == entity);
    match delta {
        RowDelta::Enter { at, row } => format!("enter {at} {}", fields(row)),
        RowDelta::Update { entity, fields } => format!("update {:?} {fields:?}", at(*entity)),
        RowDelta::Leave(entity) => format!("leave {:?}", at(*entity)),
    }
}

/// Every page of `query` that `pin` serves, followed by cursor from the
/// first: each page's rows, entity ids aside.
pub fn walk<P: Declares<Query, Q>, Q: WorthQuery>(
    pin: &PinnedSnapshot<P>,
    query: fn() -> Q,
) -> Result<Vec<Vec<String>>, String> {
    let mut page = pin.query(query()).map_err(e)?;
    let mut pages = Vec::new();
    loop {
        pages.push(page.rows().iter().map(fields).collect());
        let Some(next) = page.next().cloned() else {
            return Ok(pages);
        };
        if pages.len() == WALK {
            return Err(format!("paging: {WALK} pages and the cursor goes on"));
        }
        page = pin
            .query_with(query(), QueryOptions::After(&next))
            .map_err(e)?;
    }
}
