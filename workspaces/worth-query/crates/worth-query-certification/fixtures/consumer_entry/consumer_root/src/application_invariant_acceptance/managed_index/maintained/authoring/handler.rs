//! Ordinary observed targets and candidate writer construction, with no raw identities.
use super::*;

pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        edit: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> HandlerResult<Decision, Denial> {
        if let Edit::Items { items, .. } = edit
            && (items.is_empty() || items.len() > MAX_ITEMS_PER_BATCH)
        {
            return HandlerResult::DomainDenied(Denial::InvalidBatch);
        }
        let result = (|| {
            super::super::peer_scope::stage_probe(reader)?;
            let scope = match edit {
                Edit::Directory { .. } | Edit::GrantedDirectory { .. } => "catalog",
                Edit::RetireDirectory { directory }
                | Edit::UngrantDirectory { directory }
                | Edit::Note { directory, .. } => directory,
                Edit::Item { directory, .. }
                | Edit::Items { directory, .. }
                | Edit::Share { directory, .. }
                | Edit::RetireItem { directory, .. } => directory,
                Edit::SetEnabled { directory, .. } => directory,
            };
            let directory = reader
                .resolve_entity(DirectoryIdentity::at("DirectoryIdentity"), scope.to_owned())?;
            reader
                .reader()
                .require_decision_entity(&directory, Directory::reference())
                .map_err(HandlerExecutionDenial::new)?;
            if matches!(edit, Edit::Note { .. }) {
                reader.field(&directory, DirectoryNote::at("DirectoryNote"))?;
            }
            if matches!(edit, Edit::UngrantDirectory { .. }) {
                reader
                    .relations_to(GrantResource::reference(), &directory)
                    .map_err(HandlerExecutionDenial::new)?;
            }
            let directory = reader.mutation_target(&directory)?;
            let item = if let Edit::Share { item, .. }
            | Edit::RetireItem { item, .. }
            | Edit::SetEnabled { item, .. } = edit
            {
                let item = reader.resolve_entity(ItemIdentity::at("ItemIdentity"), item.clone())?;
                reader
                    .reader()
                    .require_decision_entity(&item, Item::reference())
                    .map_err(HandlerExecutionDenial::new)?;
                if matches!(edit, Edit::SetEnabled { .. }) {
                    reader.field(&item, ItemEnabled::at("ItemEnabled"))?;
                }
                Some(reader.mutation_target(&item)?)
            } else {
                None
            };
            let grant = if matches!(
                edit,
                Edit::GrantedDirectory { .. } | Edit::UngrantDirectory { .. }
            ) {
                let grant = reader.resolve_entity(
                    GrantIdentity::at("GrantIdentity"),
                    "watch-access".to_owned(),
                )?;
                reader
                    .reader()
                    .require_decision_entity(&grant, BoxGrant::reference())
                    .map_err(HandlerExecutionDenial::new)?;
                Some(reader.mutation_target(&grant)?)
            } else {
                None
            };
            Ok(Decision {
                directory,
                item,
                grant,
            })
        })();
        match result {
            Ok(value) => HandlerResult::Completed(value),
            Err(cause) => HandlerResult::ExecutionDenied(cause),
        }
    }
    fn build_candidate(
        &self,
        edit: &Edit,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> HandlerResult<Changed, Denial> {
        let result = (|| {
            let directory = writer
                .projected_entity(&decision.directory)
                .map_err(HandlerExecutionDenial::new)?;
            match edit {
                Edit::SetEnabled { enabled, .. } => {
                    let item = writer
                        .projected_entity(
                            decision
                                .item
                                .as_ref()
                                .expect("enabled edit observes its actual item"),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .write_field(&item, ItemEnabled::at("ItemEnabled"), *enabled)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                Edit::Note { note, .. } => {
                    writer
                        .write_field(&directory, DirectoryNote::at("DirectoryNote"), note.clone())
                        .map_err(HandlerExecutionDenial::new)?;
                }
                Edit::UngrantDirectory { .. } => {
                    let grant = writer
                        .projected_entity(decision.grant.as_ref().expect("resolved grant"))
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .unlink(GrantResource::reference(), &grant, &directory)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                Edit::RetireDirectory { .. } => {
                    writer
                        .delete_entity(Directory::reference(), &directory)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                Edit::Directory { identity } | Edit::GrantedDirectory { identity } => {
                    let created = writer
                        .create_entity_in_context(
                            &directory,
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
                            &directory,
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_field(
                            &created,
                            DirectoryIdentity::at("DirectoryIdentity"),
                            identity.clone(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_field(
                            &created,
                            DirectoryNote::at("DirectoryNote"),
                            String::new(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    if let Some(grant) = &decision.grant {
                        let grant = writer
                            .projected_entity(grant)
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .link(
                                GrantResource::reference(),
                                format!("watch-grant-{identity}"),
                                &grant,
                                &created,
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                    }
                }
                Edit::Item { directory: key, .. } | Edit::Items { directory: key, .. } => {
                    let one = if let Edit::Item { identity, name, .. } = edit {
                        Some((identity, name))
                    } else {
                        None
                    };
                    let many = if let Edit::Items { items, .. } = edit {
                        items.as_slice()
                    } else {
                        &[]
                    };
                    for (identity, name) in one
                        .into_iter()
                        .chain(many.iter().map(|item| (&item.identity, &item.name)))
                    {
                        let created = writer
                            .create_entity_in_context(
                                &directory,
                                Item::reference(),
                                WorthQueryApplicationEntityKey::new(identity)
                                    .map_err(HandlerExecutionDenial::new)?,
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .initialize_field(
                                &created,
                                ItemIdentity::at("ItemIdentity"),
                                identity.clone(),
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .initialize_field(
                                &created,
                                ItemName::at("ItemName"),
                                name.clone().into(),
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .initialize_field(&created, ItemEnabled::at("ItemEnabled"), true)
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .initialize_field(
                                &created,
                                bounds::ItemBounds::at("ItemBounds"),
                                bounds::Coordinates::new(0, 0, 0, 0),
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                        writer
                            .link(
                                Contains::reference(),
                                format!("{key}-{identity}"),
                                &directory,
                                &created,
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                        if super::super::ordered_decision::SEED_ENTRY.get() {
                            writer
                                .link(
                                    Entries::reference(),
                                    format!("ordered-{identity}"),
                                    &directory,
                                    &created,
                                )
                                .map_err(HandlerExecutionDenial::new)?;
                        }
                    }
                }
                Edit::RetireItem { .. } => {
                    let target = writer
                        .projected_entity(
                            decision
                                .item
                                .as_ref()
                                .expect("retirement observes its actual item"),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .delete_entity(Item::reference(), &target)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                Edit::Share {
                    directory: key,
                    item,
                } => {
                    let target = writer
                        .projected_entity(
                            decision
                                .item
                                .as_ref()
                                .expect("Share observes its actual item"),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .link(
                            Contains::reference(),
                            format!("{key}-{item}"),
                            &directory,
                            &target,
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                }
            }
            Ok(Changed)
        })();
        match result {
            Ok(value) => HandlerResult::Completed(value),
            Err(cause) => HandlerResult::ExecutionDenied(cause),
        }
    }
}
