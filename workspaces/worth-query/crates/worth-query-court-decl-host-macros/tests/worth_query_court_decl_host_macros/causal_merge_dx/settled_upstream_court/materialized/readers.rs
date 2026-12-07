//! Public decision readers agree on the owned output selected at the head.
use super::*;
use crate::causal_merge_dx::{
    fresh_measure::{FreshRemeasureBinding, FreshlyKeptFootprint},
    measure::{
        CreatedFootprint, FirstMeasureBinding, FootprintFamily, KeptFootprint, RemeasureBinding,
    },
    schema::{Desktop, Footprint, FootprintRow, Part, PartRow, PARTS},
};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::*, WorthQueryAction};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member, program, principal_only,
    input = ObserveOutputInput, operation = ObserveOutputOp, binding = ObserveOutputBinding,
    delivery = OutputObserved, result = UnitApplicationValueBinding, decision = (),
    access(
        read_entities: [Part, Footprint];
        read_fields: [PartRow::COL.id, FootprintRow::COL.area];
    )
)]
pub struct ObserveOutput {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub expected: u64,
}

pub struct ObserveOutputHandler;

impl OperationHandler<PartSchema, ObserveOutputBinding> for ObserveOutputHandler {
    fn decide(
        &self,
        input: &ObserveOutput,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, ObserveOutputBinding>,
    ) -> Result<(), Failure> {
        let source = reader
            .resolve_entity(PartRow::COL.id, input.part)
            .map_err(execution)?;
        let WorthQueryCurrentOutputSelection::Unique(current) = reader
            .current_output::<FootprintFamily, _>(&source)
            .map_err(execution)?
        else {
            panic!("the selected head has one current output");
        };
        let prior = match reader
            .prior_output_if_present::<RemeasureBinding, KeptFootprint>()
            .map_err(execution)?
        {
            Some(ordinary) => ordinary,
            None => reader.prior_output_preserved_or_created::<
                FreshRemeasureBinding, FreshlyKeptFootprint, FirstMeasureBinding, CreatedFootprint,
            >().map_err(execution)?,
        };
        assert_eq!(current, prior);
        assert_eq!(
            reader
                .field(&prior, FootprintRow::COL.area)
                .map_err(execution)?,
            Some(input.expected)
        );
        Ok(())
    }

    fn build_candidate(
        &self,
        _: &ObserveOutput,
        (): (),
        _: &mut CandidateWriter<'_, PartSchema, ObserveOutputBinding>,
    ) -> Result<(), Failure> {
        Ok(())
    }
}
