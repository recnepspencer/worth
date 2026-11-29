//! Three distinct producer families with one whole-entity realization owner each.
use super::producer_cell::*;
use super::split_model::*;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::HandlerFailure;
macro_rules! split_phase {
    ($module:ident, $operation:ident, $preserve:expr, $posture:ident, $action:ty, $writer:ident, $identity:literal) => {
        pub mod $module {
            use super::*;
            #[derive(Clone, serde::Serialize)] pub struct Input(pub Row);
            worth_query_structured_value_binding!(pub InputBinding for Input { identity: $identity });
            worth_query_operation!(pub $operation for Schema, input InputBinding; access {
                read_entities: [Node, Realization, ProducerCell]; read_fields: [select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "ParentName"), select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Value"), select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Width"), select_field::<_, _, _, String, _, _>(DispatchModel, Realization, RealizationFacts, "RealizationKey"), select_field::<_, _, _, u64, _, _>(DispatchModel, Realization, RealizationFacts, "RealizedValue"), select_field::<_, _, _, String, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellIdentity, "CellKey"), select_field::<_, _, _, u64, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellComputation, "CellValue")];
                read_relations: [GeneratedBy, Realizes]; writes: [select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "ParentName"), select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Value"), select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Width"), select_field::<_, _, _, String, _, _>(DispatchModel, Realization, RealizationFacts, "RealizationKey"), select_field::<_, _, _, u64, _, _>(DispatchModel, Realization, RealizationFacts, "RealizedValue"), select_field::<_, _, _, u64, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellComputation, "CellValue")];
                creates: [Node, Realization]; links: [GeneratedBy, Realizes]; principal_only: [];
            });
            pub type Operation = $operation;
            impl ApplicationOperationAuthorization<Schema> for Operation {
                type Mode = PrincipalOnly;
            }
            impl OperationWrites<Operation> for RealizedValue {}
            impl OperationWrites<Operation> for CellValue {}
            impl OperationWrites<Operation> for Value {}
            pub struct Outputs;
            pub struct Output;
            impl WorthQueryApplicationOutputRole for Output {
                type Schema = Schema; type Contract = Outputs; type Entity = Realization; type Action = $action;
                type Cardinality = WorthQueryExactlyOneOutput; const NAME: &'static str = "realization";
            }
            pub struct Cell;
            impl WorthQueryApplicationOutputRole for Cell {
                type Schema = Schema; type Contract = Outputs; type Entity = ProducerCell; type Action = WorthQueryPreserveOutput;
                type Cardinality = WorthQueryAtMostOneOutput; const NAME: &'static str = "cell";
            }
            pub struct Children;
            impl WorthQueryApplicationOutputRoleFamily for Children {
                type Schema = Schema; type Contract = Outputs; type Entity = Node;
                const PREFIX: &'static str = "child.";
                const POSTURES: ApplicationMutationOutputPostureSet = ApplicationMutationOutputPostureSet::ALL;
                const MINIMUM: usize = 0;
            }
            impl ApplicationMutationOutputContract<Schema> for Outputs {
                const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[<Output as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR, <Cell as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
                const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] = &[<Children as WorthQueryApplicationDeclaredOutputRoleFamily>::DESCRIPTOR];
            }
            pub struct Binding;
            impl ApplicationMutationBinding<Schema> for Binding {
                type Input = Input; type InputBinding = InputBinding; type Result = (); type ResultBinding = ResultBinding;
                type IdempotencyKey = u64; type Operation = Operation; type Decision = SplitDecision;
                type Denial = Denial; type DenialBinding = DenialBinding; type Output = Outputs; type ScopeBinding = Scope;
                type PrincipalBinding = PrincipalBinding; type Mapping = Mapping; type Principal = Principal;
                type PrincipalIdentity = u64; type PrincipalIdentityBinding = U64ApplicationValueBinding;
                type SourceExpectation = ApplicationQueryMutationSource<Query>;
                const IDENTITY: &'static str = $identity; const HANDLER_IDENTITY: &'static str = $identity; const IDEMPOTENCY_IDENTITY: &'static str = $identity;
                fn scope_field() -> Key { select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key") }
                fn principal_binding() -> ApplicationPrincipalBindingRef<Schema, PrincipalBinding, Mapping, Principal, u64, U64ApplicationValueBinding> { PrincipalBinding::reference() }
            }
            impl ApplicationMutationIntent<Schema> for Input {
                type Binding = Binding;
                fn input(&self) -> &Self { self }
                fn scope_binding(&self) -> Scope { Scope::new(select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), self.0.key.clone()) }
            }
            pub struct Producer;
            pub struct Provider;
            impl WorthQueryApplicationProducerBinding<Schema> for Producer {
                type Operation = Binding; type OutputFamily = Family; type Provider = Provider; type OutputRole = Output;
                const IDENTITY: &'static str = $identity;
                const APPLICABILITY: &'static [WorthQueryProducerApplicability] = &[WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::$posture)];
                const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
                const REUSE_POLICY: &'static str = "exact-source";
            }
            impl WorthQueryApplicationProducerProvider<Schema, Producer> for Provider {
                type DenialValue = WorthQueryUndeclaredProducerDenial;
                const SEMANTIC_IDENTITY: &'static str = $identity;
                fn operation_input(&self, row: &Row) -> Input { Input(row.clone()) }
                fn idempotency_key(&self, _: &Row, identity: &[u8; 32]) -> u64 { u64::from_le_bytes(identity[..8].try_into().unwrap()) }
                fn domain_denial_reason(&self, denial: &Denial) -> Option<&'static str> { Some(match denial {
                    Denial::InitialHasPriorOutput => "InitialHasPriorOutput", Denial::PreserveMissingOutput => "PreserveMissingOutput",
                    Denial::WrongPriorOutput => "WrongPriorOutput", Denial::WrongParent => "WrongParent",
                }) }
            }
            readiness!($identity, RealizedValue, crate::dependent_dispatch::split_model::canonical_query, "realization");
            pub struct Handler(pub Selections, pub bool);
            impl OperationHandler<Schema, Binding> for Handler {
                fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
                    Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
                }
                fn decide(&self, input: &Input, reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>) -> Result<SplitDecision, HandlerFailure<Denial>> {
                    let result = (|| {
                        let source = reader.resolve_entity(select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), input.0.key.clone())?;
                        let prior = if $preserve { Some(reader.prior_output_preserved_or_created::<preserve::Binding, preserve::Output, initial::Binding, initial::Output>()?) }
                            else { // Initial requires authoritative live absence. Historical
                            // correspondence deliberately refuses a retired generation;
                            // it cannot answer whether a current realization exists.
                            reader.resolve_optional_entity(select_field::<_, _, _, String, _, _>(DispatchModel, Realization, RealizationFacts, "RealizationKey"), input.0.key.clone())? };
                        self.0.lock().unwrap().push(Selection { key: input.0.key.clone(), tier: TIER, preserve: $preserve, prior: prior.is_some() });
                        if !$preserve && prior.is_some() { return Ok(Err(Denial::InitialHasPriorOutput)); }
                        if $preserve && prior.is_none() { return Ok(Err(Denial::PreserveMissingOutput)); }
                        let realization = if let Some(prior) = prior {
                            let links = reader.relations_from(Realizes::reference(), &prior).map_err(HandlerExecutionDenial::new)?;
                            if links.len() != 1 || links[0].to().entity_id() != source.entity_id() { return Ok(Err(Denial::WrongPriorOutput)); }
                            let _old_value = reader.field(&prior, select_field::<_, _, _, u64, _, _>(DispatchModel, Realization, RealizationFacts, "RealizedValue"))?;
                            Some(reader.mutation_target(&prior)?)
                        } else { None };
                        let parents = reader.relations_from(GeneratedBy::reference(), &source).map_err(HandlerExecutionDenial::new)?;
                        if input.0.generated_by.is_empty() {
                            if !parents.is_empty() { return Ok(Err(Denial::WrongParent)); }
                        } else {
                            let parent = reader.resolve_entity(select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), input.0.generated_by.clone())?;
                            if parents.len() != 1 || parents[0].to().entity_id() != parent.entity_id() { return Ok(Err(Denial::WrongParent)); }
                        }
                        let cell = if self.1 && TIER == 1 {
                            let cell = reader.resolve_entity(select_field::<_, _, _, String, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellIdentity, "CellKey"), input.0.key.clone())?;
                            reader.field(&cell, select_field::<_, _, _, u64, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellComputation, "CellValue"))?;
                            Some(reader.mutation_target(&cell)?)
                        } else { None };
                        let mut children = Vec::new();
                        if TIER < 2 {
                        for index in 0..input.0.width {
                            let child = reader.resolve_optional_entity(select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), format!("{}.{}", input.0.key, index))?;
                            if let Some(child) = &child { reader.field(child, select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Value"))?; }
                            children.push(child.as_ref().map(|child| reader.mutation_target(child)).transpose()?);
                        }
                        }
                        Ok(Ok(SplitDecision { source: reader.mutation_target(&source)?, realization, children, cell }))
                    })();
                    match result { Ok(Ok(decision)) => Ok(decision), Ok(Err(denial)) => Err(HandlerFailure::Domain(denial)), Err(error) => Err(HandlerFailure::Execution(error)) }
                }
                fn build_candidate(&self, input: &Input, decision: SplitDecision, writer: &mut CandidateWriter<'_, Schema, Binding>) -> Result<(), HandlerFailure<Denial>> {
                    let result = (|| {
                        let source = writer.projected_entity(&decision.source)?;
                        let output = match &decision.realization {
                            Some(prior) => { let output = writer.projected_entity(prior)?; writer.write_field(&output, select_field::<_, _, _, u64, _, _>(DispatchModel, Realization, RealizationFacts, "RealizedValue"), input.0.value + 10)?; output },
                            None => {
                                let output = writer.create_entity_in_context(&source, Realization::reference(), WorthQueryApplicationEntityKey::new(format!("output:{}", input.0.key)).unwrap())?;
                                writer.initialize_field(&output, select_field::<_, _, _, String, _, _>(DispatchModel, Realization, RealizationFacts, "RealizationKey"), input.0.key.clone())?;
                                writer.initialize_field(&output, select_field::<_, _, _, u64, _, _>(DispatchModel, Realization, RealizationFacts, "RealizedValue"), input.0.value + 10)?;
                                writer.link(Realizes::reference(), format!("realizes:{}", input.0.key), &output, &source)?;
                                output
                            }
                        };
                        writer.$writer::<Output>(&output)?;
                        if let Some(cell) = &decision.cell {
                            let cell = writer.projected_entity(cell)?;
                            writer.write_field(&cell, select_field::<_, _, _, u64, _, _>(DispatchModel, ProducerCell, crate::dependent_dispatch::schema::storage_model::CellComputation, "CellValue"), input.0.value)?;
                            writer.preserve_output::<Cell>(&cell)?;
                        }
                        for (index, prior) in decision.children.iter().enumerate() {
                            let key = format!("{}.{}", input.0.key, index);
                            if let Some(prior) = prior { let child = writer.projected_entity(prior)?;
                                writer.write_field(&child, select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Value"), input.0.value + 1)?;
                                writer.preserve_member::<Children>(&key, &child)?; }
                            else {
                                let child = writer.create_entity_in_context(&source, Node::reference(), WorthQueryApplicationEntityKey::new(&key).unwrap())?;
                                writer.initialize_field(&child, select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "Key"), key.clone())?;
                                writer.initialize_field(&child, select_field::<_, _, _, String, _, _>(DispatchModel, Node, Facts, "ParentName"), input.0.key.clone())?;
                                writer.initialize_field(&child, select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Value"), input.0.value + 1)?;
                                writer.initialize_field(&child, select_field::<_, _, _, u64, _, _>(DispatchModel, Node, Facts, "Width"), 1)?;
                                writer.link(GeneratedBy::reference(), format!("parent:{key}"), &child, &source)?;
                                writer.create_member::<Children>(&key, &child)?;
                            }
                        }
                        Ok::<_, WorthQueryApplicationAttemptDenial>(())
                    })();
                    match result { Ok(()) => Ok(()), Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))) }
                }
            }
            pub fn declare(schema: ApplicationSchemaDeclarationBuilder<Schema>) -> ApplicationSchemaDeclarationBuilder<Schema> {
                schema.declared_operation::<Operation>(Operation::reference().definition().no_external_effect().no_aftermath().finish()).application_mutation_binding::<Binding>()
            }
        }
    };
}
macro_rules! split_family {
    ($module:ident, $tier:expr, $profile:literal, $initial:literal, $preserve:literal, $initial_op:ident, $preserve_op:ident) => {
        pub mod $module {
            use super::*;
            const TIER: u8 = $tier;
            const PROFILE: &str = $profile;
            pub struct Family;
            impl WorthQueryProducerOutputFamily<Schema> for Family {
                type Source = ReadBinding;
                type Entity = Realization;
                const IDENTITY: &'static str = $profile;
                const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
                    WorthQueryProducerApplicability::new(
                        PROFILE,
                        WorthQueryProducerLifecyclePosture::Initial,
                    ),
                    WorthQueryProducerApplicability::new(
                        PROFILE,
                        WorthQueryProducerLifecyclePosture::Preserve,
                    ),
                ];
                fn profile_kind(_: &Row) -> &'static str {
                    PROFILE
                }
            }
            #[derive(Clone)]
            pub struct Demand(pub String);
            impl WorthQueryApplicationOutputDemand<Schema> for Demand {
                type OutputFamily = Family;
                fn source_intent(&self) -> Read {
                    Read(self.0.clone())
                }
            }
            split_phase!(
                initial,
                $initial_op,
                false,
                Initial,
                WorthQueryCreateOutput,
                create_output,
                $initial
            );
            split_phase!(
                preserve,
                $preserve_op,
                true,
                Preserve,
                WorthQueryPreserveOutput,
                preserve_output,
                $preserve
            );
            pub fn declare(
                schema: ApplicationSchemaDeclarationBuilder<Schema>,
            ) -> ApplicationSchemaDeclarationBuilder<Schema> {
                preserve::declare(initial::declare(schema))
            }
            pub fn contracts(
                contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
                contracts.producer::<initial::Producer>()?;
                contracts.producer::<preserve::Producer>()?;
                contracts.conditional::<initial::Readiness>()?;
                contracts.conditional::<preserve::Readiness>()?;
                Ok(())
            }
            pub fn install(
                setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
                selections: Selections,
                self_supersede: bool,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
                setup.handler::<initial::Binding, _>(initial::Handler(
                    selections.clone(),
                    self_supersede,
                ))?;
                setup.handler::<preserve::Binding, _>(preserve::Handler(
                    selections,
                    self_supersede,
                ))?;
                setup.producer::<initial::Producer>(initial::Provider)?;
                setup.producer::<preserve::Producer>(preserve::Provider)?;
                setup.conditional::<initial::Readiness>(())?;
                setup.conditional::<preserve::Readiness>(())
            }
        }
    };
}
split_family!(
    parent,
    0,
    "split-parent",
    "dispatch.split.parent.initial",
    "dispatch.split.parent.preserve",
    SplitParentInitial,
    SplitParentPreserve
);
split_family!(
    child,
    1,
    "split-child",
    "dispatch.split.child.initial",
    "dispatch.split.child.preserve",
    SplitChildInitial,
    SplitChildPreserve
);
split_family!(
    leaf,
    2,
    "split-leaf",
    "dispatch.split.leaf.initial",
    "dispatch.split.leaf.preserve",
    SplitLeafInitial,
    SplitLeafPreserve
);
