//! Both authorized and refused actions use the same schema-only fragment code.
use super::schema::*;
use super::{execution, Failure};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ErasedCandidateFragmentWriter, ErasedDecisionFragmentReader,
    FragmentDenial, ObservedTarget, OperationHandler,
};

pub struct StyleDecision {
    target: ObservedTarget<Note>,
    prior: Option<Style>,
}

fn read_style(
    reader: &mut ErasedDecisionFragmentReader<'_, SketchSchema>,
    id: u64,
) -> Result<StyleDecision, Failure> {
    let mut view = reader.fragment(Records).map_err(execution)?;
    let id_field = NoteRow::COL.id.checked().map_err(execution)?;
    let note = view.resolve(id_field, id).map_err(execution)?;
    let prior = view
        .read(&note, StyleCases, &mut |_, _| Ok(()))
        .map_err(execution)?;
    Ok(StyleDecision {
        target: view.target(&note).map_err(execution)?,
        prior,
    })
}

fn write_style(
    writer: &mut ErasedCandidateFragmentWriter<'_, SketchSchema>,
    decision: StyleDecision,
    next: Option<&Style>,
) -> Result<(), FragmentDenial> {
    let mut view = writer.fragment(Records)?;
    let target = view.target(&decision.target)?;
    view.write_one_of_delta(&target, decision.prior.as_ref(), next, &mut |_, _| Ok(()))
}

pub struct StyleDeltaHandler;

macro_rules! style_action {
    ($action:ident, $input:ident, $op:ident, $binding:ident, $delivery:ident, $($access:tt)*) => {
        #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
        #[worth_query(
            schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
            input = $input, operation = $op, binding = $binding, delivery = $delivery,
            result = UnitApplicationValueBinding, decision = StyleDecision, program, principal_only,
            access(
                read_entities: [Note];
                read_fields: [NoteRow::COL.id];
                reads_one_of: [StyleCases];
                $($access)*
            )
        )]
        pub struct $action {
            #[worth_query(scope = NoteRow::COL.id)]
            pub note: u64,
            pub next: Option<Style>,
        }

        impl OperationHandler<SketchSchema, $binding> for StyleDeltaHandler {
            fn decide(
                &self,
                input: &$action,
                reader: &mut DecisionReader<'_, '_, '_, SketchSchema, $binding>,
            ) -> Result<StyleDecision, Failure> {
                read_style(&mut reader.erased_fragment_reader(), input.note)
            }

            fn build_candidate(
                &self,
                input: &$action,
                decision: StyleDecision,
                writer: &mut CandidateWriter<'_, SketchSchema, $binding>,
            ) -> Result<(), Failure> {
                write_style(&mut writer.erased_fragment_writer(), decision, input.next.as_ref())
                    .map_err(execution)
            }
        }
    };
}

style_action!(
    ChangeStyle, ChangeStyleInput, ChangeStyleOp, ChangeStyleBinding, StyleChanged,
    writes_records: [drawn_style::PlainAspect, drawn_style::BoldAspect];
    removes_one_of: [StyleCases];
);
style_action!(
    RemoveStyleOnly, RemoveStyleOnlyInput, RemoveStyleOnlyOp, RemoveStyleOnlyBinding,
    StyleRemovedOnly, removes_one_of: [StyleCases];
);
style_action!(
    WriteBoldOnly, WriteBoldOnlyInput, WriteBoldOnlyOp, WriteBoldOnlyBinding,
    BoldWrittenOnly, writes_records: [drawn_style::BoldAspect];
);
