//! Native independently compares these submitted roles to live owner adjacency.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub struct Handler {
    pub retain_anchor: bool,
}
pub fn observe<B: ApplicationMutationBinding<Schema>>(
    reader: &mut DecisionReader<'_, '_, '_, Schema, B>,
    input: &Retire,
) -> Result<Retirement, HandlerExecutionDenial>
where
    Source: OperationReads<B::Operation>,
    Member: OperationReads<B::Operation>,
    OwnedBy: OperationReads<B::Operation>,
    Next: OperationReads<B::Operation>,
    Head: OperationReads<B::Operation>,
    Operand: OperationReads<B::Operation>,
{
    let root = reader.resolve_entity(
        select_field::<_, _, _, String, _, _>(SourceFeature, Source, SourceFacts, "SourceKey"),
        input.key.clone(),
    )?;
    reader.entity(&root, Source::reference())?;
    reader.field(
        &root,
        select_field::<_, _, _, String, _, _>(SourceFeature, Source, SourceFacts, "SourceKey"),
    )?;
    reader.field(
        &root,
        select_field::<_, _, _, u64, _, _>(SourceFeature, Source, SourceFacts, "SourceValue"),
    )?;
    reader
        .relations_to(OwnedBy::reference(), &root)
        .map_err(HandlerExecutionDenial::new)?;
    let head = reader
        .relations_from(Head::reference(), &root)
        .map_err(HandlerExecutionDenial::new)?
        .first()
        .map(|edge| reader.mutation_target(edge.to()))
        .transpose()?;
    let mut members = Vec::new();
    let mut links = Vec::new();
    let mut operands = Vec::new();
    let mut observed = std::collections::BTreeSet::new();
    for key in &input.members {
        let member = reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(SourceModel, Member, MemberFacts, "MemberKey"),
            key.clone(),
        )?;
        let mut owner = None;
        if observed.insert(key) {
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
                select_field::<_, _, _, u64, _, _>(SourceModel, Member, MemberFacts, "MemberValue"),
            )?;
            let owners = reader
                .relations_from(OwnedBy::reference(), &member)
                .map_err(HandlerExecutionDenial::new)?;
            let actual = owners.first().ok_or_else(|| {
                HandlerExecutionDenial::new(WorthQueryApplicationAttemptDenial::new(
                    WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                    "OwnedBy",
                ))
            })?;
            owner = Some(reader.mutation_target(actual.to())?);
            for edge in reader
                .relations_from(Operand::reference(), &member)
                .map_err(HandlerExecutionDenial::new)?
            {
                operands.push((
                    reader.mutation_target(edge.from())?,
                    reader.mutation_target(edge.to())?,
                ));
            }
            for edge in reader
                .relations_from(Next::reference(), &member)
                .map_err(HandlerExecutionDenial::new)?
            {
                links.push((
                    reader.mutation_target(edge.from())?,
                    reader.mutation_target(edge.to())?,
                ));
            }
        }
        members.push((key.clone(), reader.mutation_target(&member)?, owner));
    }
    Ok(Retirement {
        scope: creation::scope(reader)?,
        root: reader.mutation_target(&root)?,
        members,
        links,
        operands,
        head,
    })
}
pub fn graph<B, Root, Members>(
    writer: &mut CandidateWriter<'_, Schema, B>,
    decision: Retirement,
    retire_anchor: bool,
) -> Result<AnchorTarget, WorthQueryApplicationAttemptDenial>
where
    B: ApplicationMutationBinding<Schema>,
    Source: OperationDeletes<B::Operation>,
    Member: OperationDeletes<B::Operation>,
    OwnedBy: OperationReads<B::Operation> + OperationUnlinks<B::Operation>,
    Next: OperationReads<B::Operation> + OperationUnlinks<B::Operation>,
    Head: OperationReads<B::Operation> + OperationUnlinks<B::Operation>,
    Operand: OperationReads<B::Operation> + OperationUnlinks<B::Operation>,
    Root: WorthQueryApplicationOutputRole<
        Schema = Schema,
        Contract = B::Output,
        Entity = Source,
        Action = WorthQueryRetireOutput,
    >,
    Members: WorthQueryApplicationOutputRoleFamily<
        Schema = Schema,
        Contract = B::Output,
        Entity = Member,
    >,
{
    let root = writer.projected_entity(&decision.root)?;
    if let Some(head) = &decision.head {
        let head = writer.projected_entity(head)?;
        writer.unlink(Head::reference(), &root, &head)?;
    }
    for (from, to) in decision.operands {
        let from = writer.projected_entity(&from)?;
        let to = writer.projected_entity(&to)?;
        writer.unlink(Operand::reference(), &from, &to)?;
    }
    for (from, to) in decision.links {
        let from = writer.projected_entity(&from)?;
        let to = writer.projected_entity(&to)?;
        writer.unlink(Next::reference(), &from, &to)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for (index, (key, target, owner)) in decision.members.into_iter().enumerate() {
        let member = writer.projected_entity(&target)?;
        if seen.insert(key.clone()) {
            let owner = writer.projected_entity(
                &owner.expect("first member occurrence retains its actual observed owner"),
            )?;
            writer.unlink(OwnedBy::reference(), &member, &owner)?;
            writer.delete_entity(Member::reference(), &member)?;
            writer.retire_member::<Members>(&key, &member)?;
        } else {
            writer.retire_member::<Members>(&format!("repeated-{index}:{key}"), &member)?;
        }
    }
    if retire_anchor {
        writer.delete_entity(Source::reference(), &root)?;
        writer.retire_output::<Root>(&root)?;
    }
    Ok(decision.scope)
}
impl OperationHandler<Schema, RetireBinding> for Handler {
    fn decide(
        &self,
        input: &Retire,
        reader: &mut DecisionReader<'_, '_, '_, Schema, RetireBinding>,
    ) -> Result<Retirement, HandlerFailure<edit::Denial>> {
        if input
            .replacement
            .as_ref()
            .is_some_and(|image| !creation::valid(image))
        {
            return Err(HandlerFailure::Domain(edit::Denial::InvalidSourceGraph));
        }
        match observe(reader, input) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Retire,
        target: Retirement,
        writer: &mut CandidateWriter<'_, Schema, RetireBinding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        let result = (|| {
            let scope = graph::<_, Retired, RetiredMembers>(writer, target, !self.retain_anchor)?;
            if let Some(image) = &input.replacement {
                creation::graph::<_, ReplacementCreated, ReplacementMembers>(
                    writer, &scope, image,
                )?;
            }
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
