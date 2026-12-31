use super::{lexicon, QueryPlan, Word, WorthQuery, RANKS, TEXTS};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::PinnedSnapshotOpsExt;

#[derive(WorthQuery)]
#[worth(name = "lex.ranks", from = Word, public, require_index, select(rank))]
pub struct Ranks {
    #[worth(on = rank, cmp = "in")]
    pub ranks: Vec<i64>,
}

#[test]
fn membership_projects_each_matching_row_once_and_skips_other_keys() {
    let (_home, editor, _) = lexicon();
    let pin = editor.pin().unwrap();
    let page = pin
        .query(Ranks {
            ranks: vec![2, -3, 2],
        })
        .unwrap();
    let mut expected: Vec<_> = RANKS
        .iter()
        .cycle()
        .take(TEXTS.len())
        .chain(RANKS)
        .copied()
        .filter(|v| matches!(v, -3 | 2))
        .collect();
    let mut seen: Vec<_> = page
        .rows()
        .iter()
        .map(|row| row.value(Word::RANK).unwrap().present().unwrap())
        .collect();
    expected.sort();
    seen.sort();
    assert_eq!(seen, expected);
    assert_eq!(
        page.plan(),
        QueryPlan::Ordered {
            index: "lex.by_rank"
        }
    );
    let count = u64::try_from(expected.len()).unwrap();
    assert_eq!(pin.rows_projected(), count);
    assert_eq!(pin.aspects_read().unwrap(), count);
    assert!(pin
        .query(Ranks { ranks: vec![] })
        .unwrap()
        .rows()
        .is_empty());
    assert_eq!(pin.rows_projected(), count);
}
