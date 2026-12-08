//! Borrow changed values while pruning exact retained storage owners.
use super::fanout::{span, BRANCH_LEN};
use super::{node::ColumnPath, SharedColumn, PAGE_LEN};

impl<T: super::StoredValue> SharedColumn<T> {
    /// Compare a selected row's carrier without descending unrelated branches.
    pub(in crate::internal_port::storage) fn visit_changed_value(
        &self,
        row: Option<usize>,
        previous: &Self,
        prior_row: Option<usize>,
        visit: &mut impl FnMut(Option<&T::Value>, Option<&T::Value>),
    ) {
        let current = row.and_then(|row| self.get_shared(row));
        let old = prior_row.and_then(|row| previous.get_shared(row));
        let changed = match (current, old) {
            (None, None) => false,
            (Some(current), Some(old)) => !current.same_storage(old),
            _ => true,
        };
        if changed {
            visit(current.map(T::value), old.map(T::value));
        }
    }
    pub fn visit_changed_values(
        &self,
        previous: &Self,
        visit: &mut impl FnMut(usize, Option<&T::Value>, Option<&T::Value>),
    ) {
        let height = self.height.max(previous.height);
        let same_default = match (&self.default, &previous.default) {
            (None, None) => true,
            (Some(current), Some(previous)) => current.same_storage(previous),
            _ => false,
        };
        ValueDelta {
            current: self,
            previous,
            same_default,
        }
        .walk(
            ColumnPath::root(self, height),
            ColumnPath::root(previous, height),
            height,
            0,
            visit,
        );
    }
}

struct ValueDelta<'a, T: super::StoredValue> {
    current: &'a SharedColumn<T>,
    previous: &'a SharedColumn<T>,
    same_default: bool,
}

impl<T: super::StoredValue> ValueDelta<'_, T> {
    fn walk(
        &self,
        current_path: ColumnPath<'_, T>,
        previous_path: ColumnPath<'_, T>,
        height: usize,
        start: usize,
        visit: &mut impl FnMut(usize, Option<&T::Value>, Option<&T::Value>),
    ) {
        let current = self.current;
        let previous = self.previous;
        if start >= current.len.max(previous.len) {
            return;
        }
        let current_node = current_path.node(height);
        let previous_node = previous_path.node(height);
        // A virtual parent has no node of its own but may still carry an
        // actual subtree in child zero. Compare the path before pruning.
        if current_path.same_subtree(&previous_path)
            && self.same_default
            && current.len.min(start.saturating_add(span(height)))
                == previous.len.min(start.saturating_add(span(height)))
        {
            return;
        }
        if height == 0 {
            for index in start..(start + PAGE_LEN).min(current.len.max(previous.len)) {
                let new = current.value_in_page(current_node, index);
                let old = previous.value_in_page(previous_node, index);
                if match (new, old) {
                    (None, None) => false,
                    (Some(a), Some(b)) => !a.same_storage(b),
                    _ => true,
                } {
                    visit(
                        index,
                        new.map(super::StoredValue::value),
                        old.map(super::StoredValue::value),
                    );
                }
            }
        } else {
            let end = current.len.max(previous.len);
            let child_span = span(height - 1);
            for direction in 0..BRANCH_LEN {
                let child_start = start.saturating_add(direction.saturating_mul(child_span));
                if child_start >= end {
                    break;
                }
                self.walk(
                    current_path.child(height, direction),
                    previous_path.child(height, direction),
                    height - 1,
                    child_start,
                    visit,
                );
            }
        }
    }
}
