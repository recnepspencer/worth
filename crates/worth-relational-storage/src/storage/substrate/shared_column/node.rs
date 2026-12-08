//! Actual column node/page backing; element carriers have independent ownership.
use super::fanout::{branch_index, BRANCH_LEN};
use super::PAGE_LEN;
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::storage::substrate::node_memory::NodeScope;
use crate::storage::substrate::{StorageAllocation as Arc, StoredValue};
use worth_execution::ExecutionMemoryReservation;

/// One branch's fixed child array; a single allocation like a page.
pub(super) type Children<T> = Box<[Option<Arc<ColumnNode<T>>>; BRANCH_LEN]>;

#[derive(Debug, Clone)]
pub(super) enum ColumnStorage<T: StoredValue> {
    Page(Vec<Option<T>>),
    Branch(Children<T>),
}
#[derive(Debug)]
pub(super) struct ColumnNode<T: StoredValue> {
    pub(super) storage: ColumnStorage<T>,
    pub(super) node_count: usize,
    pub(super) page_count: usize,
    pub(super) value_count: usize,
    _memory: Option<ExecutionMemoryReservation>,
}
impl<T: StoredValue> Clone for ColumnNode<T> {
    fn clone(&self) -> Self {
        // Ordinary image/maintenance COW makes an independent unqualified node.
        Self {
            storage: self.storage.clone(),
            node_count: self.node_count,
            page_count: self.page_count,
            value_count: self.value_count,
            _memory: None,
        }
    }
}
impl<T: StoredValue> ColumnNode<T> {
    /// Heap bytes of one page's or one branch's fixed backing array.
    pub(super) fn array_bytes(page: bool) -> Option<u64> {
        if page {
            crate::storage::substrate::node_memory::array::<Option<T>>(PAGE_LEN)
        } else {
            crate::storage::substrate::node_memory::array::<Option<Arc<Self>>>(BRANCH_LEN)
        }
    }
    /// Heap bytes of this node's actual backing array.
    pub(super) fn backing_bytes(&self) -> u64 {
        match &self.storage {
            ColumnStorage::Page(values) => {
                (values.capacity() * std::mem::size_of::<Option<T>>()) as u64
            }
            ColumnStorage::Branch(children) => std::mem::size_of_val(&**children) as u64,
        }
    }
    fn bytes(page: bool) -> Option<u64> {
        Arc::<Self>::layout_bytes().checked_add(Self::array_bytes(page)?)
    }
    pub(super) fn allocate(
        height: usize,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Arc<Self>, Cause> {
        if height != 0 {
            return Self::allocated_branch(None, scope);
        }
        let memory = crate::storage::substrate::node_memory::reserve(scope, Self::bytes(true))?;
        Ok(Arc::new(Self {
            storage: ColumnStorage::Page(vec![None; PAGE_LEN]),
            node_count: 1,
            page_count: 1,
            value_count: 0,
            _memory: memory,
        }))
    }
    /// Admit one branch holding `children` in its leading slots, in order.
    pub(super) fn allocated_branch(
        children: impl IntoIterator<Item = Arc<Self>>,
        scope: Option<NodeScope<'_>>,
    ) -> Result<Arc<Self>, Cause> {
        let memory = crate::storage::substrate::node_memory::reserve(scope, Self::bytes(false))?;
        let mut slots: Children<T> = Box::new(std::array::from_fn(|_| None));
        let mut children = children.into_iter();
        for (slot, child) in slots.iter_mut().zip(children.by_ref()) {
            *slot = Some(child);
        }
        assert!(
            children.next().is_none(),
            "a branch addresses at most BRANCH_LEN children"
        );
        let mut node = Self {
            storage: ColumnStorage::Branch(slots),
            node_count: 1,
            page_count: 0,
            value_count: 0,
            _memory: memory,
        };
        node.recount();
        Ok(Arc::new(node))
    }
    fn recount(&mut self) {
        let ColumnStorage::Branch(children) = &self.storage else {
            return;
        };
        let (mut nodes, mut pages, mut values) = (1, 0, 0);
        for child in children.iter().flatten() {
            nodes += child.node_count;
            pages += child.page_count;
            values += child.value_count;
        }
        (self.node_count, self.page_count, self.value_count) = (nodes, pages, values);
    }
    pub(super) fn get(&self, index: usize, height: usize) -> Option<&T> {
        match &self.storage {
            ColumnStorage::Page(values) => values[index % PAGE_LEN].as_ref(),
            ColumnStorage::Branch(children) => children[branch_index(index, height)]
                .as_ref()?
                .get(index, height - 1),
        }
    }
    pub(super) fn detach<'a>(
        this: &'a mut Arc<Self>,
        copied_bytes: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<&'a mut Self, Cause> {
        if let Some(scope) = scope {
            scope.consult()?;
        }
        if Arc::get_mut(this).is_none() {
            let page = matches!(this.storage, ColumnStorage::Page(_));
            let memory = crate::storage::substrate::node_memory::reserve(scope, Self::bytes(page))?;
            let array_bytes = Self::array_bytes(page).ok_or(Cause::ChargedBytesOverflow)?;
            let node = Self {
                storage: this.storage.clone(),
                node_count: this.node_count,
                page_count: this.page_count,
                value_count: this.value_count,
                _memory: memory,
            };
            *copied_bytes =
                copied_bytes.saturating_add(std::mem::size_of::<Self>() as u64 + array_bytes);
            *this = Arc::new(node);
        }
        Ok(Arc::get_mut(this)
            .expect("the actual unique node or newly allocated node remains exclusive"))
    }
    pub(super) fn carrier_mut<'a>(
        this: &'a mut Arc<Self>,
        index: usize,
        height: usize,
        copied: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<&'a mut T, Cause> {
        let node = Self::detach(this, copied, scope)?;
        match &mut node.storage {
            ColumnStorage::Page(values) => Ok(values[index % PAGE_LEN]
                .as_mut()
                .expect("the selected carrier was materialized")),
            ColumnStorage::Branch(children) => Self::carrier_mut(
                children[branch_index(index, height)]
                    .as_mut()
                    .expect("the selected child was materialized"),
                index,
                height - 1,
                copied,
                scope,
            ),
        }
    }
    pub(super) fn set(
        &mut self,
        index: usize,
        height: usize,
        value: &mut Option<T>,
        copied: &mut u64,
        scope: Option<NodeScope<'_>>,
    ) -> Result<(), Cause> {
        match &mut self.storage {
            ColumnStorage::Page(values) => {
                if values[index % PAGE_LEN].is_none() {
                    self.value_count += 1;
                }
                // Taken only here, after every reservation on the path.
                values[index % PAGE_LEN] = Some(value.take().expect("one value per write"));
            }
            ColumnStorage::Branch(children) => {
                let selected = &mut children[branch_index(index, height)];
                if let Some(existing) = selected.as_mut() {
                    let before = (
                        existing.node_count,
                        existing.page_count,
                        existing.value_count,
                    );
                    let child = Self::detach(existing, copied, scope)?;
                    child.set(index, height - 1, value, copied, scope)?;
                    // Only the selected child changed: adjust by its delta, not by
                    // re-summing every sibling.
                    self.node_count = self.node_count + child.node_count - before.0;
                    self.page_count = self.page_count + child.page_count - before.1;
                    self.value_count = self.value_count + child.value_count - before.2;
                } else {
                    let mut created = Self::allocate(height - 1, scope)?;
                    let child =
                        Arc::get_mut(&mut created).expect("newly allocated child is unique");
                    child.set(index, height - 1, value, copied, scope)?;
                    self.node_count += child.node_count;
                    self.page_count += child.page_count;
                    self.value_count += child.value_count;
                    *selected = Some(created);
                }
            }
        }
        Ok(())
    }
    pub(super) fn into_values(node: Arc<Self>, output: &mut Vec<T::Value>) {
        let node = Arc::unwrap_or_clone(node);
        match node.storage {
            ColumnStorage::Page(values) => {
                output.extend(values.into_iter().flatten().map(T::into_value))
            }
            ColumnStorage::Branch(children) => {
                let children: [_; BRANCH_LEN] = *children;
                for child in children.into_iter().flatten() {
                    Self::into_values(child, output);
                }
            }
        }
    }
}

