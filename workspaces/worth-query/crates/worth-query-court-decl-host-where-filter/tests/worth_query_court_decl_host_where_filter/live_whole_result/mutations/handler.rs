//! Decides and applies live board edits through the operation's typed access.

use super::*;

impl OperationHandler<Schema, MutateBinding> for MutateHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &MutateLiveBoard,
        reader: &mut DecisionReader<'_, '_, '_, Schema, MutateBinding>,
    ) -> Result<Plan, HandlerFailure<Denied>> {
        let project = reader.scope().clone();
        let plan = (|| -> Result<Option<Plan>, HandlerExecutionDenial> {
            reader.field(
                &project,
                select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            )?;
            if matches!(input.op, 8 | 9) {
                reader
                    .reader()
                    .require_decision_entity(&project, Project::reference())
                    .map_err(HandlerExecutionDenial::new)?;
            }
            match input.op {
                8 => Ok(Some(Plan::CreateTask(reader.mutation_target(&project)?))),
                6 => {
                    let Some(grant) = reader.resolve_optional_entity(
                        select_field::<_, _, _, String, _, _>(
                            Board,
                            BoardGrant,
                            BoardGrantFacts,
                            "GrantIdentity",
                        ),
                        input.text.clone(),
                    )?
                    else {
                        return Ok(None);
                    };
                    reader.field(
                        &grant,
                        select_field::<_, _, _, u64, _, _>(
                            Board,
                            BoardGrant,
                            BoardGrantFacts,
                            "GrantStatus",
                        ),
                    )?;
                    Ok(Some(Plan::SetGrantStatus(
                        reader.mutation_target(&grant)?,
                        input.other,
                    )))
                }
                7 => {
                    let Some(mapping) = reader.resolve_optional_entity(
                        select_field::<
                            _,
                            _,
                            _,
                            <ExternalIdentityField as RecordSelection>::Value,
                            _,
                            _,
                        >(
                            Board,
                            ExternalMapping,
                            ExternalIdentity,
                            "ExternalIdentityField",
                        ),
                        operator_identity(),
                    )?
                    else {
                        return Ok(None);
                    };
                    reader.field(
                        &mapping,
                        select_field::<_, _, _, <MappingStatus as RecordSelection>::Value, _, _>(
                            Board,
                            ExternalMapping,
                            ExternalIdentity,
                            "MappingStatus",
                        ),
                    )?;
                    let status = if input.other == 1 {
                        WorthQueryPrincipalMappingStatus::Enabled
                    } else {
                        WorthQueryPrincipalMappingStatus::Disabled
                    };
                    Ok(Some(Plan::SetPrincipalStatus(
                        reader.mutation_target(&mapping)?,
                        status,
                    )))
                }
                _ => {
                    let Some(task) = reader.resolve_optional_entity(
                        select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
                        input.task,
                    )?
                    else {
                        return Ok(None);
                    };
                    match input.op {
                        0 => {
                            reader.field(
                                &task,
                                select_field::<_, _, _, String, _, _>(
                                    Board, Task, TaskFacts, "Status",
                                ),
                            )?;
                            Ok(Some(Plan::SetStatus(
                                reader.mutation_target(&task)?,
                                input.text.clone(),
                            )))
                        }
                        1 => {
                            reader.field(
                                &task,
                                select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
                                    Board, Task, TaskFacts, "Due",
                                ),
                            )?;
                            let due = (input.due_days >= 0).then(|| date(input.due_days));
                            Ok(Some(Plan::SetDue(reader.mutation_target(&task)?, due)))
                        }
                        2 => {
                            let Some(other) = reader.resolve_optional_entity(
                                select_field::<_, _, _, u64, _, _>(
                                    Board, Task, TaskFacts, "TaskKey",
                                ),
                                input.other,
                            )?
                            else {
                                return Ok(None);
                            };
                            let already = reader
                                .relations_from(BlockedBy::reference(), &task)
                                .map_err(HandlerExecutionDenial::new)?
                                .into_iter()
                                .any(|rel| rel.to().entity_id() == other.entity_id());
                            if already {
                                return Ok(Some(Plan::Noop));
                            }
                            Ok(Some(Plan::Link(
                                reader.mutation_target(&task)?,
                                reader.mutation_target(&other)?,
                            )))
                        }
                        3 => {
                            let Some(other) = reader.resolve_optional_entity(
                                select_field::<_, _, _, u64, _, _>(
                                    Board, Task, TaskFacts, "TaskKey",
                                ),
                                input.other,
                            )?
                            else {
                                return Ok(None);
                            };
                            let exists = reader
                                .relations_from(BlockedBy::reference(), &task)
                                .map_err(HandlerExecutionDenial::new)?
                                .into_iter()
                                .any(|rel| rel.to().entity_id() == other.entity_id());
                            if exists {
                                return Ok(Some(Plan::Unlink(
                                    reader.mutation_target(&task)?,
                                    reader.mutation_target(&other)?,
                                )));
                            }
                            Ok(Some(Plan::Noop))
                        }
                        4 => {
                            reader.field(
                                &task,
                                select_field::<_, _, _, String, _, _>(
                                    Board, Task, TaskFacts, "Title",
                                ),
                            )?;
                            Ok(Some(Plan::SetTitle(
                                reader.mutation_target(&task)?,
                                input.text.clone(),
                            )))
                        }
                        5 => {
                            reader.field(
                                &task,
                                select_field::<_, _, _, String, _, _>(
                                    Board, Task, TaskFacts, "Notes",
                                ),
                            )?;
                            Ok(Some(Plan::SetNotes(
                                reader.mutation_target(&task)?,
                                input.text.clone(),
                            )))
                        }
                        9 => {
                            reader
                                .reader()
                                .require_decision_entity(&task, Task::reference())
                                .map_err(HandlerExecutionDenial::new)?;
                            reader
                                .reader()
                                .require_decision_relation(Contains::reference(), &project, &task)
                                .map_err(HandlerExecutionDenial::new)?;
                            Ok(Some(Plan::DeleteTask(
                                reader.mutation_target(&project)?,
                                reader.mutation_target(&task)?,
                            )))
                        }
                        _ => Ok(Some(Plan::Noop)),
                    }
                }
            }
        })();
        match plan {
            Ok(Some(plan)) => Ok(plan),
            Ok(None) => Err(HandlerFailure::Domain(Denied::MissingEntity)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &MutateLiveBoard,
        plan: Plan,
        writer: &mut CandidateWriter<'_, Schema, MutateBinding>,
    ) -> Result<Mutated, HandlerFailure<Denied>> {
        let effect = match plan {
            Plan::SetStatus(target, status) => writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|task| {
                    writer
                        .write_field(
                            &task,
                            select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
                            status,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::SetDue(target, due) => writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|task| {
                    writer
                        .write_optional_field(
                            &task,
                            select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
                                Board, Task, TaskFacts, "Due",
                            ),
                            due,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::Link(from, to) => writer
                .projected_entity(&from)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|from_h| {
                    let to_h = writer
                        .projected_entity(&to)
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .link(
                            BlockedBy::reference(),
                            format!("blocked-{}-{}", input.task, input.other),
                            &from_h,
                            &to_h,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::Unlink(from, to) => writer
                .projected_entity(&from)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|from_h| {
                    let to_h = writer
                        .projected_entity(&to)
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .unlink(BlockedBy::reference(), &from_h, &to_h)
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::SetTitle(target, title) => writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|task| {
                    writer
                        .write_field(
                            &task,
                            select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
                            title,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::SetNotes(target, notes) => writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|task| {
                    writer
                        .write_field(
                            &task,
                            select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Notes"),
                            notes,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::SetGrantStatus(target, status) => writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)
                .and_then(|grant| {
                    writer
                        .write_field(
                            &grant,
                            select_field::<_, _, _, u64, _, _>(
                                Board,
                                BoardGrant,
                                BoardGrantFacts,
                                "GrantStatus",
                            ),
                            status,
                        )
                        .map_err(HandlerExecutionDenial::new)
                }),
            Plan::SetPrincipalStatus(target, status) => {
                writer
                    .projected_entity(&target)
                    .map_err(HandlerExecutionDenial::new)
                    .and_then(|mapping| {
                        writer
                            .write_field(
                                &mapping,
                                select_field::<
                                    _,
                                    _,
                                    _,
                                    <MappingStatus as RecordSelection>::Value,
                                    _,
                                    _,
                                >(
                                    Board, ExternalMapping, ExternalIdentity, "MappingStatus"
                                ),
                                status,
                            )
                            .map_err(HandlerExecutionDenial::new)
                    })
            }
            Plan::CreateTask(project) => create_task(writer, &project, input),
            Plan::DeleteTask(project, task) => (|| {
                let project = writer
                    .projected_entity(&project)
                    .map_err(HandlerExecutionDenial::new)?;
                let task = writer
                    .projected_entity(&task)
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .unlink(Contains::reference(), &project, &task)
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .delete_entity(Task::reference(), &task)
                    .map_err(HandlerExecutionDenial::new)
            })(),
            Plan::Noop => Ok(()),
        };
        match effect {
            Ok(()) => Ok(Mutated),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
