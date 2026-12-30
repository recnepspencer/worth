//! The declared field decisions precede even the first tree access.
use worth_ptree::{Edit, Folded, PTree};
use worth_value::{encode_column, ExactSum, Reduced};

type Sum = ExactSum<u8>;

#[test]
fn hidden_members_change_neither_the_answer_nor_tree_access() {
    let source = include_str!(
        "../../../../proofs/lean/composition/reduced_disclosure/ReducedDisclosure.lean"
    );
    let expected: Vec<i128> = source
        .split_once("def undisclosed_vector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect();
    let mut observed = Vec::new();
    let hidden = encode_column(&Reduced::<Sum>::Undisclosed)
        .unwrap()
        .into_vec();
    for (owner, fields, amounts) in [
        (true, [true, false], &[][..]),
        (true, [true, false], &[7]),
        (true, [true, false], &[2, 4, 5]),
        (true, [true, false], &[99]),
        (false, [true, true], &[7]),
        (true, [false, true], &[7]),
        (true, [true, true], &[]),
        (true, [true, true], &[2, 4, 5]),
    ] {
        let tree = PTree::<usize, Sum, Folded<Sum>>::default()
            .edit_batch(
                amounts
                    .iter()
                    .enumerate()
                    .map(|(id, &x)| Edit::Put(id, Sum::of(x))),
            )
            .unwrap()
            .flush()
            .unwrap();
        let mut reads = 0;
        let answer = Reduced::read_if(owner, fields, || {
            reads += 1;
            tree.range_summary(..).map(|s| *s.value())
        })
        .unwrap();
        match answer {
            Reduced::Undisclosed => {
                assert_eq!(encode_column(&answer).unwrap().as_bytes(), hidden);
                observed.extend([0, reads, 0]);
            }
            Reduced::Complete(sum) => observed.extend([1, reads, sum.total().unwrap().1]),
        }
    }
    assert_eq!(observed, expected);
}
