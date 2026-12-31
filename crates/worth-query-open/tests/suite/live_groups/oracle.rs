//! Whatever runs of edits a grouped view follows, sparse or dense, its
//! buckets after each poll are the ones a fresh grouping of the rows reads:
//! moves, value edits of any sign, rows leaving and re-entering the filter,
//! deletions and insertions, alone or many in one commit. A sparse run
//! touches at most two buckets per changed row, and a run past a quarter
//! of the rows rebuilds.

use worth_query_host::{Acted, Frame, Run};
use worth_query_ops::OpsLiveGroupExt;

use super::{account_op, region_board, regions, run, world, ApplyOracleRound, World};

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

fn follows_random_edits(seed: u64) {
    let World { editor, viewer, .. } = world();
    let mut draws = Draws(seed);
    let mut rows = run(
        &editor,
        (0..40)
            .map(|at| account_op(None, &format!("a{at:02}"), REGIONS[at % 4], at as i64))
            .collect(),
    )
    .accounts;
    let mut board = region_board(&viewer);
    board.poll();
    assert_eq!(board.groups, regions(&viewer));
    let mut born = 0_u32;
    let (mut sparse, mut dense) = (0, 0);
    // A commit moving no row the query admits wakes nothing, so the next
    // evaluation reads its rows too.
    let mut unread = 0;
    for round in 0..40 {
        let edits = match round % 8 {
            7 => 16,
            _ => 1 + draws.below(3),
        };
        let ((next_seed, next_rows, next_born), _) = editor
            .act(Run::fresh(ApplyOracleRound {
                seed: draws.0,
                edits: edits as u32,
                rows: worth_query_decl::BoundedVec::new(rows).unwrap(),
                born,
            }))
            .and_then(Acted::executed)
            .unwrap();
        draws.0 = next_seed;
        rows = next_rows;
        born = next_born;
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
