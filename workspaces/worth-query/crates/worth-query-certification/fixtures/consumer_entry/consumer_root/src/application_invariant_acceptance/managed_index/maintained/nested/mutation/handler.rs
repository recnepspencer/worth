//! Schema-bound fixture for managed_index::maintained::nested::mutation.
//! The ordinary handler observes the original field and publishes through its writer.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub struct Handler;
impl<B> OperationHandler<Catalog, B> for Handler
where
    B: ApplicationMutationBinding<
        Catalog,
        Input = Rename,
        Operation = RenameItem,
        Decision = WorthQueryInvariantMutationTarget<Catalog, Item>,
        Result = Renamed,
        Denial = Denial,
    >,
{
    fn decide(
        &self,
        input: &Rename,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, B>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Item>, HandlerFailure<Denial>> {
        let mut observe = || -> Result<_, HandlerExecutionDenial> {
            let item = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemIdentity",
                ),
                input.item.clone(),
            )?;
            if reader
                .field(
                    &item,
                    select_field::<_, _, _, CatalogName, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemName",
                    ),
                )?
                .is_none()
            {
                return Ok(None);
            }
            reader.mutation_target(&item).map(Some)
        };
        match observe() {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::MissingName)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Rename,
        target: WorthQueryInvariantMutationTarget<Catalog, Item>,
        writer: &mut CandidateWriter<'_, Catalog, B>,
    ) -> Result<Renamed, HandlerFailure<Denial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let item = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &item,
                    select_field::<_, _, _, CatalogName, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemName",
                    ),
                    input.replacement.clone().into(),
                )
                .map_err(HandlerExecutionDenial::new)
        };
        match apply() {
            Ok(()) => Ok(Renamed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
