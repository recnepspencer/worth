//! Ordinary typed observations and output authoring supply actual manifest custody.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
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
        input: &Generate,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, B>,
    ) -> Result<Decision, HandlerFailure<Denial>> {
        if let Err(cause) = super::super::super::peer_scope::trigger(reader) {
            return Err(HandlerFailure::Execution(cause));
        }
        if let Err(cause) = super::super::super::peer_scope::probe(reader, &input.directory) {
            return Err(HandlerFailure::Execution(cause));
        }
        (|| {
            let a = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                input.directory.clone(),
            )?;
            let b = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                "B".to_owned(),
            )?;
            Ok(Decision {
                a: reader.mutation_target(&a)?,
                b: reader.mutation_target(&b)?,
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
            let b = writer
                .projected_entity(&decision.b)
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
                .initialize_field(
                    &item,
                    select_field::<_, _, _, <bounds::ItemBounds as RecordSelection>::Value, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemBounds",
                    ),
                    bounds::Coordinates::new(0, 0, 0, 0),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Contains::reference(),
                    &format!("{}-A", input.identity),
                    &a,
                    &item,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Contains::reference(),
                    &format!("{}-B", input.identity),
                    &b,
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
