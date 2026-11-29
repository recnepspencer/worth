//! Ordinary edits of feeding edges and their endpoints, without a law checker.
pub use super::schema::*;
pub use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    worth_query_operation_creates, worth_query_operation_deletes, worth_query_operation_links,
    worth_query_operation_reads, worth_query_operation_unlinks, worth_query_operation_writes,
};
pub use worth_query_host::facade::{
    declaration::application_operation::*, primary_graph::*, worth_query_structured_value_binding,
};

#[derive(Clone, Debug, serde::Serialize)]
pub enum FeedsChange {
    Replace { first_leaf: u64, count: u32 },
    DeleteSource,
    DeleteLeaf { key: u64 },
    UnlinkAndDeleteLeaf { key: u64 },
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct FeedsEditInput {
    pub serial: u64,
    pub context: u64,
    pub change: FeedsChange,
}
worth_query_structured_value_binding!(pub FeedsInputBinding for FeedsEditInput { identity: "worth.query.relation-laws.feeds-input.v1" });
pub use super::operation::{Edited, EditedBinding, GraphDenial, GraphDenialBinding};

pub struct EditFeeds;
impl<S: GraphSchemaBinding> ApplicationOperationMarkerIdentity<S> for EditFeeds {
    type InputBinding = FeedsInputBinding;
    const IDENTIFIER: &'static str = "EditFeeds";
}
impl EditFeeds {
    pub fn reference<S: GraphSchemaBinding>() -> ApplicationOperationRef<S, Self, FeedsEditInput> {
        ApplicationOperationRef::from_declaration()
    }
}
worth_query_operation_reads!(EditFeeds =>[Feeds,Node,Leaf]);
worth_query_operation_links!(EditFeeds => [Feeds]);
worth_query_operation_unlinks!(EditFeeds => [Feeds]);
worth_query_operation_deletes!(EditFeeds => [Node, Leaf]);
worth_query_operation_creates!(EditFeeds => [Leaf]);

pub struct FeedsBinding<L: LawPolicy>(pub PhantomData<fn() -> L>);
pub type NodeScope<L> = ApplicationMutationFieldScope<GraphKey<GraphSchema<L>>>;
impl<L: LawPolicy> ApplicationMutationBinding<GraphSchema<L>> for FeedsBinding<L> {
    type Input = FeedsEditInput;
    type InputBinding = FeedsInputBinding;
    type Result = Edited;
    type ResultBinding = EditedBinding;
    type IdempotencyKey = u64;
    type Operation = EditFeeds;
    type Decision = FeedDecision<L>;
    type Denial = GraphDenial;
    type DenialBinding = GraphDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = NodeScope<L>;
    type PrincipalBinding = GraphPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.relation-laws.feeds-binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.relation-laws.feeds-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.relation-laws.feeds-command.v1";
    fn scope_field() -> GraphKey<GraphSchema<L>> {
        node_key::<GraphSchema<L>>()
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        GraphSchema<L>,
        GraphPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        GraphPrincipal::reference()
    }
}
#[derive(Clone)]
pub struct FeedsEdit<L: LawPolicy> {
    pub input: FeedsEditInput,
    pub marker: PhantomData<fn() -> L>,
}
impl<L: LawPolicy> ApplicationMutationIntent<GraphSchema<L>> for FeedsEdit<L> {
    type Binding = FeedsBinding<L>;
    fn input(&self) -> &FeedsEditInput {
        &self.input
    }
    fn scope_binding(&self) -> NodeScope<L> {
        NodeScope::<L>::new(node_key::<GraphSchema<L>>(), self.input.context)
    }
}

pub type NodeTarget<L> =
    WorthQueryInvariantMutationTarget<GraphSchema<L>, GraphNode<GraphSchema<L>>>;
pub type LeafTarget<L> = WorthQueryInvariantMutationTarget<GraphSchema<L>, Leaf>;
pub enum FeedDecision<L: LawPolicy> {
    Replace {
        source: NodeTarget<L>,
        removed: Vec<LeafTarget<L>>,
        first: u64,
        count: u32,
    },
    DeleteSource(NodeTarget<L>),
    DeleteLeaf {
        leaf: LeafTarget<L>,
        unlink_from: Option<NodeTarget<L>>,
    },
}
pub struct FeedsHandler;
impl<L: LawPolicy> OperationHandler<GraphSchema<L>, FeedsBinding<L>> for FeedsHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &FeedsEditInput,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema<L>, FeedsBinding<L>>,
    ) -> Result<FeedDecision<L>, HandlerFailure<GraphDenial>> {
        match decide_feeds(input, reader) {
            Ok(decision) => Ok(decision),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        _: &FeedsEditInput,
        decision: FeedDecision<L>,
        writer: &mut CandidateWriter<'_, GraphSchema<L>, FeedsBinding<L>>,
    ) -> Result<Edited, HandlerFailure<GraphDenial>> {
        match write_feeds(decision, writer) {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
pub fn decide_feeds<L: LawPolicy>(
    input: &FeedsEditInput,
    reader: &mut DecisionReader<'_, '_, '_, GraphSchema<L>, FeedsBinding<L>>,
) -> Result<FeedDecision<L>, HandlerExecutionDenial> {
    let source = reader.resolve_entity(node_key::<GraphSchema<L>>(), input.context)?;
    Ok(match input.change {
        FeedsChange::DeleteSource => {
            reader.entity(&source, node::<GraphSchema<L>>())?;
            FeedDecision::DeleteSource(reader.mutation_target(&source)?)
        }
        FeedsChange::DeleteLeaf { key } | FeedsChange::UnlinkAndDeleteLeaf { key } => {
            let leaf = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(UnrestrictedRecords, Leaf, LeafFacts, "LeafKey"),
                key,
            )?;
            reader.entity(&leaf, Leaf::reference())?;
            let unlink_from = match input.change {
                FeedsChange::UnlinkAndDeleteLeaf { .. } => {
                    reader
                        .relations_from(feeds::<GraphSchema<L>>(), &source)
                        .map_err(HandlerExecutionDenial::new)?;
                    Some(reader.mutation_target(&source)?)
                }
                _ => None,
            };
            FeedDecision::DeleteLeaf {
                leaf: reader.mutation_target(&leaf)?,
                unlink_from,
            }
        }
        FeedsChange::Replace { first_leaf, count } => {
            let observed = reader
                .relations_from(feeds::<GraphSchema<L>>(), &source)
                .map_err(HandlerExecutionDenial::new)?;
            let mut removed = Vec::new();
            let mut commands = std::collections::BTreeSet::new();
            for edge in observed {
                if commands.insert(edge.to().entity_id()) {
                    removed.push(reader.mutation_target(edge.to())?);
                }
            }
            FeedDecision::Replace {
                source: reader.mutation_target(&source)?,
                removed,
                first: first_leaf,
                count,
            }
        }
    })
}
pub fn write_feeds<L: LawPolicy>(
    decision: FeedDecision<L>,
    writer: &mut CandidateWriter<'_, GraphSchema<L>, FeedsBinding<L>>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    match decision {
        FeedDecision::DeleteSource(source) => {
            let source = writer.projected_entity(&source)?;
            writer.delete_entity(node::<GraphSchema<L>>(), &source)?;
        }
        FeedDecision::DeleteLeaf { leaf, unlink_from } => {
            let leaf = writer.projected_entity(&leaf)?;
            if let Some(source) = unlink_from {
                let source = writer.projected_entity(&source)?;
                writer.unlink(feeds::<GraphSchema<L>>(), &source, &leaf)?;
            }
            writer.delete_entity(Leaf::reference(), &leaf)?;
        }
        FeedDecision::Replace {
            source,
            removed,
            first,
            count,
        } => {
            let source = writer.projected_entity(&source)?;
            for leaf in removed {
                let leaf = writer.projected_entity(&leaf)?;
                writer.unlink(feeds::<GraphSchema<L>>(), &source, &leaf)?;
            }
            for offset in 0..count {
                let key = first + u64::from(offset);
                let leaf = writer.create_entity_in_context(
                    &source,
                    Leaf::reference(),
                    WorthQueryApplicationEntityKey::new(format!("leaf-{key}")).unwrap(),
                )?;
                writer.initialize_field(
                    &leaf,
                    select_field::<_, _, _, u64, _, _>(
                        UnrestrictedRecords,
                        Leaf,
                        LeafFacts,
                        "LeafKey",
                    ),
                    key,
                )?;
                writer.link(
                    feeds::<GraphSchema<L>>(),
                    format!("feed-{key}"),
                    &source,
                    &leaf,
                )?;
            }
        }
    }
    Ok(())
}
