//! Adopt one selected carrier, retaining a proven complete appended column.
use super::{fanout::branch_index, node::ColumnPath, SharedColumn, StoredValue, PAGE_LEN};

impl<T: StoredValue> SharedColumn<T> {
    pub fn copy_value_from(&mut self, index: usize, source: &Self, source_index: usize) -> u64 {
        if index == source_index && index < self.len && self.same_storage(source) {
            return 0;
        }
        let value = source
            .get_shared(source_index)
            .expect("selected source carrier");
        if index == self.len && source_index == index && self.adopt_appended_column(source) {
            return 0;
        }
        if self
            .get_shared(index)
            .is_some_and(|current| current.same_storage(value))
        {
            return 0;
        }
        let value = value.clone();
        if index == self.len {
            self.push_shared(value)
        } else {
            assert!(index < self.len, "column index out of bounds");
            self.set_shared(index, value)
        }
    }

    /// An appended column already paid to detach the selected page. Retain it
    /// only when all preceding slots carry their original exact storage.
    fn adopt_appended_column(&mut self, source: &Self) -> bool {
        if source.len.checked_sub(1) != Some(self.len) {
            return false;
        }
        let same_default = match (&self.default, &source.default) {
            (None, None) => true,
            (Some(current), Some(other)) => current.same_storage(other),
            _ => false,
        };
        let height = source.height;
        if !same_default
            || !prefix_unchanged(
                ColumnPath::root(self, height),
                ColumnPath::root(source, height),
                height,
                self.len,
            )
        {
            return false;
        }
        self.root = source.root.clone();
        self.height = height;
        self.len = source.len;
        true
    }
}

/// Whole siblings to the left keep their exact storage owners. Only the last
/// page needs individual comparisons, and its unused suffix is irrelevant.
fn prefix_unchanged<T: StoredValue>(
    previous: ColumnPath<'_, T>,
    appended: ColumnPath<'_, T>,
    height: usize,
    end: usize,
) -> bool {
    if previous.same_subtree(&appended) {
        return true;
    }
    if height == 0 {
        let previous = previous.node(0);
        let appended = appended.node(0);
        return (0..end % PAGE_LEN).all(|index| {
            let previous = previous.and_then(|node| node.get(index, 0));
            let appended = appended.and_then(|node| node.get(index, 0));
            match (previous, appended) {
                (Some(previous), Some(appended)) => previous.same_storage(appended),
                (None, None) => true,
                _ => false,
            }
        });
    }
    let direction = branch_index(end, height);
    (0..direction).all(|child| {
        previous
            .child(height, child)
            .same_subtree(&appended.child(height, child))
    }) && prefix_unchanged(
        previous.child(height, direction),
        appended.child(height, direction),
        height - 1,
        end,
    )
}
