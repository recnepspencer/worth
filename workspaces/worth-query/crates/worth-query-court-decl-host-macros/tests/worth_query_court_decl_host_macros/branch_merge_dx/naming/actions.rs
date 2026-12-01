//! Authored births, splits and amendments committed through the public session.

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_naming::ApplicationNameDiscriminator;
use worth_query_decl::facade::{application_operation::*, WorthQueryAction};
use worth_query_host::facade::application_naming::{
    WorthQueryGroupPartition, WorthQueryOutputBirth,
};

use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Change {
    Birth { occurrence: String },
    Amend(u64),
    Delete,
    Split(u64),
    Group,
    GroupWith(String),
    DissolveGroup,
    Link(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = EditPartInput, operation = EditPartOp, binding = EditPartBinding,
    scope = OwnerId, scope_const = 1, delivery = PartEdited,
    result = UnitApplicationValueBinding, decision = Decision, program, principal_only,
    access(
        read_entities: [Part];
        read_fields: [PartFacts::part_number(), PartFacts::value()];
        writes: [PartFacts::part_number(), PartFacts::value()];
        creates: [Part];
        deletes: [Part];
        links: [PartLink];
    )
)]
pub struct EditPart {
    pub number: String,
    pub change: Change,
}

impl OperationWrites<EditPartOp> for Value {}

#[derive(Clone, Debug, Eq, PartialEq, ApplicationNameDiscriminator)]
#[worth_query(identity = "branch-merge.part-piece.v1")]
pub struct Piece {
    pub side: u64,
}

pub type Decision = Option<ExistingPart>;

pub struct ExistingPart {
    target: WorthQueryInvariantMutationTarget<PartSchema, Part>,
    name: Option<WorthQueryName<Part>>,
    dissolved: Option<WorthQueryName<Assembly>>,
    group_member: Option<WorthQueryName<Part>>,
    link_to: Option<WorthQueryInvariantMutationTarget<PartSchema, Part>>,
}

pub struct PartEditor;

impl OperationHandler<PartSchema, EditPartBinding> for PartEditor {
    fn decide(
        &self,
        input: &EditPart,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, EditPartBinding>,
    ) -> Result<Decision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        if matches!(input.change, Change::Birth { .. }) {
            return Ok(None);
        }
        let part = reader.resolve_entity(PartFacts::part_number(), input.number.clone())?;
        reader.entity(&part, Part::reference())?;
        reader.field(&part, PartFacts::value())?;
        let name = if matches!(
            input.change,
            Change::Split(_) | Change::Group | Change::GroupWith(_) | Change::DissolveGroup
        ) {
            Some(
                reader
                    .reader()
                    .name_of(&part)
                    .map_err(HandlerExecutionDenial::new)?,
            )
        } else {
            None
        };
        let link_to = match &input.change {
            Change::Link(number) => {
                let other = reader.resolve_entity(PartFacts::part_number(), number.clone())?;
                reader.entity(&other, Part::reference())?;
                Some(reader.mutation_target(&other)?)
            }
            _ => None,
        };
        let group_member = match &input.change {
            Change::GroupWith(number) => {
                let other = reader.resolve_entity(PartFacts::part_number(), number.clone())?;
                Some(
                    reader
                        .reader()
                        .name_of(&other)
                        .map_err(HandlerExecutionDenial::new)?,
                )
            }
            _ => None,
        };
        let dissolved = if matches!(input.change, Change::DissolveGroup) {
            reader
                .reader()
                .group_name_of::<Assembly, _>(name.as_ref().unwrap())
                .map_err(HandlerExecutionDenial::new)?
        } else {
            None
        };
        Ok(Some(ExistingPart {
            dissolved,
            group_member,
            target: reader.mutation_target(&part)?,
            name,
            link_to,
        }))
    }

    fn build_candidate(
        &self,
        input: &EditPart,
        decision: Decision,
        writer: &mut CandidateWriter<'_, PartSchema, EditPartBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        author(input, decision, writer)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn author(
    input: &EditPart,
    decision: Decision,
    writer: &mut CandidateWriter<'_, PartSchema, EditPartBinding>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let target = |number: &str| WorthQueryApplicationEntityKey::new(number).unwrap();
    match &input.change {
        Change::Birth { occurrence } => {
            let part = writer.create_entity(Part::reference(), target(&input.number))?;
            writer.initialize_field(&part, PartFacts::part_number(), input.number.clone())?;
            writer.initialize_field(&part, PartFacts::value(), 1)?;
            writer
                .name_created_entity(&part, WorthQueryOutputBirth::new(occurrence, "authored"))?;
        }
        Change::Amend(value) => {
            let part = writer.projected_entity(&decision.unwrap().target)?;
            writer.write_field(&part, PartFacts::value(), *value)?;
        }
        Change::Delete => {
            let part = writer.projected_entity(&decision.unwrap().target)?;
            writer.delete_entity(Part::reference(), &part)?;
        }
        Change::Group | Change::GroupWith(_) => {
            let decision = decision.unwrap();
            groups::group(writer, decision.name.unwrap(), decision.group_member)?;
        }

        Change::DissolveGroup => {
            let group = decision
                .unwrap()
                .dissolved
                .expect("the part belongs to a group");
            writer.declare_group_partition(
                WorthQueryGroupPartition::<Assembly>::new().dissolve(&group),
            )?;
        }
        Change::Link(other) => {
            let decision = decision.unwrap();
            let from = writer.projected_entity(&decision.target)?;
            let to = writer.projected_entity(&decision.link_to.unwrap())?;
            let key = format!("{}-{other}", input.number);
            let relation =
                writer.link_for_initialization(PartLink::reference(), key.clone(), &from, &to)?;
            writer.name_created_relation(&relation, WorthQueryOutputBirth::new(key, "authored"))?;
        }

        Change::Split(first) => {
            let parent = decision.unwrap();
            let held = writer.projected_entity(&parent.target)?;
            writer.delete_entity(Part::reference(), &held)?;
            let mut children = Vec::new();
            for side in *first..*first + 2 {
                let number = format!("{}-{side}", input.number);
                let part = writer.create_entity(Part::reference(), target(&number))?;
                writer.initialize_field(&part, PartFacts::part_number(), number)?;
                writer.initialize_field(&part, PartFacts::value(), side)?;
                let birth = WorthQueryOutputBirth::new(&input.number, "piece")
                    .with_discriminator(&Piece { side });
                children.push((part, birth));
            }
            writer.split_entity_name(
                parent.name.unwrap(),
                children
                    .iter()
                    .map(|(part, birth)| (part, birth.clone()))
                    .collect(),
            )?;
        }
    }
    Ok(())
}
