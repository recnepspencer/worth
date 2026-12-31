//! Whatever runs of edits a grouped view follows, sparse or dense, its
//! buckets after each poll are the ones a fresh grouping of the rows reads:
//! moves, value edits of any sign, rows leaving and re-entering the filter,
//! deletions and insertions, alone or many in one commit. A sparse run
//! touches at most two buckets per changed row, and a run past a quarter
//! of the rows rebuilds.

use worth_query_decl::EntityRef;
use worth_query_host::Frame;
use worth_query_ops::OpsLiveGroupExt;

use super::{commit, key, region_board, regions, world, Account, World};

const REGIONS: [&str; 4] = ["us", "eu", "apac", "latam"];

/// A deterministic run of numbers from `seed`.
struct Draws(u64);

impl Draws {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

/// One random edit of `rows`, which it may shrink or grow.
fn edit(
    w: &mut worth_query_host::Draft<'_, super::Desk, super::Edit>,
    draws: &mut Draws,
    rows: &mut Vec<EntityRef<Account>>,
    born: &mut usize,
) -> Result<(), worth_query_host::Error> {
    let at = draws.below(rows.len());
    match draws.below(5) {
        0 => w.set(rows[at], Account::REGION, key(REGIONS[draws.below(4)])),
        1 => w.set(rows[at], Account::BALANCE, draws.below(21) as i64 - 10),
        2 => w.set(rows[at], Account::OPEN, draws.below(2) as i64),
        3 if rows.len() > 8 => {
            let gone = rows.swap_remove(at);
            w.delete(gone).map(drop)
        }
        _ => {
            *born += 1;
            let region = REGIONS[draws.below(4)];
            let row = w.insert(super::account(&format!("n{born}"), region, *born as i64))?;
            rows.push(row);
            Ok(())
        }
    }
}

fn follows_random_edits(seed: u64) {
    let World { editor, viewer, .. } = world();
    let mut draws = Draws(seed);
    let mut rows = commit(&editor, |w| {
        (0..40)
            .map(|at| {
                w.insert(super::account(
                    &format!("a{at:02}"),
                    REGIONS[at % 4],
                    at as i64,
                ))
            })
            .collect::<Result<Vec<_>, _>>()
    });
    let mut board = region_board(&viewer);
    board.poll();
    assert_eq!(board.groups, regions(&viewer));
    let mut born = 0;
    let (mut sparse, mut dense) = (0, 0);
    // A commit moving no row the query admits wakes nothing, so the next
    // evaluation reads its rows too.
    let mut unread = 0;
    for round in 0..40 {
        let edits = match round % 8 {
            7 => 16,
            _ => 1 + draws.below(3),
        };
        commit(&editor, |w| {
            (0..edits).try_for_each(|_| edit(w, &mut draws, &mut rows, &mut born))
        });
        unread += edits as u64;
        let evaluations = board.live.stats().evaluations;
        let frame = board.poll();
        assert_eq!(board.groups, regions(&viewer), "seed {seed} round {round}");
        let stats = board.live.stats();
        if stats.evaluations == evaluations {
            assert_eq!(frame, Frame::Quiet, "a commit changing nothing it reads");
            continue;
        }
        let edits = std::mem::take(&mut unread);
        if stats.used_bulk_rebuild {
            dense += 1;
            continue;
        }
        sparse += 1;
        assert!(stats.last_rows_touched <= edits);
        assert!(stats.last_buckets_touched <= 2 * stats.last_rows_touched);
        if stats.last_buckets_touched == 0 {
            assert_eq!(frame, Frame::Quiet, "no bucket moved, nothing told");
        }
    }
    assert!(sparse > 20 && dense >= 3, "{sparse} sparse, {dense} dense");
}

#[test]
fn random_edits_keep_every_bucket_as_a_fresh_grouping_reads_it() {
    for seed in [0x9e37_79b9, 0x5851_f42d, 0x2545_f491] {
        follows_random_edits(seed);
    }
}
