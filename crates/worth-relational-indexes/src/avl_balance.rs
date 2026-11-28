//! Balance classification shared by staged forward edits and inverse release.

pub(crate) fn heavy_child(left: u8, right: u8) -> Option<usize> {
    (left.abs_diff(right) > 1).then_some(usize::from(right > left))
}
