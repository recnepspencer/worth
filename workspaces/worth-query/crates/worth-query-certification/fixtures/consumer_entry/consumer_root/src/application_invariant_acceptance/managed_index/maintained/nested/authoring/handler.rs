//! Decide through real current observations; construct only through the writer.
use super::*;
type Reader<'a, 'b, 'c, B> = DecisionReader<'a, 'b, 'c, Catalog, B>;
pub struct Handler;
impl<B> OperationHandler<Catalog, B> for Handler
where
    B: ApplicationMutationBinding<
        Catalog,
        Input = Edit,
        Operation = EditGraph,
        Decision = Decision,
        Result = Changed,
        Denial = Denial,
        Output = NoApplicationMutationOutputs,
    >,
{
    fn decide(
        &self,
        input: &Edit,
        reader: &mut Reader<'_, '_, '_, B>,
    ) -> Result<Decision, HandlerFailure<Denial>> {
        let result = (|| {
            Ok(match input {
                Edit::Directory { .. } => Decision::Directory(directory(reader, "catalog")?),
                Edit::Item { directory: key, .. } => Decision::Directory(directory(reader, key)?),
                Edit::Name { item: key, .. }
                | Edit::Badge { item: key, .. }
                | Edit::Enabled { item: key, .. }
                | Edit::Retire { item: key } => Decision::Item(item(reader, key)?),
                Edit::Share {
                    directory: key,
                    item: member,
                } => Decision::Share(directory(reader, key)?, item(reader, member)?),
                Edit::Link { from, to, .. } => {
                    Decision::Pair(item(reader, from)?, item(reader, to)?)
                }
                Edit::Unlink { from, to } => {
                    let source =
                        reader.resolve_entity(select_item_identity(), from.clone())?;
                    let endpoints = reader
                        .relations_from(Children::reference(), &source)
                        .map_err(HandlerExecutionDenial::new)?;
                    let mut target = None;
                    for edge in endpoints {
                        let endpoint = edge.into_to();
                        if reader
                            .field(&endpoint, select_item_identity())?
                            .as_ref()
                            == Some(to)
                        {
                            target = Some(reader.mutation_target(&endpoint)?);
                        }
                    }
                    let target =
                        target.ok_or_else(|| HandlerExecutionDenial::new(Denial::MissingEdge))?;
                    Decision::Pair(reader.mutation_target(&source)?, target)
                }
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Edit,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Catalog, B>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        match apply(input, decision, writer) {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
fn directory<B: ApplicationMutationBinding<Catalog, Operation = EditGraph>>(
    reader: &mut Reader<'_, '_, '_, B>,
    key: &str,
) -> Result<Target<Directory>, HandlerExecutionDenial> {
    let entity =
        reader.resolve_entity(select_directory_identity(), key.to_owned())?;
    reader
        .reader()
        .require_decision_entity(&entity, Directory::reference())
        .map_err(HandlerExecutionDenial::new)?;
    reader.mutation_target(&entity)
}
fn item<B: ApplicationMutationBinding<Catalog, Operation = EditGraph>>(
    reader: &mut Reader<'_, '_, '_, B>,
    key: &str,
) -> Result<Target<Item>, HandlerExecutionDenial> {
    let entity = reader.resolve_entity(select_item_identity(), key.to_owned())?;
    reader
        .reader()
        .require_decision_entity(&entity, Item::reference())
        .map_err(HandlerExecutionDenial::new)?;
    reader.field(&entity, select_item_name())?;
    reader.field(&entity, select_item_enabled())?;
    reader.field(&entity, select_badge_flag())?;
    reader.field(&entity, select_badge_detail())?;
    reader.mutation_target(&entity)
}
fn apply<B: ApplicationMutationBinding<Catalog, Operation = EditGraph>>(
    input: &Edit,
    decision: Decision,
    writer: &mut CandidateWriter<'_, Catalog, B>,
) -> Result<(), HandlerExecutionDenial> {
    match (input, decision) {
        (Edit::Directory { identity }, Decision::Directory(context)) => {
            let context = writer
                .projected_entity(&context)
                .map_err(HandlerExecutionDenial::new)?;
            let created = writer
                .create_entity_in_context(
                    &context,
                    Directory::reference(),
                    WorthQueryApplicationEntityKey::new(identity)
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Directory::parent(),
                    format!("{identity}-catalog-parent"),
                    &created,
                    &context,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &created,
                    select_directory_identity(),
                    identity.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
        }
        (
            Edit::Item {
                directory,
                identity,
                name,
                root,
                incarnation,
            },
            Decision::Directory(context),
        ) => {
            let context = writer
                .projected_entity(&context)
                .map_err(HandlerExecutionDenial::new)?;
            let created = writer
                .create_entity_in_context(
                    &context,
                    Item::reference(),
                    WorthQueryApplicationEntityKey::new(format!("{identity}-{incarnation}"))
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(&created, select_item_identity(), identity.clone())
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(&created, select_item_name(), name.clone().into())
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(&created, select_item_enabled(), true)
                .map_err(HandlerExecutionDenial::new)?;
            if *root {
                writer
                    .link(
                        Contains::reference(),
                        format!("{directory}-{identity}"),
                        &context,
                        &created,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
        }
        (Edit::Name { value, .. }, Decision::Item(target)) => {
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(&target, select_item_name(), value.clone().into())
                .map_err(HandlerExecutionDenial::new)?;
        }
        (Edit::Enabled { value, .. }, Decision::Item(target)) => {
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(&target, select_item_enabled(), *value)
                .map_err(HandlerExecutionDenial::new)?;
        }
        (Edit::Badge { value, .. }, Decision::Item(target)) => {
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            match value {
                Some((flag, detail)) => {
                    writer
                        .write_field(&target, select_badge_flag(), *flag)
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .write_optional_field(&target, select_badge_detail(), *detail)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                None => writer
                    .remove_aspect(&target, ItemBadge::reference())
                    .map_err(HandlerExecutionDenial::new)?,
            }
        }
        (Edit::Retire { .. }, Decision::Item(target)) => {
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .delete_entity(Item::reference(), &target)
                .map_err(HandlerExecutionDenial::new)?;
        }
        (Edit::Share { directory, item }, Decision::Share(context, target)) => {
            let context = writer
                .projected_entity(&context)
                .map_err(HandlerExecutionDenial::new)?;
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Contains::reference(),
                    format!("{directory}-{item}"),
                    &context,
                    &target,
                )
                .map_err(HandlerExecutionDenial::new)?;
        }
        (Edit::Link { from, to, edition }, Decision::Pair(source, target)) => {
            let source = writer
                .projected_entity(&source)
                .map_err(HandlerExecutionDenial::new)?;
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    Children::reference(),
                    format!("{from}-{to}-{edition}"),
                    &source,
                    &target,
                )
                .map_err(HandlerExecutionDenial::new)?;
        }
        (Edit::Unlink { .. }, Decision::Pair(source, target)) => {
            let source = writer
                .projected_entity(&source)
                .map_err(HandlerExecutionDenial::new)?;
            let target = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .unlink(Children::reference(), &source, &target)
                .map_err(HandlerExecutionDenial::new)?;
        }
        _ => unreachable!("the decision is bound to the unchanged authored input"),
    }
    Ok(())
}
