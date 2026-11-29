//! The revision reads exactly what it changes and writes only that delta.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub struct Handler;
impl OperationHandler<Schema, ReviseBinding> for Handler {
    fn decide(
        &self,
        input: &Revise,
        reader: &mut DecisionReader<'_, '_, '_, Schema, ReviseBinding>,
    ) -> Result<Revised, HandlerFailure<edit::Denial>> {
        let result = (|| {
            let owner = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    SourceFeature,
                    Source,
                    SourceFacts,
                    "SourceKey",
                ),
                input.owner.clone(),
            )?;
            if input.value.is_some() {
                reader.field(
                    &owner,
                    select_field::<_, _, _, u64, _, _>(
                        SourceFeature,
                        Source,
                        SourceFacts,
                        "SourceValue",
                    ),
                )?;
            }
            // Reading the mark observes it present or absent on the owner.
            if input.mark != MarkEdit::Unchanged {
                reader.field(
                    &owner,
                    select_field::<_, _, _, u64, _, _>(
                        SourceFeature,
                        Source,
                        SourceMark,
                        "OwnerMark",
                    ),
                )?;
            }
            let mut leaving = Vec::new();
            for key in &input.retire {
                let member = reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        SourceModel,
                        Member,
                        MemberFacts,
                        "MemberKey",
                    ),
                    key.clone(),
                )?;
                reader.entity(&member, Member::reference())?;
                reader.field(
                    &member,
                    select_field::<_, _, _, String, _, _>(
                        SourceModel,
                        Member,
                        MemberFacts,
                        "MemberKey",
                    ),
                )?;
                reader.field(
                    &member,
                    select_field::<_, _, _, u64, _, _>(
                        SourceModel,
                        Member,
                        MemberFacts,
                        "MemberValue",
                    ),
                )?;
                reader
                    .relations_from(OwnedBy::reference(), &member)
                    .map_err(HandlerExecutionDenial::new)?;
                leaving.push(reader.mutation_target(&member)?);
            }
            Ok(Revised {
                owner: reader.mutation_target(&owner)?,
                leaving,
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Revise,
        target: Revised,
        writer: &mut CandidateWriter<'_, Schema, ReviseBinding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        let result = (|| {
            let owner = writer.projected_entity(&target.owner)?;
            if let Some(value) = input.value {
                writer.write_field(
                    &owner,
                    select_field::<_, _, _, u64, _, _>(
                        SourceFeature,
                        Source,
                        SourceFacts,
                        "SourceValue",
                    ),
                    value,
                )?;
            }
            match input.mark {
                MarkEdit::Unchanged => (),
                MarkEdit::Clear => writer.remove_aspect(&owner, SourceMark::reference())?,
                MarkEdit::Set(mark) => writer.write_field(
                    &owner,
                    select_field::<_, _, _, u64, _, _>(
                        SourceFeature,
                        Source,
                        SourceMark,
                        "OwnerMark",
                    ),
                    mark,
                )?,
            }
            for (key, member) in input.retire.iter().zip(&target.leaving) {
                let member = writer.projected_entity(member)?;
                writer.unlink(OwnedBy::reference(), &member, &owner)?;
                writer.delete_entity(Member::reference(), &member)?;
                writer.retire_member::<LeavingMembers>(key, &member)?;
            }
            for row in &input.create {
                let member = writer.create_entity_in_context(
                    &owner,
                    Member::reference(),
                    WorthQueryApplicationEntityKey::new(format!("arriving-member.{}", row.key))
                        .unwrap(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, String, _, _>(
                        SourceModel,
                        Member,
                        MemberFacts,
                        "MemberKey",
                    ),
                    row.key.clone(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, u64, _, _>(
                        SourceModel,
                        Member,
                        MemberFacts,
                        "MemberValue",
                    ),
                    row.value,
                )?;
                writer.link(
                    OwnedBy::reference(),
                    format!("arriving-owner.{}", row.key),
                    &member,
                    &owner,
                )?;
                writer.create_member::<ArrivingMembers>(&row.key, &member)?;
            }
            writer.preserve_output::<RevisedOwner>(&owner)?;
            Ok::<_, WorthQueryApplicationAttemptDenial>(())
        })();
        match result {
            Ok(()) => Ok(edit::Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

impl worth_query_declaration::facade::application_schema::OperationWrites<ReviseOwner>
    for SourceValue
{
}
impl worth_query_declaration::facade::application_schema::OperationWrites<ReviseOwner>
    for OwnerMark
{
}
