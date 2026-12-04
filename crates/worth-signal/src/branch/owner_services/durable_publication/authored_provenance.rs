//! Trace current authored occurrences through the original definition lineage.
use super::SignalDurablePublicationState;
use crate::durability::{SignalDurableBranchDescriptor, SignalOwnerReadmissionDenial as Denial};
use worth_execution::{ExecutionArray, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_foundational::facade::{
    DurableSignalConditionalDefinitionOccurrence as Definition, DurableSignalNodeIdentity,
};

struct TracedDefinition {
    selected: Definition,
    ancestor: Option<Definition>,
    runtime_authored: bool,
}

impl<D, I, T> SignalDurablePublicationState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    pub(crate) fn runtime_authored_conditional_definitions(
        &self,
        selected: &SignalDurableBranchDescriptor,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<ExecutionArray<DurableSignalNodeIdentity>, Denial> {
        let mut current = self.read_definition_source(selected, execution)?;
        let occurrences = current.conditional_occurrences();
        let bytes = occurrences
            .len()
            .checked_mul(std::mem::size_of::<TracedDefinition>())
            .ok_or(Denial::MetadataCapacity)?;
        let _memory = execution
            .reserve_retained_memory(bytes as u64)
            .map_err(Denial::Request)?;
        let mut traced: Vec<_> = occurrences
            .map(|selected| TracedDefinition {
                selected,
                ancestor: Some(selected),
                runtime_authored: false,
            })
            .collect();
        while traced
            .iter()
            .any(|definition| definition.ancestor.is_some())
        {
            execution.consult().map_err(Denial::Request)?;
            let Some(reference) = current.predecessor() else {
                break;
            };
            if reference.identity().ordinal() >= current.identity().ordinal() {
                return Err(Denial::MissingDefinition(reference));
            }
            let record = self
                .source
                .lock()
                .map_err(|_| Denial::PublicationStatePoisoned)?
                .definition_record_by_reference(reference)?;
            let previous = record.read(self.medium.as_ref(), execution)?;
            trace_parent(
                &mut traced,
                previous.conditional_occurrences(),
                previous.branch() == current.branch(),
            );
            current = previous;
        }
        let mut authored = ExecutionRequestArrayBuilder::allocate(
            *execution,
            traced
                .iter()
                .filter(|definition| definition.runtime_authored)
                .count(),
        )
        .map_err(|_| Denial::MetadataCapacity)?;
        for definition in traced
            .into_iter()
            .filter(|definition| definition.runtime_authored)
        {
            authored
                .push(definition.selected.node())
                .map_err(|_| Denial::MetadataCapacity)?;
        }
        authored.seal().map_err(|_| Denial::MetadataCapacity)
    }
}

fn trace_parent(
    definitions: &mut [TracedDefinition],
    previous: impl Iterator<Item = Definition>,
    same_branch: bool,
) {
    let mut previous = previous.peekable();
    for definition in definitions {
        let Some(ancestor) = definition.ancestor else {
            continue;
        };
        let node = slot(ancestor);
        while previous.peek().is_some_and(|parent| slot(*parent) < node) {
            previous.next();
        }
        let parent = previous
            .peek()
            .copied()
            .filter(|parent| slot(*parent) == node);
        if same_branch && parent.is_some_and(|parent| parent.occurrence() != ancestor.occurrence())
        {
            definition.runtime_authored = true;
            definition.ancestor = None;
        } else {
            // Forks issue new branch-local occurrences for inherited definitions.
            definition.ancestor = parent;
        }
    }
}

fn slot(definition: Definition) -> (u32, u32) {
    let node = definition.node();
    (node.index(), node.generation())
}
