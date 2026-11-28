//! Verify provider-owned summaries in postorder over a checked topology.

/// A loan of the actual checked topology or its ancestor-closed affected cut.
pub trait CheckedSummarySourceTree {
    type Error;

    fn root(&self) -> Option<usize>;
    fn parent(&self, node: usize) -> Result<Option<usize>, Self::Error>;
    fn children(&self, node: usize) -> Result<[Option<usize>; 2], Self::Error>;
    fn includes(&self, node: usize) -> Result<bool, Self::Error>;
    fn checkpoint(&self, work: u64) -> Result<(), Self::Error>;
    fn incomplete_traversal(&self) -> Self::Error;
    fn summary_mismatch(&self) -> Self::Error;
}

/// Recompute and compare each visited summary after its children qualify.
/// A skipped subtree must already carry checked summaries. The callbacks
/// produce an owned expected value and borrow the retained value. This lane
/// admits heap-backed exact summaries and performs no implicit clones.
pub fn verify_checked_summaries<'summary, T, S>(
    tree: &T,
    mut summaries: impl FnMut(usize) -> Result<(S, &'summary S), T::Error>,
) -> Result<(), T::Error>
where
    T: CheckedSummarySourceTree,
    S: Eq + 'summary,
{
    postorder(tree, &mut |ordinal| {
        let (expected, actual) = summaries(ordinal)?;
        if actual == &expected {
            Ok(())
        } else {
            Err(tree.summary_mismatch())
        }
    })
}

fn postorder<T: CheckedSummarySourceTree>(
    tree: &T,
    check: &mut dyn FnMut(usize) -> Result<(), T::Error>,
) -> Result<(), T::Error> {
    let (mut previous, mut current) = (None, tree.root());
    while let Some(node) = current {
        tree.checkpoint(1)?;
        let parent = tree.parent(node)?;
        let [left, right] = tree.children(node)?;
        let next = if previous == parent {
            if !tree.includes(node)? {
                parent
            } else if let Some(child) = left.or(right) {
                Some(child)
            } else {
                check(node)?;
                parent
            }
        } else if previous == left && right.is_some() {
            right
        } else if previous == left || previous == right {
            check(node)?;
            parent
        } else {
            return Err(tree.incomplete_traversal());
        };
        previous = current;
        current = next;
    }
    tree.checkpoint(0)
}

#[cfg(test)]
mod tests;