/// A smaller root occupies child zero at each missing level. A larger root
/// can be lowered along child zero to match the comparison's starting height.
pub(super) struct ColumnPath<'a, T: StoredValue> {
    node: Option<&'a Arc<ColumnNode<T>>>,
    height: usize,
}

impl<'a, T: StoredValue> ColumnPath<'a, T> {
    pub(super) fn root(column: &'a super::SharedColumn<T>, height: usize) -> Self {
        let mut path = Self {
            node: column.root.as_ref(),
            height: column.height,
        };
        for parent_height in (height + 1..=column.height).rev() {
            path = path.child(parent_height, 0);
        }
        path
    }

    pub(super) fn node(&self, height: usize) -> Option<&'a Arc<ColumnNode<T>>> {
        if self.height == height {
            self.node
        } else {
            None
        }
    }

    pub(super) fn same_subtree(&self, previous: &Self) -> bool {
        match (self.node, previous.node) {
            (None, None) => true,
            (Some(current), Some(previous_node)) => {
                self.height == previous.height && current.id() == previous_node.id()
            }
            _ => false,
        }
    }

    pub(super) fn child(&self, height: usize, direction: usize) -> Self {
        if self.height < height && direction == 0 {
            return Self {
                node: self.node,
                height: self.height,
            };
        }
        let node = self.node(height).and_then(|node| match &node.storage {
            ColumnStorage::Branch(children) => children[direction].as_ref(),
            ColumnStorage::Page(_) => None,
        });
        Self {
            node,
            height: height - 1,
        }
    }
}
