//! Read-set currency, conditional arms and affected outputs of a recompute.
use worth_merge::{
    reconcile_active_arm, retire_inactive_arm_projection, select_affected_outputs,
    verify_causal_read_set_currency,
};

#[test]
fn a_read_set_is_current_only_when_every_image_is_unchanged() {
    let images = [None, Some(vec![]), Some(vec![1]), Some(vec![1, 2])];
    let mut sets = vec![vec![]];
    for image in &images {
        sets.push(vec![image.clone()]);
        for next in &images {
            sets.push(vec![image.clone(), next.clone()]);
        }
    }
    for original in &sets {
        for merged in &sets {
            let current = verify_causal_read_set_currency(original, merged);
            assert_eq!(current, original == merged);
        }
    }
}

#[test]
fn a_conditional_node_keeps_only_the_selected_arm_projection() {
    let arms = [None, Some(0), Some(1)];
    let projections: [&[(u64, u64)]; 4] =
        [&[], &[(0, 3)], &[(1, 4)], &[(1, 4), (0, 3), (1, 5), (1, 4)]];
    for previous in arms {
        for condition in arms {
            for rows in projections {
                let (selected, retired) = reconcile_active_arm(previous, condition);
                let kept = retire_inactive_arm_projection(rows, selected);
                assert_eq!(selected, condition);
                assert_eq!(retired, previous.filter(|arm| Some(*arm) != condition));
                let expected: Vec<_> = rows
                    .iter()
                    .copied()
                    .filter(|row| Some(row.0) == condition)
                    .collect();
                assert_eq!(kept, expected);
            }
        }
    }
}

#[test]
fn affected_outputs_are_the_changes_and_everything_downstream_of_them() {
    for graph in 0..64u32 {
        let mut bit = 0;
        let parents: Vec<Vec<usize>> = (0..4)
            .map(|node| {
                (0..node)
                    .filter(|_| {
                        let connected = graph & (1 << bit) != 0;
                        bit += 1;
                        connected
                    })
                    .collect()
            })
            .collect();
        for edits in 0..16u32 {
            let changed: Vec<bool> = (0..4).map(|node| edits & (1 << node) != 0).collect();
            let mut expected = changed.clone();
            for node in 0..4 {
                expected[node] |= parents[node].iter().any(|&parent| expected[parent]);
            }
            assert_eq!(select_affected_outputs(&changed, &parents), Some(expected));
        }
    }
    for (changed, parents) in [
        (vec![], vec![vec![]]),
        (vec![true], vec![vec![0]]),
        (vec![false, true], vec![vec![1], vec![]]),
    ] {
        assert_eq!(
            select_affected_outputs(&changed, &parents),
            None,
            "unordered roster"
        );
    }
}
