use super::{execution, schema::*, Failure, Target};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = Schema, context = Local, namespace = RECORDS, member, program, principal_only,
    input = PutInputArgs, operation = PutInputOp, binding = PutInputBinding,
    delivery = InputStored, result = UnitApplicationValueBinding, decision = InputChange,
    access(
        read_entities: [Owner, Input];
        read_fields: [OwnerRow::COL.id, OwnerRow::COL.edit, InputRow::COL.key, InputRow::COL.value];
        read_relations: [InputOf];
        creates: [Input]; links: [InputOf]; writes_records: [InputFacts];
        writes: [OwnerRow::COL.edit, InputRow::COL.value];
    )
)]
pub struct PutInput {
    #[worth_query(scope = OwnerRow::COL.id)]
    pub owner: u64,
    pub key: String,
    pub value: u64,
}

pub struct InputChange {
    owner: Target<Owner>,
    prior: Option<Target<Input>>,
    edit: u64,
}

pub struct Put;

impl OperationHandler<Schema, PutInputBinding> for Put {
    fn decide(
        &self,
        input: &PutInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PutInputBinding>,
    ) -> Result<InputChange, Failure> {
        let owner = reader
            .resolve_entity(OwnerRow::COL.id, input.owner)
            .map_err(execution)?;
        let edit = reader
            .field(&owner, OwnerRow::COL.edit)
            .map_err(execution)?
            .expect("seeded edit");
        let prior = reader
            .owned_child_by_key(InputOf, &owner, &input.key)
            .map_err(execution)?
            .map(|child| {
                reader
                    .field(&child, InputRow::COL.value)
                    .map_err(execution)?;
                reader.mutation_target(&child).map_err(execution)
            })
            .transpose()?;
        Ok(InputChange {
            owner: reader.mutation_target(&owner).map_err(execution)?,
            prior,
            edit,
        })
    }

    fn build_candidate(
        &self,
        input: &PutInput,
        change: InputChange,
        writer: &mut CandidateWriter<'_, Schema, PutInputBinding>,
    ) -> Result<(), Failure> {
        let owner = writer.projected_entity(&change.owner).map_err(execution)?;
        writer
            .write_field(&owner, OwnerRow::COL.edit, change.edit + 1)
            .map_err(execution)?;
        if let Some(prior) = change.prior {
            let child = writer.projected_entity(&prior).map_err(execution)?;
            return writer
                .write_field(&child, InputRow::COL.value, input.value)
                .map_err(execution);
        }
        let key = WorthQueryApplicationEntityKey::new(format!("input-{}", input.key))
            .map_err(execution)?;
        let child = writer
            .create_entity_in_context(&owner, Input::reference(), key)
            .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(
            &child.for_fragment(),
            InputFacts,
            &InputRow {
                key: input.key.clone(),
                value: input.value,
            },
            &mut |_, _| Ok(()),
        )
        .map_err(execution)?;
        view.link(&child.for_fragment(), InputOf, &owner.for_fragment())
            .map_err(execution)
    }
}
