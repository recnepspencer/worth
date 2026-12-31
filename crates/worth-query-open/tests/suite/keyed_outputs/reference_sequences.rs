//! A slow model retains the holder until a successful removal. Failed
//! edits and cold opens must leave the entire opening graph intact.
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::stock_ledger::world::*;
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_open::RamDisk;
use worth_query_ops::OpsReadExt;
#[test]
fn all_prefixes_preserve_the_requested_life() {
    for seed in 0u64..64 {
        let disk = RamDisk::new();
        let mut home = open(&disk, config(), &Default::default());
        let who = principal(&home, "clerk", OWNER);
        let mut s = home.session(who).unwrap();
        let ((book, mut receipt), _) = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                let book = d.insert(Book { year: 2026 })?;
                Ok((
                    book,
                    d.insert(ReceiptRow {
                        book,
                        number: 1,
                        active: true,
                    })?,
                ))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut state = seed;
        let mut holder = Some(
            s.pin().unwrap().query(Lots).unwrap().rows()[0]
                .id()
                .unwrap(),
        );
        let mut retired = None;
        let mut issue = None;
        let mut bound = true;
        for step in 0..96 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let head = s.pin().unwrap().commit();
            match state >> 61 {
                0 if step % 8 == 0 => {
                    drop((s, home));
                    home = open(&disk, config(), &Default::default());
                    s = home.session(who).unwrap();
                    assert_eq!(s.pin().unwrap().commit(), head);
                }
                1 | 2 if issue.is_none() && holder.is_some() => {
                    bound = state & 1 == 0;
                    issue = Some(
                        s.act(Run::fresh(who, Edit {}), |d, _| {
                            d.insert(Issue {
                                book,
                                number: 1,
                                count: 1,
                                bound,
                            })
                        })
                        .and_then(Acted::executed)
                        .unwrap()
                        .0,
                    );
                }
                3 if let Some(id) = issue => {
                    s.act(Run::fresh(who, Edit {}), |d, _| d.delete(id))
                        .unwrap();
                    issue = None;
                }
                4 | 5 => {
                    let result = s.act(Run::fresh(who, Edit {}), |d, _| {
                        d.set(receipt, ReceiptRow::ACTIVE, holder.is_none())
                    });
                    if issue.is_some() {
                        assert!(
                            matches!(result, Err(ref __e) if __e.code() == "REL_BROKEN_REFERENCE")
                        );
                        assert_eq!(s.pin().unwrap().commit(), head);
                    } else {
                        result.unwrap();
                        holder = if holder.is_some() {
                            retired = holder;
                            None
                        } else {
                            Some(
                                s.pin().unwrap().query(Lots).unwrap().rows()[0]
                                    .id()
                                    .unwrap(),
                            )
                        };
                    }
                }
                6 if holder.is_some() && step % 3 == 0 => {
                    receipt = s
                        .act(Run::fresh(who, Edit {}), |d, _| {
                            d.set(receipt, ReceiptRow::ACTIVE, false)?;
                            d.insert(ReceiptRow {
                                book,
                                number: 1,
                                active: true,
                            })
                        })
                        .and_then(Acted::executed)
                        .unwrap()
                        .0;
                }
                7 if let Some(id) = issue => {
                    bound = !bound;
                    s.act(Run::fresh(who, Edit {}), |d, _| {
                        d.set(id, Issue::BOUND, bound)
                    })
                    .unwrap();
                }
                0 if step % 5 == 0
                    && let Some(id) = issue =>
                {
                    let gesture = s.begin_gesture().unwrap();
                    gesture
                        .act(Run::fresh(who, Edit {}), |d, _| d.delete(id))
                        .unwrap();
                    gesture.cancel().unwrap();
                    assert_eq!(s.pin().unwrap().commit(), head);
                }
                _ => {}
            }
            if holder.is_some() {
                assert_ne!(holder, retired, "seed {seed} step {step}");
            }
            let pin = s.pin().unwrap();
            let lots = pin.query(Lots).unwrap();
            assert_eq!(
                lots.rows()
                    .iter()
                    .map(|r| r.id().unwrap())
                    .collect::<Vec<_>>(),
                holder.into_iter().collect::<Vec<_>>(),
                "seed {seed} step {step}"
            );
            let posts = pin.query(Postings).unwrap();
            assert_eq!(posts.rows().len(), usize::from(issue.is_some()));
            if let Some(p) = posts.rows().first() {
                let id = p.id().unwrap();
                let lot = holder.unwrap();
                assert_eq!(pin.row(id).unwrap().lot, bound.then_some(lot));
                assert_eq!(pin.edge::<Debit>(id, lot).unwrap(), bound);
                assert_eq!(pin.edge::<Reserved>(id, lot).unwrap(), !bound);
                assert_eq!(
                    pin.neighbors_in::<Debit>(lot, 2).unwrap().steps().len(),
                    usize::from(bound)
                );
                assert_eq!(
                    pin.neighbors_in::<Reserved>(lot, 2).unwrap().steps().len(),
                    usize::from(!bound)
                );
            }
        }
    }
}
