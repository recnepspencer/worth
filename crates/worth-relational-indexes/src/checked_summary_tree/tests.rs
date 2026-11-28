use super::*;
use std::cell::Cell;
use worth_foundational::facade::{CanonicalBigInt, CanonicalRational};

#[derive(Debug, PartialEq, Eq)]
enum Denial {
    Incomplete,
    Mismatch,
    Work,
}

struct Cut {
    changed: Option<[bool; 3]>,
    remaining: Cell<u64>,
}

impl CheckedSummarySourceTree for Cut {
    type Error = Denial;

    fn root(&self) -> Option<usize> {
        Some(0)
    }

    fn parent(&self, node: usize) -> Result<Option<usize>, Denial> {
        Ok((node != 0).then_some(0))
    }

    fn children(&self, node: usize) -> Result<[Option<usize>; 2], Denial> {
        Ok(if node == 0 {
            [Some(1), Some(2)]
        } else {
            [None; 2]
        })
    }

    fn includes(&self, node: usize) -> Result<bool, Denial> {
        Ok(self.changed.is_none_or(|changed| changed[node]))
    }

    fn checkpoint(&self, work: u64) -> Result<(), Denial> {
        let remaining = self.remaining.get().checked_sub(work).ok_or(Denial::Work)?;
        self.remaining.set(remaining);
        Ok(())
    }

    fn incomplete_traversal(&self) -> Denial {
        Denial::Incomplete
    }

    fn summary_mismatch(&self) -> Denial {
        Denial::Mismatch
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RationalBox {
    lower: CanonicalRational,
    upper: CanonicalRational,
}

fn endpoint(numerator: &str) -> CanonicalRational {
    CanonicalRational::new(
        CanonicalBigInt::new(numerator),
        CanonicalBigInt::new("9007199254740991"),
    )
    .unwrap()
}

fn bounds(lower: &str, upper: &str) -> RationalBox {
    RationalBox {
        lower: endpoint(lower),
        upper: endpoint(upper),
    }
}

fn qualify(
    cut: &Cut,
    nodes: &[RationalBox; 3],
    left: &RationalBox,
    right: &RationalBox,
) -> (Result<(), Denial>, Vec<usize>) {
    let mut visited = Vec::new();
    let result = verify_checked_summaries(cut, |node| {
        visited.push(node);
        // For these disjoint intervals with a common positive denominator, the
        // extreme endpoints come from the outer sides of the two children.
        let expected = match node {
            1 => left.clone(),
            2 => right.clone(),
            _ => RationalBox {
                lower: nodes[1].lower.clone(),
                upper: nodes[2].upper.clone(),
            },
        };
        Ok((expected, &nodes[node]))
    });
    (result, visited)
}

#[test]
fn heap_owned_exact_rational_summaries_reject_a_stale_ancestor_after_a_leaf_edit() {
    let left = bounds("9007199254740992", "9007199254740993");
    let right = bounds("9007199254740994", "9007199254740995");
    let mut nodes = [
        bounds("9007199254740992", "9007199254740995"),
        left.clone(),
        right.clone(),
    ];
    let full = Cut {
        changed: None,
        remaining: Cell::new(16),
    };
    assert_eq!(
        qualify(&full, &nodes, &left, &right),
        (Ok(()), vec![1, 2, 0])
    );

    let edited = bounds("9007199254740991", "9007199254740993");
    nodes[1] = edited.clone();
    let cut = Cut {
        changed: Some([true, true, false]),
        remaining: Cell::new(16),
    };
    assert_eq!(
        qualify(&cut, &nodes, &edited, &right),
        (Err(Denial::Mismatch), vec![1, 0])
    );
    nodes[0].lower = edited.lower.clone();
    assert_eq!(qualify(&cut, &nodes, &edited, &right), (Ok(()), vec![1, 0]));

    cut.remaining.set(1);
    assert_eq!(
        qualify(&cut, &nodes, &edited, &right),
        (Err(Denial::Work), vec![])
    );
}
