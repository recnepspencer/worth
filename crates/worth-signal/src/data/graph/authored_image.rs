//! Capture only the definition lane and allocator structure, never warm or hot state.
use super::SignalGraph;
use crate::data::handle::NodeId;
use crate::durability::{SignalAuthoredImage, SignalAuthoredImageDenial};
use std::collections::BTreeMap;

impl SignalGraph {
    /// Capture authored node declarations and static edges in Signal's byte format.
    /// Cold capture costs O(node slots + authored declaration bytes).
    pub fn capture_authored_image(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: worth_foundational::facade::DurableSignalBranchIdentity,
    ) -> Result<SignalAuthoredImage, SignalAuthoredImageDenial> {
        crate::durability::authored_image::encode(execution, branch, &mut |out| {
            out.count(self.arena.nodes.len())?;
            for (index, slot) in self.arena.nodes.iter().enumerate() {
                out.small_number(slot.generation)?;
                out.boolean(slot.retired)?;
                out.boolean(slot.occupied)?;
                if slot.occupied {
                    crate::durability::authored_image::write_definition(
                        out,
                        &self.arena.definitions[index],
                    )?;
                }
            }
            out.count(self.arena.free_list.len())?;
            for index in self.arena.free_list.iter() {
                out.small_number(*index)?;
            }
            Ok(())
        })
    }

    pub(crate) fn complete_programme_slot_order(
        &self,
        moves: &BTreeMap<NodeId, NodeId>,
    ) -> Result<BTreeMap<NodeId, NodeId>, SignalAuthoredImageDenial> {
        let mut incoming = BTreeMap::new();
        let mut sources = std::collections::BTreeSet::new();
        for (source, destination) in moves {
            if !self.is_alive(*source)
                || self.arena.definitions[source.index() as usize]
                    .conditional_definition
                    .is_none()
                || !sources.insert(source.index())
                || incoming
                    .insert(destination.index(), source.index())
                    .is_some()
            {
                return Err(SignalAuthoredImageDenial::ForeignConditionalBinding);
            }
        }

        let mut order = moves.clone();
        for destination in incoming
            .keys()
            .copied()
            .filter(|index| !sources.contains(index))
        {
            let displaced = self
                .live_node_id_at(destination as usize)
                .filter(|node| {
                    self.arena.definitions[node.index() as usize]
                        .conditional_definition
                        .is_none()
                })
                .ok_or(SignalAuthoredImageDenial::ForeignConditionalBinding)?;
            // Closing the chain puts the displaced ordinary node in the slot
            // vacated by its first declaration. Cycles need no additional move.
            let mut vacant = destination;
            while let Some(previous) = incoming.get(&vacant) {
                vacant = *previous;
            }
            order.insert(displaced, NodeId::new(vacant, displaced.generation()));
        }
        Ok(order)
    }

    pub(crate) fn capture_reordered_authored_image(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: worth_foundational::facade::DurableSignalBranchIdentity,
        order: &BTreeMap<NodeId, NodeId>,
    ) -> Result<SignalAuthoredImage, SignalAuthoredImageDenial> {
        let destinations: BTreeMap<_, _> = order
            .iter()
            .map(|(source, destination)| (destination.index(), (*source, *destination)))
            .collect();
        crate::durability::authored_image::encode(execution, branch, &mut |out| {
            out.with_node_order(order, |out| {
                out.count(self.arena.nodes.len())?;
                for (index, slot) in self.arena.nodes.iter().enumerate() {
                    let (index, generation) = destinations
                        .get(&(index as u32))
                        .map_or((index, slot.generation), |(source, destination)| {
                            (source.index() as usize, destination.generation())
                        });
                    out.small_number(generation)?;
                    out.boolean(slot.retired)?;
                    out.boolean(slot.occupied)?;
                    if slot.occupied {
                        crate::durability::authored_image::write_definition(
                            out,
                            &self.arena.definitions[index],
                        )?;
                    }
                }
                out.count(self.arena.free_list.len())?;
                for index in self.arena.free_list.iter() {
                    out.small_number(*index)?;
                }
                Ok(())
            })
        })
    }
}
