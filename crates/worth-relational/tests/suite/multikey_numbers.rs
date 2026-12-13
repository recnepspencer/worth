//! Queries sort by entity, hiding document numbers. Exercise the production
//! edit planner against real trees to observe both directions and NEXT.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_ptree::{Count, HeapNodeStore, PTree, Postings};
use worth_relational::Error;

const NODE: worth_id::TableId = worth_id::TableId::new(1);

#[path = "../../src/indexes/multikey/edits.rs"]
mod edits;

#[test]
fn a_released_number_stays_spent_within_the_batch_and_after_flush() {
    let a = EntityId::new(NODE, 1, 0);
    let b = EntityId::new(NODE, 2, 0);
    let keys = |terms: &[u8]| {
        terms
            .iter()
            .map(|term| vec![*term])
            .collect::<BTreeSet<_>>()
    };
    let mut numbers: PTree<_, _, Count> = PTree::new(HeapNodeStore);
    let mut entities: PTree<_, _, Count> = PTree::new(HeapNodeStore);
    let mut postings = Postings::new(HeapNodeStore);
    let changes = [
        vec![(a, keys(&[]), keys(&[1]))],
        vec![
            (a, keys(&[1]), keys(&[])),
            (b, keys(&[]), keys(&[2])),
            (b, keys(&[2]), keys(&[])),
            (a, keys(&[]), keys(&[3])),
            (a, keys(&[3]), keys(&[4])),
            (a, keys(&[4]), keys(&[3, 4])),
            (a, keys(&[3, 4]), keys(&[3, 4])),
        ],
        vec![(b, keys(&[]), keys(&[2]))],
    ];
    for (at, batch) in changes.into_iter().enumerate() {
        let edits = edits::plan(batch, |id| {
            Ok(numbers.get(&id).unwrap().as_deref().copied())
        })
        .unwrap();
        numbers = numbers.edit_batch(edits.numbers).unwrap().flush().unwrap();
        entities = entities
            .edit_batch(edits.entities)
            .unwrap()
            .flush()
            .unwrap();
        postings = postings
            .edit_batch(edits.postings)
            .unwrap()
            .flush()
            .unwrap();
        let next = [1, 3, 4][at];
        assert_eq!(numbers.get(&edits::NEXT).unwrap().as_deref(), Some(&next));
        if at == 1 {
            assert_eq!(
                numbers.iter().flatten().collect::<Vec<_>>(),
                [(a, 2), (edits::NEXT, 3)]
            );
            assert_eq!(entities.iter().flatten().collect::<Vec<_>>(), [(2, a)]);
            assert_eq!(
                postings.tree().iter().flatten().collect::<Vec<_>>(),
                [((vec![3], 2), ()), ((vec![4], 2), ())]
            );
        }
    }
    assert_eq!(postings.documents(&vec![2]).unwrap(), [3]);
    assert_eq!(entities.get(&3).unwrap().as_deref(), Some(&b));
}
