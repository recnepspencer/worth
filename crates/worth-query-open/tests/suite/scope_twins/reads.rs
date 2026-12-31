//! Everything one pin of the twin homes answers, as text, so two pins can
//! be held to the same bytes.

use worth_query_decl::lowering::EdgeDirection;
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Cursor, DisclosedEntity, PinnedSnapshot, SnapshotRead};
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::WalkLimit;

use super::{Everything, FromCode, InCodes, Item, Links, Ranked, Text, Twin};

pub fn rows(rows: &[DisclosedEntity<Item>]) -> String {
    let told = rows
        .iter()
        .map(|row| format!("{:?}", (row.entity(), row.fields().collect::<Vec<_>>())));
    told.collect::<Vec<_>>().join("\n")
}

/// Every page of one query with the bytes of each cursor, each entity once.
macro_rules! walk {
    ($pin:expr, $told:expr, $query:expr) => {{
        let mut cursor: Option<Cursor> = None;
        let mut each: Vec<EntityId> = Vec::new();
        loop {
            let page = match &cursor {
                Some(after) => {
                    $pin.query_with($query, worth_query_host::QueryOptions::After(after))
                }
                None => $pin.query($query),
            }
            .unwrap();
            each.extend(page.rows().iter().map(DisclosedEntity::entity));
            $told.push(format!("{:?} {}", page.plan(), rows(page.rows())));
            cursor = page.next().cloned();
            match &cursor {
                Some(next) => $told.push(format!("{:?}", next.as_bytes())),
                None => break,
            }
        }
        let count = each.len();
        each.sort();
        each.dedup();
        assert_eq!(each.len(), count, "paging repeats no row");
    }};
}

/// Everything `pin` answers of the items.
pub fn told(pin: &PinnedSnapshot<Twin>, roots: &[EntityRef<Item>]) -> Vec<String> {
    let mut told = Vec::new();
    walk!(pin, told, InCodes { codes: vec![2, 0] });
    walk!(pin, told, FromCode { least: 1 });
    walk!(pin, told, Everything);
    for limit in [1, 3, 5, 40] {
        for terms in [&["alpha"][..], &["gamma", "beta"], &["delta"]] {
            let hits = pin.search::<Text>(terms, limit).unwrap();
            let mut each: Vec<_> = hits.iter().map(|hit| hit.row().entity()).collect();
            each.sort();
            each.dedup();
            assert_eq!(each.len(), hits.len(), "search repeats no row");
            told.push(format!(
                "{:?}",
                hits.iter()
                    .map(|h| (h.row().entity(), h.score()))
                    .collect::<Vec<_>>()
            ));
        }
    }
    for &root in roots {
        for rows in [1, 2, 50] {
            let near = pin.neighbors::<Links>(root, rows).unwrap();
            told.push(format!("{:?} {}", near.steps(), near.truncated()));
            let near = pin.neighbors_in::<Links>(root, rows).unwrap();
            told.push(format!("{:?} {}", near.steps(), near.truncated()));
            let walk = pin
                .walk::<Links>(root, EdgeDirection::Out, WalkLimit::new(3, rows * 3))
                .unwrap();
            told.push(format!("{:?} {}", walk.steps(), walk.truncated()));
        }
    }
    let batch = pin.neighbors_many::<Links, Ranked>(roots, 17).unwrap();
    told.push(format!(
        "{:?} {}",
        batch.unique_targets(),
        batch.truncated()
    ));
    let many = pin.project_many::<Ranked>(roots).unwrap();
    told.push(format!(
        "{:?}",
        many.iter().map(|(id, m)| (*id, m.rank)).collect::<Vec<_>>()
    ));
    told
}
