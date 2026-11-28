//! Metered AVL edits over a caller-owned isolated writer.
use super::{AugmentedNode, AugmentedTreeEdit, AugmentedTreeFault, EditNode};
use std::cmp::Ordering;

const MAX_AVL_DEPTH: u32 = 2 * usize::BITS;

pub(super) struct Editor<'a, A>(pub &'a mut A);

impl<A: AugmentedTreeEdit> Editor<'_, A> {
    pub fn insert(
        &mut self,
        root: Option<A::Id>,
        slot: A::Slot,
        summary: A::Summary,
    ) -> Result<A::Id, A::Error> {
        self.insert_at(root, slot, summary, 0)
    }

    pub fn remove(
        &mut self,
        root: Option<A::Id>,
        slot: A::Slot,
    ) -> Result<Option<A::Id>, A::Error> {
        self.remove_at(root, slot, 0)
    }

    fn compare_slots(&self, left: A::Slot, right: A::Slot) -> Result<Ordering, A::Error> {
        self.0.checkpoint(1)?;
        if left == right {
            return Ok(Ordering::Equal);
        }
        Ok(self.0.compare(left, right)?.then_with(|| left.cmp(&right)))
    }

    fn insert_at(
        &mut self,
        root: Option<A::Id>,
        slot: A::Slot,
        own_summary: A::Summary,
        depth: u32,
    ) -> Result<A::Id, A::Error> {
        self.0.checkpoint(1)?;
        if depth > MAX_AVL_DEPTH {
            return Err(self.0.refuse(AugmentedTreeFault::DepthExceeded));
        }
        let Some(id) = root else {
            return self.0.push(AugmentedNode {
                source: slot,
                summary: own_summary,
                own_summary,
                left: None,
                right: None,
                height: 1,
            });
        };
        let mut node = self.0.get(id)?;
        match self.compare_slots(slot, node.source)? {
            Ordering::Less => {
                node.left = Some(self.insert_at(node.left, slot, own_summary, depth + 1)?);
            }
            Ordering::Greater => {
                node.right = Some(self.insert_at(node.right, slot, own_summary, depth + 1)?);
            }
            Ordering::Equal => {
                return Err(self.0.refuse(AugmentedTreeFault::DuplicateSlot));
            }
        }
        self.refresh_node(id, node)?;
        self.balance(id)
    }

    fn remove_at(
        &mut self,
        root: Option<A::Id>,
        slot: A::Slot,
        depth: u32,
    ) -> Result<Option<A::Id>, A::Error> {
        self.0.checkpoint(1)?;
        if depth > MAX_AVL_DEPTH {
            return Err(self.0.refuse(AugmentedTreeFault::DepthExceeded));
        }
        let id = root.ok_or_else(|| self.0.refuse(AugmentedTreeFault::MissingNode))?;
        let (node_source, node_left, node_right) = {
            let guard = self.0.get(id)?;
            (guard.source, guard.left, guard.right)
        };
        match self.compare_slots(slot, node_source)? {
            Ordering::Less => {
                let mut node = self.0.get(id)?;
                node.left = self.remove_at(node_left, slot, depth + 1)?;
                self.refresh_node(id, node)?;
                self.balance(id).map(Some)
            }
            Ordering::Greater => {
                let mut node = self.0.get(id)?;
                node.right = self.remove_at(node_right, slot, depth + 1)?;
                self.refresh_node(id, node)?;
                self.balance(id).map(Some)
            }
            Ordering::Equal => match (node_left, node_right) {
                (None, child) | (child, None) => {
                    self.0.remove(id)?;
                    Ok(child)
                }
                (Some(_), Some(right)) => {
                    let mut node = self.0.get(id)?;
                    let (succ_slot, succ_summary, right) = self.remove_minimum(right, depth + 1)?;
                    node.source = succ_slot;
                    node.own_summary = succ_summary;
                    node.right = right;
                    self.refresh_node(id, node)?;
                    self.balance(id).map(Some)
                }
            },
        }
    }

    fn remove_minimum(
        &mut self,
        id: A::Id,
        depth: u32,
    ) -> Result<(A::Slot, A::Summary, Option<A::Id>), A::Error> {
        self.0.checkpoint(1)?;
        if depth > MAX_AVL_DEPTH {
            return Err(self.0.refuse(AugmentedTreeFault::DepthExceeded));
        }
        let left = self.0.get(id)?.left;
        let Some(left) = left else {
            let (source, own_summary, right) = {
                let guard = self.0.get(id)?;
                (guard.source, guard.own_summary, guard.right)
            };
            self.0.remove(id)?;
            return Ok((source, own_summary, right));
        };
        let mut node = self.0.get(id)?;
        let (source, own_summary, left) = self.remove_minimum(left, depth + 1)?;
        node.left = left;
        self.refresh_node(id, node)?;
        Ok((source, own_summary, Some(self.balance(id)?)))
    }

    fn height(&self, id: Option<A::Id>) -> Result<u8, A::Error> {
        match id {
            Some(id) => Ok(self.0.get(id)?.height),
            None => Ok(0),
        }
    }

    fn refresh_node(&mut self, id: A::Id, mut node: EditNode<A>) -> Result<(), A::Error> {
        self.0.checkpoint(1)?;
        let (left_height, right_height, summary) = {
            let left = node.left.map(|c| self.0.get(c)).transpose()?;
            let right = node.right.map(|c| self.0.get(c)).transpose()?;
            let left_height = left.map_or(0, |n| n.height);
            let right_height = right.map_or(0, |n| n.height);
            let parts = [
                left.as_ref().map(|n| &n.summary),
                Some(&node.own_summary),
                right.as_ref().map(|n| &n.summary),
            ];
            let summary = self.0.fold(parts)?;
            (left_height, right_height, summary)
        };
        node.height = left_height
            .max(right_height)
            .checked_add(1)
            .ok_or_else(|| self.0.refuse(AugmentedTreeFault::DepthExceeded))?;
        node.summary = summary;
        self.0.replace(id, node)?;
        Ok(())
    }

    fn balance(&mut self, id: A::Id) -> Result<A::Id, A::Error> {
        self.0.checkpoint(1)?;
        let mut node = self.0.get(id)?;
        let [left, right] = node.children();
        let Some(heavy) = crate::avl_balance::heavy_child(self.height(left)?, self.height(right)?)
        else {
            return Ok(id);
        };
        let child_id = self.required_child(&node, heavy)?;
        let [outer, inner] = {
            let children = self.0.get(child_id)?.children();
            [
                self.height(children[heavy])?,
                self.height(children[1 - heavy])?,
            ]
        };
        if inner > outer {
            let child = self.rotate(child_id, 1 - heavy)?;
            node.set_child(heavy, Some(child));
            self.refresh_node(id, node)?;
        }
        self.rotate(id, heavy)
    }

    /// Raise the child on the specified side of the pivot.
    fn rotate(&mut self, id: A::Id, side: usize) -> Result<A::Id, A::Error> {
        self.0.checkpoint(1)?;
        let mut node = self.0.get(id)?;
        let raised_id = self.required_child(&node, side)?;
        let mut raised = self.0.get(raised_id)?;
        node.set_child(side, raised.children()[1 - side]);
        self.refresh_node(id, node)?;
        raised.set_child(1 - side, Some(id));
        self.refresh_node(raised_id, raised)?;
        Ok(raised_id)
    }

    fn required_child(&self, node: &EditNode<A>, side: usize) -> Result<A::Id, A::Error> {
        node.children()[side].ok_or_else(|| self.0.refuse(AugmentedTreeFault::MissingNode))
    }
}
