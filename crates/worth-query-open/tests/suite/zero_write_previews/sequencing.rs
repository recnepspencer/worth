//! Previews leave nothing for what follows them: each one judges the head
//! as committed, never another preview's rows, and commits run between
//! them take consecutive log positions, alone or concurrently.

use std::sync::Barrier;

use worth_query_decl::EntityRef;
use worth_query_host::{PreviewSnapshot, Session, SnapshotRead};

use super::super::fixture::{principal, EDITOR};
use super::{draw, preview, ram, DrawOp, Render, Sheet, Sheets, ALLOWANCE, KIND};

/// A sheet that fills what the allowance leaves after `committed` sheets
/// of one byte besides the base of ten: were any preview kept, the next
/// would be refused.
fn filling(committed: u32) -> u32 {
    u32::try_from(ALLOWANCE).unwrap() - 10 - committed
}

/// Previews one sheet filling the allowance and answers it, once
/// `inspect` checked the head shows it settled beside `committed` sheets.
fn previewed(
    session: &Session<Sheets>,
    committed: u32,
    inspect: impl FnOnce(&PreviewSnapshot<'_, Sheets>) -> usize,
) -> EntityRef<Sheet> {
    let size = filling(committed);
    preview(
        session,
        vec![DrawOp::Insert { kind: KIND, size }],
        |out, snapshot| {
            let filler = out.sheets[0];
            let rendered = snapshot.output::<Render>(filler)?.map(|bytes| bytes.len());
            assert_eq!(rendered, Some(usize::try_from(size).unwrap()));
            assert_eq!(inspect(snapshot), usize::try_from(committed).unwrap());
            Ok(filler)
        },
    )
    .unwrap()
}

#[test]
fn previews_between_commits_leave_no_rows_and_no_log_positions_behind() {
    let home = ram();
    let session = home.session(principal(&home, "drafter", EDITOR)).unwrap();
    let (_, mut lsn) = draw(
        &session,
        vec![DrawOp::Insert {
            kind: KIND,
            size: 10,
        }],
    )
    .unwrap();
    let (mut committed, mut fillers) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        for _ in 0..2 {
            let shown = |snapshot: &PreviewSnapshot<'_, Sheets>| {
                let exists = |sheet| snapshot.exists(sheet).unwrap();
                assert!(!fillers.iter().copied().any(exists));
                committed
                    .iter()
                    .copied()
                    .filter(|sheet| exists(*sheet))
                    .count()
            };
            let count = u32::try_from(committed.len()).unwrap();
            let filler = previewed(&session, count, shown);
            fillers.push(filler);
        }
        let (out, next) = draw(
            &session,
            vec![DrawOp::Insert {
                kind: KIND,
                size: 1,
            }],
        )
        .unwrap();
        assert_eq!(next, lsn + 1);
        lsn = next;
        committed.push(out.sheets[0]);
    }
    let pin = session.pin().unwrap();
    for filler in fillers {
        assert!(!pin.exists(filler).unwrap());
    }
}

#[test]
fn concurrent_previews_never_see_each_other_nor_delay_commit_positions() {
    let home = ram();
    let session = home.session(principal(&home, "drafter", EDITOR)).unwrap();
    let (_, first) = draw(
        &session,
        vec![DrawOp::Insert {
            kind: KIND,
            size: 10,
        }],
    )
    .unwrap();
    let session = &session;
    let start = &Barrier::new(5);
    let (fillers, positions) = std::thread::scope(|threads| {
        let previewing: Vec<_> = (0..4)
            .map(|_| {
                threads.spawn(move || {
                    start.wait();
                    (0..5)
                        .map(|_| previewed(session, 0, |_| 0))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        start.wait();
        let positions: Vec<u64> = (0..5)
            .map(|_| {
                draw(
                    session,
                    vec![DrawOp::Insert {
                        kind: KIND,
                        size: 0,
                    }],
                )
                .unwrap()
                .1
            })
            .collect();
        let fillers: Vec<_> = previewing
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect();
        (fillers, positions)
    });
    let expected: Vec<u64> = (1..=5).map(|step| first + step).collect();
    assert_eq!(positions, expected);
    let pin = session.pin().unwrap();
    for filler in fillers {
        assert!(!pin.exists(filler).unwrap());
    }
}
