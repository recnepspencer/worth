//! Lifecycle candidates use ordinary observed targets and native creation effects.
use super::{
    authored_identity_model::*,
    edit::{Edited, MissingValue},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;
pub struct Handler;
#[macro_export]
macro_rules! worlds_certification_application_graph_correction_model_authored_identity_handlers_rs_creation {
    (@entity $writer:ident, $parent:ident, $image:ident) => {{
        let entity = $writer
            .create_entity_in_context(
                &$parent,
                Number::reference(),
                WorthQueryApplicationEntityKey::new(&$image.name)
                    .map_err(HandlerExecutionDenial::new)?,
            )
            .map_err(HandlerExecutionDenial::new)?;
        macro_rules! initialize {
            ($Field:ty, $value:expr) => {
                $writer
                    .initialize_field(&entity, <$Field>::at(stringify!($Field)), $value)
                    .map_err(HandlerExecutionDenial::new)?
            };
        }
        initialize!(Key, $image.name);
        initialize!(Primary, Counter($image.primary));
        initialize!(Secondary, $image.secondary);
        initialize!(ReadEnabled, $image.read_enabled);
        initialize!(Ceiling, $image.ceiling);
        initialize!(Calculated, $image.calculated);
        entity
    }};
    (@image $writer:ident, $target:ident, $image:ident) => {{
        let parent = $writer
            .projected_entity(&$target)
            .map_err(HandlerExecutionDenial::new)?;
        if let Some(name) = $image.collateral.clone() {
            let collateral = Restore { name, collateral: None, ..$image.clone() };
            // Derived collateral has separate native lifecycle custody from the root.
            let entity = creation!(@entity $writer, parent, collateral);
            $writer.create_output::<CollateralCreated>(&entity)
                .map_err(HandlerExecutionDenial::new)?;
        }
        let entity = creation!(@entity $writer, parent, $image);
        $writer
            .create_output::<Created>(&entity)
            .map_err(HandlerExecutionDenial::new)?;
        (parent, entity)
    }};
    (@reference CreateBinding, $writer:ident, $parent:ident, $entity:ident, $input:ident) => {
        $writer.link(AuthoredReference::reference(), format!("authored-reference-{}", $input.name), &$parent, &$entity)
    };
    (@reference RestoreBinding, $writer:ident, $parent:ident, $entity:ident, $input:ident) => {
        Ok::<(), WorthQueryApplicationAttemptDenial>(())
    };
    ($Binding:ident, $Input:ty, $image:expr) => {
        impl OperationHandler<NumericSchema, $Binding> for Handler {
    fn declared_durable_capabilities(
    ) -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

            fn decide(
                &self,
                input: &$Input,
                reader: &mut DecisionReader<'_, '_, '_, NumericSchema, $Binding>,
            ) -> Result<Target, HandlerFailure<MissingValue>> {
                let parent = match reader.resolve_entity(select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), input.key.clone()) {
                    Ok(entity) => entity,
                    Err(cause) => return Err(HandlerFailure::Execution(cause)),
                };
                match reader.field(&parent, select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary")) {
                    Ok(Some(_)) => (),
                    Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(cause) => return Err(HandlerFailure::Execution(cause)),
                }
                match reader.mutation_target(&parent) {
                    Ok(target) => Ok(target),
                    Err(cause) => Err(HandlerFailure::Execution(cause)),
                }
            }
            fn build_candidate(
                &self,
                input: &$Input,
                target: Target,
                writer: &mut CandidateWriter<'_, NumericSchema, $Binding>,
            ) -> Result<Edited, HandlerFailure<MissingValue>> {
                let image: Restore = ($image)(input);
                let result = (|| {
                    let (_parent, _entity) = creation!(@image writer, target, image);
                    creation!(@reference $Binding, writer, _parent, _entity, input)
                        .map_err(HandlerExecutionDenial::new)
                })();
                match result {
                    Ok(()) => Ok(Edited),
                    Err(cause) => Err(HandlerFailure::Execution(cause)),
                }
            }
        }
    };
}
pub use crate::worlds_certification_application_graph_correction_model_authored_identity_handlers_rs_creation as creation;
mod collateral;
mod observed_clone;
creation!(CreateBinding, Create, |input: &Create| Restore {
    key: input.key.clone(),
    name: input.name.clone(),
    primary: input.payload,
    secondary: 3,
    read_enabled: true,
    ceiling: 1000,
    calculated: 0,
    collateral: input.collateral.clone(),
});
creation!(RestoreBinding, Restore, |input: &Restore| input.clone());
impl OperationHandler<NumericSchema, RetireBinding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Retire,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, RetireBinding>,
    ) -> Result<Retirement, HandlerFailure<MissingValue>> {
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.target.clone(),
        ) {
            Ok(entity) => entity,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        macro_rules! observe {
            ($Field:ty) => {
                match reader.field(&entity, <$Field>::at(stringify!($Field))) {
                    Ok(Some(_)) => (),
                    Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(cause) => return Err(HandlerFailure::Execution(cause)),
                }
            };
        }
        observe!(Key);
        observe!(Primary);
        observe!(Secondary);
        observe!(ReadEnabled);
        observe!(Ceiling);
        observe!(Calculated);
        if let Err(cause) = reader.entity(&entity, Number::reference()) {
            return Err(HandlerFailure::Execution(cause));
        }
        let collateral = match collateral::observe(reader, input.collateral.as_deref()) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.mutation_target(&entity) {
            Ok(root) => Ok(Retirement { root, collateral }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &Retire,
        target: Retirement,
        writer: &mut CandidateWriter<'_, NumericSchema, RetireBinding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let entity = match writer.projected_entity(&target.root) {
            Ok(entity) => entity,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        if let Err(cause) = collateral::delete(writer, target.collateral) {
            return Err(HandlerFailure::Execution(cause));
        }
        match writer
            .delete_entity(Number::reference(), &entity)
            .and_then(|()| writer.retire_output::<Retired>(&entity))
        {
            Ok(()) => Ok(Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
