//! Seed the declared project, task, and authorization records.
use super::*;

macro_rules! entity_key {
    ($kind:literal, $key:expr) => {
        WorthQueryApplicationEntityKey::new(format!("{}-{}", $kind, $key)).unwrap()
    };
}

pub(super) fn seed_board(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<Schema>,
    tasks: &[TaskSeed],
    blocked_by: &[(u64, u64)],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let pb = installed
        .principal_binding(PrincipalBinding::reference())
        .unwrap();
    // Principal 1: subscriber (subject to grant revocation & principal disablement)
    graph.bind_principal(
        &pb,
        WorthQueryApplicationPrincipalKey::new("subscriber-1").unwrap(),
        1_u64,
        operator_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    // Principal 2: admin writer (can commit mutations even when subscriber-1 is revoked/disabled)
    graph.bind_principal(
        &pb,
        WorthQueryApplicationPrincipalKey::new("admin-2").unwrap(),
        2_u64,
        reviewer_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for proj in ["p1", "p2"] {
        let pstr = format!("project-{proj}");
        let gstr = format!("grant-{proj}");
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Project::reference(), entity_key!("p", proj))
                .field(
                    select_field::<_, _, _, String, _, _>(
                        Board,
                        Project,
                        ProjectFacts,
                        "ProjectKey",
                    ),
                    proj.to_owned(),
                ),
        )?;
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(BoardGrant::reference(), entity_key!("g", proj))
                .field(
                    select_field::<_, _, _, String, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantIdentity",
                    ),
                    gstr.clone(),
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantAction",
                    ),
                    1_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantPurpose",
                    ),
                    1_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantStatus",
                    ),
                    1_u64,
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantScope",
                    ),
                    proj.to_owned(),
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantNotBefore",
                    ),
                    0_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantNotAfter",
                    ),
                    u64::MAX / 2,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantDepth",
                    ),
                    0_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        Board,
                        BoardGrant,
                        BoardGrantFacts,
                        "GrantDisclosure",
                    ),
                    1_u64,
                ),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantee::reference(),
            format!("grantee-{proj}"),
            WorthQueryApplicationEntityKey::new("subscriber-1".to_owned()).unwrap(),
            entity_key!("g", proj),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantor::reference(),
            format!("grantor-{proj}"),
            WorthQueryApplicationEntityKey::new("admin-2".to_owned()).unwrap(),
            entity_key!("g", proj),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantResource::reference(),
            format!("resource-{proj}"),
            entity_key!("g", proj),
            entity_key!("p", proj),
        ))?;
        let _ = pstr;
    }
    for task in tasks {
        let mut seed =
            WorthQueryApplicationEntitySeed::new(Task::reference(), entity_key!("task", task.key))
                .field(
                    select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
                    task.key,
                )
                .field(
                    select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
                    task.title.clone(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
                    task.status.clone(),
                );
        if let Some(notes) = &task.notes {
            seed = seed.field(
                select_field::<_, _, _, String, _, _>(Board, Task, TaskNotes, "Notes"),
                notes.clone(),
            );
        }
        if let Some(days) = task.due_days {
            seed = seed.field(
                select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
                    Board, Task, TaskFacts, "Due",
                ),
                date(days),
            );
        }
        graph.bind_entity(seed)?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Contains::reference(),
            format!("contains-{}", task.key),
            entity_key!("p", &task.project),
            entity_key!("task", task.key),
        ))?;
    }
    for (idx, &(from, to)) in blocked_by.iter().enumerate() {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            BlockedBy::reference(),
            format!("blocked-{idx}-{from}-{to}"),
            entity_key!("task", from),
            entity_key!("task", to),
        ))?;
    }
    Ok(())
}
