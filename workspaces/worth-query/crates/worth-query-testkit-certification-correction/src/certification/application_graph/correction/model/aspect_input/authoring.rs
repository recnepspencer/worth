//! Ordinary optional-operand authoring with its own original source disclosure.
use super::super::{
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    schema::*,
};
use super::{query, Bias, InputFacts, Sibling};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_query::*, application_schema::*},
    primary_graph::*,
    *,
};

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct AspectEdit {
    pub key: String,
    pub action: Action,
}
#[derive(Clone, Copy, Debug, worth_foundational::facade::WorthValue)]
pub enum Action {
    Set { bias: u64, sibling: u64 },
    Remove,
    IncompleteRemoval,
    ClearThenWrite,
    WriteThenClear,
    WrongAspect,
}
worth_query_structured_value_binding!(pub InputBinding for AspectEdit { identity: "numeric-aspect.edit-input.v1" });
worth_query_operation!(pub EditInputAspect for NumericSchema, input InputBinding;
    writes [Bias]
);

worth_query_decl::facade::// Deliberately overclaims a Rust capability: the installed program still grants only InputFacts.
worth_query_operation_removes_aspects!(EditInputAspect => [InputFacts, NumberFacts]);
fn key(input: &AspectEdit) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(
    pub Binding for AspectEdit, schema NumericSchema,
    identity "numeric-aspect.edit-binding.v1", input InputBinding,
    operation EditInputAspect, result ResultBinding,
    idempotency String, identity "numeric-aspect.edit-key.v1",
    decision WorthQueryInvariantMutationTarget<NumericSchema, Number>, denial DenialBinding,
    handler identity "numeric-aspect.edit-handler.v1",
    program required,
    inspection_disclosure Disclosure,
    outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value key,
);

pub struct Disclosure;
impl ApplicationSourceDisclosureBinding<NumericSchema> for Disclosure {
    const IDENTITY: &'static str = "numeric-aspect.edit-source.v1";
    type Source = Binding;
    type Disclosure = query::Binding;
    fn disclosure_parameters(
        _: &AspectEdit,
    ) -> Result<
        ApplicationQueryParameterSet<query::Query>,
        ApplicationSourceDisclosureParameterDenial,
    > {
        Ok(ApplicationQueryParameterSet::new())
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            EditInputAspect::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(EditInputAspect::reference(), 8)
        .operation_read_field(
            EditInputAspect::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            EditInputAspect::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        )
        .operation_read_field(EditInputAspect::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias"))
        .operation_read_field(EditInputAspect::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Sibling"))
        .operation_write(EditInputAspect::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias"))
        .operation_write(EditInputAspect::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Sibling"))
        .operation_remove_aspect(EditInputAspect::reference(), InputFacts::reference())
        .application_mutation_binding::<Binding>()
}

pub struct Handler;
impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &AspectEdit,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(root) => root,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &root,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        // Complete the actual optional read before writing; propagate unavailable reads.
        if let Err(error) = reader.field(&root, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias")) {
            return Err(HandlerFailure::Execution(error));
        }
        if !matches!(input.action, Action::IncompleteRemoval)
            && let Err(error) = reader.field(&root, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Sibling"))
        {
            return Err(HandlerFailure::Execution(error));
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &AspectEdit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        let effect = match input.action {
            Action::Set { bias, sibling } => writer
                .write_field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias"), bias)
                .and_then(|()| writer.write_field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Sibling"), sibling)),
            Action::Remove | Action::IncompleteRemoval => {
                writer.remove_aspect(&target, InputFacts::reference())
            }
            Action::ClearThenWrite => writer
                .remove_aspect(&target, InputFacts::reference())
                .and_then(|()| writer.write_field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias"), 99)),
            Action::WrongAspect => writer.remove_aspect(&target, NumberFacts::reference()),
            Action::WriteThenClear => writer
                .write_field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::InputFacts, "Bias"), 99)
                .and_then(|()| writer.remove_aspect(&target, InputFacts::reference())),
        };
        match effect {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
