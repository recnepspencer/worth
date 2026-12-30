//! Children on other workers stay their reader's own: they disclose what
//! the reader may see, share nothing across principals, and are fenced by
//! the same release as the parent.
use worth_query_host::{Error, GrantTarget, Home, Reading, ScopeKey, Session};

use super::program::{
    assembly, edit, height, region, report, request, solid, workers, Areas, Assembly, Board, By,
    Contact, Measure, Report, Solid,
};
use crate::suite::fixture::{grant, principal, EDITOR, SCOPE, VIEWER};

const PRIVATE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn observe(s: &Session<Assembly>, board: &Board) -> (u64, [u64; 10], u64) {
    let mut parents = 0;
    let answer = request(s, |ctx| {
        Ok(ctx.produce::<Report>(report(), |c, _| {
            parents += 1;
            Ok(board.fan(c, By::Batch(ctx.work()))?)
        })?)
    })
    .unwrap();
    (parents, board.runs(), answer)
}

fn private_editor(home: &Home<Assembly>, s: &Session<Assembly>) {
    let who = s.principal();
    grant(home, ("private", who), EDITOR, GrantTarget::Scope(PRIVATE));
}

#[test]
fn hidden_rows_and_edges_change_no_answer_and_rerun_no_child() {
    let world = |hidden: bool| {
        let (home, editor) = assembly(workers(4));
        private_editor(&home, &editor);
        let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
        let board = Board::new(&editor);
        let mut seen = vec![observe(&reader, &board)];
        // Every range and predicate the children read gains a hidden match.
        let secret = edit(&editor, |d| {
            if !hidden {
                d.insert(solid(50., 9))?;
                return Ok(None);
            }
            let secret = d.in_scope(PRIVATE).insert(solid(0., 1))?;
            for owner in [1, 2, 3] {
                d.relate::<Contact>(board.ids[owner], secret)?;
                d.relate::<Contact>(secret, board.ids[owner])?;
            }
            Ok(Some(secret))
        });
        seen.push(observe(&reader, &board));
        // The same children computed afresh with the hidden rows present.
        let fresh = home.session(principal(&home, "fresh", EDITOR)).unwrap();
        seen.push(observe(&fresh, &board));
        edit(&editor, |d| match secret {
            Some(secret) => d.set(secret, Solid::HEIGHT, 2),
            None => d.insert(solid(50., 9)).map(drop),
        });
        seen.push(observe(&reader, &board));
        seen
    };
    let public = world(false);
    assert_eq!(public[1].0, 0, "warm");
    assert_eq!(world(true), public);
}

#[test]
fn two_principals_never_answer_from_each_others_children() {
    let (home, editor) = assembly(workers(4));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let board = Board::new(&editor);
    let (parents, runs, full) = observe(&editor, &board);
    assert_eq!((parents, runs), (1, [1; 10]));
    // The viewer may not see the probed box, and runs every child itself.
    let (parents, runs, withheld) = observe(&viewer, &board);
    assert_eq!((parents, runs), (1, [1; 10]));
    assert_ne!(withheld, full);
    let boxes = |s: &Session<Assembly>| s.pin().unwrap().probe::<Areas>(&region()).unwrap().len();
    assert_eq!((boxes(&editor), boxes(&viewer)), (1, 0));
    assert_eq!(observe(&editor, &board), (0, [0; 10], full));
    assert_eq!(observe(&viewer, &board), (0, [0; 10], withheld));
}

#[test]
fn a_right_revoked_during_a_batch_releases_none_of_it() {
    let (home, editor) = assembly(workers(4));
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    let board = Board::new(&editor);
    let rows = [0, 8, 9].map(|at| (board.ids[at], [board.ids[at].id()]));
    let withdrawn = request(&reader, |ctx| {
        Ok(ctx.produce::<Report>(report(), |c, _| {
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &rows,
                |(_, rows)| Reading::for_rows(b"solid", rows),
                |c, _, (id, _)| {
                    let height = height(c, *id)?;
                    if *id == rows[1].0 {
                        let g = home.governance();
                        g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))?;
                    }
                    Ok(height)
                },
            )?;
            Ok(answers.iter().sum())
        })?)
    });
    assert!(
        matches!(withdrawn, Err(Error::ReleaseUnavailable)),
        "{withdrawn:?}"
    );
    let gone = request(&reader, |ctx| {
        Ok(
            ctx.produce::<Report>(Reading::for_rows(b"after", &[]), |c, _| {
                let seen = c.produce_ordered::<Measure, _>(
                    ctx.work(),
                    &rows,
                    |(_, rows)| Reading::for_rows(b"solid", rows),
                    |c, _, (id, _)| Ok(u64::from(c.exists(*id)?)),
                )?;
                Ok(seen.iter().sum())
            })?,
        )
    });
    assert_eq!(gone.unwrap(), 0, "no child kept what the reader lost");
}
