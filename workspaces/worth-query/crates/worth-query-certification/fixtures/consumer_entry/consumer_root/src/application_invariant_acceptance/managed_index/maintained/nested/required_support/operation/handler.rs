//! Ordinary typed observations and output authoring supply actual manifest custody.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub struct Handler;
impl<B> OperationHandler<Catalog, B> for Handler
where
    B: ApplicationMutationBinding<
        Catalog,
        Input = Generate,
        Operation = GenerateItem,
        Decision = Decision,
        Result = Generated,
        Denial = Denial,
        Output = Outputs,
    >,
{
    fn decide(
        &self,
        _input: &Generate,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, B>,
    ) -> Result<Decision, HandlerFailure<Denial>> {
        (|| {
            let a = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                "D".to_owned(),
            )?;
            Ok(Decision {
                a: reader.mutation_target(&a)?,
            })
        })()
    }
    fn build_candidate(
        &self,
        input: &Generate,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Catalog, B>,
    ) -> Result<Generated, HandlerFailure<Denial>> {
        let result = (|| {
            let a = writer
                .projected_entity(&decision.a)
                .map_err(HandlerExecutionDenial::new)?;
            let item = writer
                .create_entity_in_context(
                    &a,
                    Item::reference(),
                    WorthQueryApplicationEntityKey::new(&input.identity).unwrap(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &item,
                    select_field::<_, _, _, String, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemIdentity",
                    ),
                    input.identity.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &item,
                    select_field::<_, _, _, CatalogName, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemName",
                    ),
                    input.name.clone().into(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &item,
                    select_field::<_, _, _, bool, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemEnabled",
                    ),
                    true,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Contains::reference(),
                    &format!("{}-D", input.identity),
                    &a,
                    &item,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .create_output::<ItemOutput>(&item)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(Generated)
        })();
        match result {
            Ok(result) => Ok(result),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
