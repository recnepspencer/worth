//! Paging through tied rows while they move visits each row once, and a
//! cursor says nothing of the scope that held the row it follows.

use worth_id::{derive, Domain};
use worth_query_decl::{EntityId, ScopeKey};
use worth_query_host::{Cursor, CursorRefusal};

use super::{world, Kind, MoveOp, SEEN};

const KINDS: [Kind; 4] = [
    Kind::FirstOfCode(1),
    Kind::Lowest,
    Kind::Highest,
    Kind::ByRisk,
];

#[test]
fn paging_while_every_row_moves_visits_each_row_once() {
    for kind in KINDS {
        let world = world();
        let rows = world.tied(11, SEEN[0]);
        let mut seen: Vec<EntityId> = Vec::new();
        let mut cursor: Option<Cursor> = None;
        for turn in 1.. {
            let page = kind.after(&world.reader, cursor.as_ref()).unwrap();
            seen.extend(page.rows().iter().map(|row| row.entity()));
            // Already shown and not yet shown rows both change scope.
            for (at, &row) in rows.iter().enumerate() {
                world.place(row, SEEN[(at + turn) % SEEN.len()]);
            }
            cursor = page.next().cloned();
            if cursor.is_none() {
                break;
            }
        }
        let each: Vec<EntityId> = rows.iter().map(|row| row.id()).collect();
        assert_eq!(seen, each, "{kind:?}");
    }
}

#[test]
fn a_cursor_is_the_same_whichever_visible_scope_holds_its_row() {
    for kind in KINDS {
        let world = world();
        let rows = world.tied(5, SEEN[0]);
        let token = || {
            let page = kind.after(&world.reader, None).unwrap();
            page.next().unwrap().as_bytes().to_vec()
        };
        let issued = token();
        for scope in SEEN {
            for &row in &rows {
                world.place(row, scope);
                assert_eq!(token(), issued, "{kind:?} {scope:?}");
            }
        }
    }
}

/// The token this home would have issued for `cursor`'s row when positions
/// also held the row's scope, under version 2 and this home's key.
fn scoped_token(cursor: &Cursor, scope: ScopeKey) -> Cursor {
    let bytes = cursor.as_bytes();
    let tag = 32;
    let entity = bytes.len() - tag - EntityId::WIRE_BYTES;
    let mut payload = vec![2];
    payload.extend_from_slice(&bytes[1..entity]);
    payload.extend_from_slice(&scope.get().to_le_bytes());
    payload.extend_from_slice(&bytes[entity..bytes.len() - tag]);
    let tag = derive(Domain::Cursor, &[b"tag", &[7; 32], &payload]);
    payload.extend_from_slice(&tag);
    Cursor::from_bytes(payload)
}

/// A position that ordered by scope names no place in entity order, so
/// resuming from it would skip or repeat rows: it is refused, authentic
/// as it is, and the caller starts again from the first page.
#[test]
fn an_authentic_cursor_of_the_scoped_order_is_refused() {
    let world = world();
    let rows = world.tied(5, SEEN[0]);
    let expected: Vec<_> = rows.iter().map(|row| row.id()).collect();
    let reader = &world.reader;
    for kind in KINDS {
        let page = kind.after(reader, None).unwrap();
        let cursor = page.next().unwrap();
        // Start from a v3 position. Splicing a scope into an old cursor
        // would create two scopes and even the old decoder would refuse it.
        let bytes = cursor.as_bytes();
        assert_eq!(bytes[0], 3);
        let (payload, tag) = bytes.split_at(bytes.len() - 32);
        assert_eq!(derive(Domain::Cursor, &[b"tag", &[7; 32], payload]), tag);
        let old = scoped_token(cursor, SEEN[0]);
        let refusal = kind.after(reader, Some(&old)).err().unwrap();
        assert!(
            matches!(refusal, ref __e if __e.cursor_refusal() == Some(CursorRefusal::Malformed))
        );
        assert_eq!(refusal.spec().code, "HOST_CURSOR");

        let first = kind.after(reader, None).unwrap();
        assert_eq!(first.next(), Some(cursor));
        let last = kind.after(reader, first.next()).unwrap();
        assert!(last.next().is_none());
        let seen: Vec<_> = first
            .rows()
            .iter()
            .chain(last.rows())
            .map(|row| row.entity())
            .collect();
        assert_eq!(seen, expected, "{kind:?}");
    }
}

/// Deleting or moving away the row a cursor follows leaves its position,
/// so the next page still starts right after it.
#[test]
fn a_cursor_outlives_the_row_it_follows() {
    let world = world();
    let rows = world.tied(7, SEEN[0]);
    let limit = super::LIMIT;
    let first = Kind::Lowest.after(&world.reader, None).unwrap();
    let after = first.next().unwrap();
    let expected: Vec<EntityId> = (rows[limit..].iter().take(limit))
        .map(|row| row.id())
        .collect();
    let next = || -> Vec<EntityId> {
        let page = Kind::Lowest.after(&world.reader, Some(after)).unwrap();
        page.rows().iter().map(|row| row.entity()).collect()
    };
    world.place(rows[limit - 1], super::HIDDEN);
    assert_eq!(next(), expected);
    world
        .run(vec![MoveOp::Delete {
            row: rows[limit - 1],
        }])
        .unwrap();
    assert_eq!(next(), expected);
    world
        .run(vec![MoveOp::SetRank {
            row: rows[0],
            rank: 9,
        }])
        .unwrap();
    assert_eq!(next(), expected);
}
