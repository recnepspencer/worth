//! A read grant that lapses between an attempt's opening and its seal never
//! lets that attempt publish what it decided under the grant. Whatever the
//! writer consulted — the branch right and table behind a query, or the
//! visibility of an edge's endpoint — the attempt runs again under the
//! authority that stands at its seal, even though the write itself needs
//! only a right that never lapsed.

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, Error, Grant, GrantTarget, Home, ManualClock, RamDisk, RamMedia, Rights, Run, Session,
    Timestamp,
};

use super::fixture::{
    clock, config_at, open_on, part, principal, Attached, Cad, Edit, Part, PartsAtX,
    EDITED_ELSEWHERE, EDITOR, VIEWER,
};

/// The instant the reader's grant on the other scope lapses.
const LAPSES: i64 = 5_000_000;

/// A home with a part at `x = 1` in the shared scope and one in another
/// scope, and a reader who may write the shared scope and may read the
/// other one only until [`LAPSES`].
fn lapsing_reader() -> (Arc<ManualClock>, Home<Cad>, Session<Cad>, EntityRef<Part>) {
    let clock = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let (author, reader) = (
        principal(&home, "author", EDITOR),
        principal(&home, "reader", EDITOR),
    );
    let governance = home.governance();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    let grants = [
        Grant::allow(
            governance.grant_id(b"author"),
            author,
            Rights::of(EDITOR),
            elsewhere,
        ),
        Grant::allow(
            governance.grant_id(b"reader"),
            reader,
            Rights::of(VIEWER),
            elsewhere,
        )
        .expiring_at(Timestamp::from_unix_micros(LAPSES)),
    ];
    for grant in &grants {
        governance.grant(grant).unwrap();
    }
    let (nut, _) = home
        .session(author)
        .unwrap()
        .act::<Edit, _>(Run::Fresh, author, None, |w| {
            w.insert(part("bolt", 1, 1))?;
            w.in_scope(EDITED_ELSEWHERE[0]).insert(part("nut", 1, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = home.session(reader).unwrap();
    (clock, home, reader, nut)
}

#[test]
fn a_query_answered_under_a_lapsing_grant_reruns_at_seal_under_the_lapsed_one() {
    let (clock, _home, reader, _) = lapsing_reader();
    let mut found = Vec::new();
    let (_, committed) = reader
        .act::<Edit, _>(Run::Fresh, reader.principal(), None, |w| {
            found.push(w.query(PartsAtX { x: 1 })?.rows().len());
            if found.len() == 1 {
                clock.advance(Duration::from_secs(10)).unwrap();
            }
            w.insert(part("mark", 99, 0)).map(drop)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        (found, committed.attempts()),
        (vec![2, 1], 2),
        "the attempt that saw the lapsed row published"
    );
}

#[test]
fn an_edge_to_a_row_seen_under_a_lapsing_grant_is_refused_at_seal() {
    let (clock, _home, reader, nut) = lapsing_reader();
    let mut attempts = 0;
    let refused = reader
        .act::<Edit, _>(Run::Fresh, reader.principal(), None, |w| {
            attempts += 1;
            let mark = w.insert(part("mark", 99, 0))?;
            w.relate::<Attached>(mark, nut)?;
            clock.advance(Duration::from_secs(10)).unwrap();
            Ok(())
        })
        .and_then(Acted::executed);
    assert!(
        matches!(refused, Err(Error::NotFound(id)) if id == nut.id()),
        "{refused:?}"
    );
    assert_eq!(attempts, 2, "the lapse reran the attempt");
}
