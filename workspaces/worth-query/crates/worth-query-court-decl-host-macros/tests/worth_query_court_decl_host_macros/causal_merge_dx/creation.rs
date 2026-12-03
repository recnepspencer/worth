//! An owner adds a part. Two branches that each add the part one key names hold
//! one record of it under two identities.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

use super::schema::*;
use super::sizing::PartHandler;
use super::{execution, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = AddPartInput, operation = AddPartOp, binding = AddPartBinding,
    delivery = PartAdded, result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<PartSchema, Owner>, program, principal_only,
    access(
        read_entities: [Owner];
        read_fields: [OwnerRow::COL.id];
        creates: [Part];
        writes_records: [PartFacts];
    )
)]
pub struct AddPart {
    #[worth_query(scope = OwnerRow::COL.id)]
    pub owner: u64,
    pub part: u64,
    pub width: u64,
    pub depth: u64,
}

impl OperationHandler<PartSchema, AddPartBinding> for PartHandler {
    fn decide(
        &self,
        input: &AddPart,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, AddPartBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<PartSchema, Owner>, Failure> {
        let owner = reader
            .resolve_entity(OwnerRow::COL.id, input.owner)
            .map_err(execution)?;
        reader.mutation_target(&owner).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &AddPart,
        _: WorthQueryInvariantMutationTarget<PartSchema, Owner>,
        writer: &mut CandidateWriter<'_, PartSchema, AddPartBinding>,
    ) -> Result<(), Failure> {
        let key = WorthQueryApplicationEntityKey::new(format!("part-{}", input.part))
            .map_err(execution)?;
        let part = writer
            .create_entity(Part::reference(), key)
            .map_err(execution)?;
        let row = PartRow {
            id: input.part,
            width: input.width,
            depth: input.depth,
            material: input.part.to_string(),
        };
        let created = part.for_fragment();
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(&created, PartFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}
