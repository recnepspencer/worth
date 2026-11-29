//! Ordinary creation and recorded restoration use the same native graph effects.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub struct Handler;
pub struct RestorationHandler {
    pub omit_anchor: bool,
}
pub fn valid(image: &Image) -> bool {
    image.members.iter().all(|row| {
        row.next
            .as_ref()
            .is_none_or(|next| image.members.iter().any(|candidate| &candidate.key == next))
    })
}
pub fn scope<B: ApplicationMutationBinding<Schema>>(
    reader: &mut DecisionReader<'_, '_, '_, Schema, B>,
) -> Result<AnchorTarget, HandlerExecutionDenial> {
    let scope = reader.resolve_entity(
        select_field::<_, _, _, String, _, _>(SourceFeature, Source, SourceFacts, "SourceKey"),
        "source".to_owned(),
    )?;
    reader.mutation_target(&scope)
}
pub fn graph<B, Root, Members>(
    writer: &mut CandidateWriter<'_, Schema, B>,
    scope: &AnchorTarget,
    image: &Image,
) -> Result<(), WorthQueryApplicationAttemptDenial>
where
    B: ApplicationMutationBinding<Schema>,
    Source: OperationCreates<B::Operation>,
    Member: OperationCreates<B::Operation>,
    OwnedBy: OperationLinks<B::Operation>,
    Next: OperationLinks<B::Operation>,
    Head: OperationLinks<B::Operation>,
    Operand: OperationLinks<B::Operation>,
    Root: WorthQueryApplicationOutputRole<
        Schema = Schema,
        Contract = B::Output,
        Entity = Source,
        Action = WorthQueryCreateOutput,
    >,
    Members: WorthQueryApplicationOutputRoleFamily<
        Schema = Schema,
        Contract = B::Output,
        Entity = Member,
    >,
{
    let scope = writer.projected_entity(scope)?;
    let root = writer.create_entity_in_context(
        &scope,
        Source::reference(),
        WorthQueryApplicationEntityKey::new(&image.key).unwrap(),
    )?;
    writer.initialize_field(
        &root,
        select_field::<_, _, _, String, _, _>(SourceFeature, Source, SourceFacts, "SourceKey"),
        image.key.clone(),
    )?;
    writer.initialize_field(
        &root,
        select_field::<_, _, _, u64, _, _>(SourceFeature, Source, SourceFacts, "SourceValue"),
        image.value,
    )?;
    writer.create_output::<Root>(&root)?;
    let mut members = Vec::new();
    for row in &image.members {
        let member = writer.create_entity_in_context(
            &scope,
            Member::reference(),
            WorthQueryApplicationEntityKey::new(&row.key).unwrap(),
        )?;
        writer.initialize_field(
            &member,
            select_field::<_, _, _, String, _, _>(SourceModel, Member, MemberFacts, "MemberKey"),
            row.key.clone(),
        )?;
        writer.initialize_field(
            &member,
            select_field::<_, _, _, u64, _, _>(SourceModel, Member, MemberFacts, "MemberValue"),
            row.value,
        )?;
        writer.link(
            OwnedBy::reference(),
            format!("owner:{}", row.key),
            &member,
            &root,
        )?;
        writer.create_member::<Members>(&row.key, &member)?;
        members.push((row.key.clone(), member));
    }
    if let Some((_, first)) = members.first() {
        writer.link(Head::reference(), "roster-head", &root, first)?;
    }
    for row in &image.members {
        if let Some(operand) = &row.operand {
            let from = &members.iter().find(|(key, _)| key == &row.key).unwrap().1;
            let to = &members.iter().find(|(key, _)| key == operand).unwrap().1;
            writer.link(
                Operand::reference(),
                format!("operand:{}", row.key),
                from,
                to,
            )?;
        }
        if let Some(next) = &row.next {
            let from = &members.iter().find(|(key, _)| key == &row.key).unwrap().1;
            let to = &members.iter().find(|(key, _)| key == next).unwrap().1;
            writer.link(Next::reference(), format!("next:{}", row.key), from, to)?;
        }
    }
    Ok(())
}
impl OperationHandler<Schema, CreateBinding> for Handler {
    fn decide(
        &self,
        input: &Create,
        reader: &mut DecisionReader<'_, '_, '_, Schema, CreateBinding>,
    ) -> Result<AnchorTarget, HandlerFailure<edit::Denial>> {
        if !valid(&input.0) {
            return Err(HandlerFailure::Domain(edit::Denial::InvalidSourceGraph));
        }
        match scope(reader) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Create,
        target: AnchorTarget,
        writer: &mut CandidateWriter<'_, Schema, CreateBinding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        match graph::<_, Created, CreatedMembers>(writer, &target, &input.0) {
            Ok(()) => Ok(edit::Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
impl OperationHandler<Schema, RestoreBinding> for RestorationHandler {
    fn decide(
        &self,
        input: &Restore,
        reader: &mut DecisionReader<'_, '_, '_, Schema, RestoreBinding>,
    ) -> Result<Restoration, HandlerFailure<edit::Denial>> {
        if !valid(&input.image) {
            return Err(HandlerFailure::Domain(edit::Denial::InvalidSourceGraph));
        }
        let result = (|| {
            Ok(Restoration {
                scope: scope(reader)?,
                remove: input
                    .remove
                    .as_ref()
                    .map(|remove| retirement::observe(reader, remove))
                    .transpose()?,
            })
        })();
        match result {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Restore,
        target: Restoration,
        writer: &mut CandidateWriter<'_, Schema, RestoreBinding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        let result = (|| {
            if let Some(remove) = target.remove {
                retirement::graph::<_, ReplacementRetired, RemovedMembers>(writer, remove, true)?;
            }
            if self.omit_anchor {
                let scope = writer.projected_entity(&target.scope)?;
                for row in &input.image.members {
                    let member = writer.create_entity_in_context(
                        &scope,
                        Member::reference(),
                        WorthQueryApplicationEntityKey::new(&row.key).unwrap(),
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
                    writer.create_member::<RestoredMembers>(&row.key, &member)?;
                }
                Ok(())
            } else {
                graph::<_, Restored, RestoredMembers>(writer, &target.scope, &input.image)
            }
        })();
        match result {
            Ok(()) => Ok(edit::Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
