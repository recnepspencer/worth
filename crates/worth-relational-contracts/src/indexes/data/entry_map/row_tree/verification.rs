//! Validate production tree shapes and actual seek paths against the bound.
use super::*;
use serde_json::{json, Value};

fn shape(tree: &RowTree<u32>) -> (usize, u8, Value) {
    let Some(node) = tree.0.as_deref() else {
        return (0, 0, Value::Null);
    };
    let (left_size, left_height, left) = shape(&node.left);
    let (right_size, right_height, right) = shape(&node.right);
    assert!(left_height.abs_diff(right_height) <= 1);
    let size = 1 + left_size + right_size;
    let height = 1 + left_height.max(right_height);
    assert_eq!((node.len, node.height), (size, height));
    (size, height, json!([left, right]))
}

#[test]
fn rank_edits_preserve_snapshots_and_bound_seek_visits() {
    let mut tree = RowTree::default();
    let mut expected = Vec::new();
    for key in (0..2048).map(|index| (index * 8191) % 2053) {
        let rank = expected.binary_search(&key).unwrap_err();
        tree.insert(rank, Arc::new(key));
        expected.insert(rank, key);
    }
    let original = tree.clone();
    let original_rows = expected.clone();
    for rank in (0..expected.len()).step_by(3).rev() {
        assert_eq!(*tree.remove(rank), expected.remove(rank));
    }
    assert!(original.iter().copied().eq(original_rows));
    assert!(tree.iter().copied().eq(expected.iter().copied()));

    let (size, height, tree_shape) = shape(&tree);
    let mut samples = Vec::new();
    for sought in 0..=2053 {
        let mut orders = Vec::new();
        let found = tree
            .seek(|row| {
                let order = row.cmp(&sought);
                orders.push(match order {
                    Ordering::Less => "lt",
                    Ordering::Equal => "eq",
                    Ordering::Greater => "gt",
                });
                Ok::<_, std::convert::Infallible>(order)
            })
            .unwrap();
        assert_eq!(
            found.map(|(rank, row)| (rank, *row)),
            expected.binary_search(&sought).map(|rank| (rank, sought))
        );
        assert!(orders.len() <= usize::from(height));
        if sought % 64 == 0 {
            samples.push(orders);
        }
    }

    if let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let path = std::path::Path::new(&directory).join("derived_index_row_seeks.json");
        std::fs::write(
            path,
            json!({"tree": tree_shape, "height": height, "size": size, "seeks": samples})
                .to_string(),
        )
        .unwrap();
    }
}
