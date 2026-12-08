use worth_store_physical_format::{BTreeNodeCellV1, BTreeNodeKind, BTREE_NODE_HEADER_BYTES};

/// Find the closest byte balance that fits two nonempty pages. Interior
/// splits promote the boundary cell, so its bytes belong to neither page.
pub(super) fn boundary(
    cells: &[BTreeNodeCellV1],
    page_bytes: usize,
    kind: BTreeNodeKind,
) -> Option<usize> {
    let capacity = page_bytes.checked_sub(BTREE_NODE_HEADER_BYTES)?;
    let interior = kind == BTreeNodeKind::Interior;
    let mut right: usize = cells.iter().map(BTreeNodeCellV1::encoded_len).sum();
    let mut left = 0;
    let mut best = None;
    for (index, cell) in cells.iter().enumerate() {
        let cell_bytes = cell.encoded_len();
        right -= cell_bytes;
        let right_page = if interior { right } else { right + cell_bytes };
        if left != 0 && right_page != 0 && left <= capacity && right_page <= capacity {
            let imbalance = left.abs_diff(right_page);
            if best.is_none_or(|(_, prior)| imbalance < prior || (imbalance == prior && interior)) {
                best = Some((index, imbalance));
            }
        }
        left += cell_bytes;
    }
    best.map(|(index, _)| index)
}
