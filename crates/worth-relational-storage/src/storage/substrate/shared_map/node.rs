//! AVL topology owns its node allocation; value carriers retain separate payloads.
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::storage::substrate::{StorageAllocation as Arc, StoredValue};
use std::cmp::Ordering;
use crate::storage::substrate::node_memory::NodeScope;
use worth_execution::ExecutionMemoryReservation;

#[derive(Debug)]
pub(super) struct MapNode<K: Ord + Copy, V: StoredValue> {
    pub(super) key: K,
    pub(super) value: V,
    pub(super) left: Option<Arc<Self>>,
    pub(super) right: Option<Arc<Self>>,
    pub(super) len: usize,
    pub(super) height: usize,
    _memory: Option<ExecutionMemoryReservation>,
}
impl<K: Ord + Copy, V: StoredValue> Clone for MapNode<K, V> {
    fn clone(&self) -> Self {
        Self {
            key: self.key,
            value: self.value.clone(),
            left: self.left.clone(),
            right: self.right.clone(),
            len: self.len,
            height: self.height,
            _memory: None,
        }
    }
}
impl<K: Ord + Copy, V: StoredValue> MapNode<K, V> {
    fn reserve(scope: Option<NodeScope<'_>>) -> Result<Option<ExecutionMemoryReservation>, Cause> {
        crate::storage::substrate::node_memory::reserve(scope, Some(Arc::<Self>::layout_bytes()))
    }
    fn allocate(
        key: K,
        value: V,
        left: Option<Arc<Self>>,
        right: Option<Arc<Self>>,
        memory: Option<ExecutionMemoryReservation>,
    ) -> Arc<Self> {
        let len = 1
            + left.as_ref().map_or(0, |node| node.len)
            + right.as_ref().map_or(0, |node| node.len);
        let height = 1 + height(&left).max(height(&right));
        Arc::new(Self {
            key,
            value,
            left,
            right,
            len,
            height,
            _memory: memory,
        })
    }
    pub(super) fn from_sorted_unique(
        values: &mut impl Iterator<Item = (K, V::Value)>,
        len: usize,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Option<Arc<Self>>, Cause> {
        if len == 0 {
            return Ok(None);
        }
        if let Some(scope) = scope {
            scope.consult()?;
        }
        let left_len = len / 2;
        let left = Self::from_sorted_unique(values, left_len, scope)?;
        let (key, value) = values
            .next()
            .expect("sorted owner input has the declared length");
        let right = Self::from_sorted_unique(values, len - left_len - 1, scope)?;
        let memory = Self::reserve(scope)?;
        Ok(Some(Self::allocate(
            key,
            V::from_value(value),
            left,
            right,
            memory,
        )))
    }
    fn detach<'a>(
        this: &'a mut Arc<Self>,
        copied: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<&'a mut Self, Cause> {
        if let Some(scope) = scope {
            scope.consult()?;
        }
        if Arc::get_mut(this).is_none() {
            let memory = Self::reserve(scope)?;
            let node = Self {
                key: this.key,
                value: this.value.clone(),
                left: this.left.clone(),
                right: this.right.clone(),
                len: this.len,
                height: this.height,
                _memory: memory,
            };
            *copied = copied.saturating_add(std::mem::size_of::<Self>() as u64);
            *this = Arc::new(node);
        }
        Ok(Arc::get_mut(this).expect("unique actual node or newly allocated exclusive node"))
    }
    fn refresh(&mut self) {
        self.height = 1 + height(&self.left).max(height(&self.right));
        self.len = 1
            + self.left.as_ref().map_or(0, |node| node.len)
            + self.right.as_ref().map_or(0, |node| node.len);
    }
    pub(super) fn get_mut<'a>(
        root: &'a mut Option<Arc<Self>>,
        key: &K,
    ) -> Option<&'a mut V::Value> {
        let node = Arc::make_mut(root.as_mut()?);
        match key.cmp(&node.key) {
            Ordering::Less => Self::get_mut(&mut node.left, key),
            Ordering::Equal => Some(node.value.value_mut()),
            Ordering::Greater => Self::get_mut(&mut node.right, key),
        }
    }
    pub(super) fn get_mut_for_request<'a>(
        root: &'a mut Option<Arc<Self>>,
        key: &K,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Option<&'a mut V>, Cause>
    where
        V: StoredValue<Value = V>,
    {
        let Some(root) = root.as_mut() else {
            return Ok(None);
        };
        let node = Self::detach(root, &mut 0, scope)?;
        match key.cmp(&node.key) {
            Ordering::Less => Self::get_mut_for_request(&mut node.left, key, scope),
            Ordering::Equal => Ok(Some(&mut node.value)),
            Ordering::Greater => Self::get_mut_for_request(&mut node.right, key, scope),
        }
    }

    pub(super) fn insert(
        root: &mut Option<Arc<Self>>,
        key: K,
        value: &mut Option<V>,
        copied: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Option<V>, Cause> {
        let Some(current) = root else {
            let memory = Self::reserve(scope)?;
            // Taken only after this path's last possible reservation.
            let value = value.take().expect("one value per write");
            *root = Some(Self::allocate(key, value, None, None, memory));
            return Ok(None);
        };
        let node = Self::detach(current, copied, scope)?;
        let previous = match key.cmp(&node.key) {
            Ordering::Less => Self::insert(&mut node.left, key, value, copied, scope)?,
            Ordering::Equal => Some(std::mem::replace(
                &mut node.value,
                value.take().expect("one value per write"),
            )),
            Ordering::Greater => Self::insert(&mut node.right, key, value, copied, scope)?,
        };
        balance(current, copied, scope)?;
        Ok(previous)
    }
    pub(super) fn remove(
        root: &mut Option<Arc<Self>>,
        key: &K,
        copied: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Option<V>, Cause> {
        let Some(current) = root.as_mut() else {
            return Ok(None);
        };
        let node = Self::detach(current, copied, scope)?;
        let previous = match key.cmp(&node.key) {
            Ordering::Less => Self::remove(&mut node.left, key, copied, scope)?,
            Ordering::Greater => Self::remove(&mut node.right, key, copied, scope)?,
            Ordering::Equal => {
                let previous = node.value.clone();
                if node.left.is_none() || node.right.is_none() {
                    *root = node.left.take().or_else(|| node.right.take());
                    return Ok(Some(previous));
                }
                let mut successor = node.right.as_deref().expect("both children exist");
                while let Some(left) = successor.left.as_deref() {
                    successor = left;
                }
                node.key = successor.key;
                node.value = successor.value.clone();
                Self::remove(&mut node.right, &node.key, copied, scope)?;
                Some(previous)
            }
        };
        balance(current, copied, scope)?;
        Ok(previous)
    }
    pub(super) fn into_values(root: Option<Arc<Self>>, values: &mut Vec<(K, V::Value)>) {
        let Some(current) = root else {
            return;
        };
        let node = Arc::unwrap_or_clone(current);
        Self::into_values(node.left, values);
        values.push((node.key, node.value.into_value()));
        Self::into_values(node.right, values);
    }
}
fn height<K: Ord + Copy, V: StoredValue>(node: &Option<Arc<MapNode<K, V>>>) -> usize {
    node.as_ref().map_or(0, |node| node.height)
}
fn balance<K: Ord + Copy, V: StoredValue>(
    root: &mut Arc<MapNode<K, V>>,
    copied: &mut u64,
    scope: Option<NodeScope<'_>>,
) -> Result<(), Cause> {
    MapNode::detach(root, copied, scope)?.refresh();
    let delta = height(&root.left) as isize - height(&root.right) as isize;
    if delta > 1 {
        let left = root.left.as_ref().expect("AVL imbalance has a left child");
        if height(&left.left) < height(&left.right) {
            rotate_left(
                MapNode::detach(root, copied, scope)?
                    .left
                    .as_mut()
                    .expect("left child"),
                copied,
                scope,
            )?;
        }
        rotate_right(root, copied, scope)?;
    } else if delta < -1 {
        let right = root
            .right
            .as_ref()
            .expect("AVL imbalance has a right child");
        if height(&right.right) < height(&right.left) {
            rotate_right(
                MapNode::detach(root, copied, scope)?
                    .right
                    .as_mut()
                    .expect("right child"),
                copied,
                scope,
            )?;
        }
        rotate_left(root, copied, scope)?;
    }
    Ok(())
}
fn rotate_left<K: Ord + Copy, V: StoredValue>(
    root: &mut Arc<MapNode<K, V>>,
    copied: &mut u64,
    scope: Option<NodeScope<'_>>,
) -> Result<(), Cause> {
    let node = MapNode::detach(root, copied, scope)?;
    let mut pivot = node.right.take().expect("rotation has a right child");
    node.right = MapNode::detach(&mut pivot, copied, scope)?.left.take();
    node.refresh();
    MapNode::detach(&mut pivot, copied, scope)?.left = Some(root.clone());
    MapNode::detach(&mut pivot, copied, scope)?.refresh();
    *root = pivot;
    Ok(())
}
fn rotate_right<K: Ord + Copy, V: StoredValue>(
    root: &mut Arc<MapNode<K, V>>,
    copied: &mut u64,
    scope: Option<NodeScope<'_>>,
) -> Result<(), Cause> {
    let node = MapNode::detach(root, copied, scope)?;
    let mut pivot = node.left.take().expect("rotation has a left child");
    node.left = MapNode::detach(&mut pivot, copied, scope)?.right.take();
    node.refresh();
    MapNode::detach(&mut pivot, copied, scope)?.right = Some(root.clone());
    MapNode::detach(&mut pivot, copied, scope)?.refresh();
    *root = pivot;
    Ok(())
}
