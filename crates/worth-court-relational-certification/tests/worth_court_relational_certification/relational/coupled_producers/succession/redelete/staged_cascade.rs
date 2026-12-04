//! The chain retires an edge by deleting an endpoint before an authored stage.
use super::*;
use worth_dst::{DstRunner, Seed, Spec};

#[test]
fn retracted_pin_restores_a_cascaded_edge_beside_an_authored_stage_link() {
    let start =
        serde_json::json!({ "stageLinked": false, "restored": true, "stageVisible": false });
    let mut trace = Vec::with_capacity(256);
    for seed in 0..256 {
        let spec = Spec::new(Seed::new(seed), 1_700_000_000, 1);
        DstRunner::run(&spec, |_, run| {
            trace.push(retracted_cascade(run.rng().pick(&[false, true])));
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    }
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (index, rows) in trace.chunks(16).enumerate() {
            let states = std::iter::once(&start).chain(rows).collect::<Vec<_>>();
            let trace = serde_json::json!({ "#meta": { "format": "ITF" }, "states": states });
            std::fs::write(
                dir.join(format!("coupled_retraction_{index}.itf.json")),
                trace.to_string(),
            )
            .unwrap();
        }
    }
}

fn retracted_cascade(stage_linked: bool) -> serde_json::Value {
    use worth_relational::facade::transactions::RecordRef;

    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let world = world(execution, true);
    let prior = world.birth(execution, "owned", "owned-output");
    let (record, retired_link) = linked_record(&world, execution);
    let meaning = preserve_meaning(&prior);
    let observation = RefCell::new(None);

    let proposal = world
        .prepare_stages(
            execution,
            &[world.carrier],
            &assemble(|execution, candidate| {
                candidate.append_publication(
                    execution,
                    preserve(&world, &prior),
                    &none(),
                    vec![update(output(&prior), "first").push(delete(record))],
                )?;
                let stage_link = MutationIntent::Create(CreateIntent::Relation(RelationSpec {
                    partition_id: PartitionId::main(),
                    kind_id: LINK,
                    client_key: ClientKey::raw("stage-link"),
                    source: EntityReference::Existing(world.source),
                    target: EntityReference::Existing(world.carrier),
                    fields: AspectFieldPatch::default(),
                }));
                let stage = update(world.carrier, "stage-carrier");
                let stage = if stage_linked {
                    stage.push(stage_link)
                } else {
                    stage
                };
                candidate.append_authored_stage(execution, world.carrier, &none(), vec![stage])?;

                let read = |pin: &worth_relational::facade::runtime::RelationalPinnedRead<_>| {
                    pin.project_candidate()
                        .bounded_incoming_relations_of_kind(execution, world.carrier, LINK, None)
                        .unwrap()
                        .expect("no traversal quota")
                        .into_records()
                        .into_iter()
                        .map(|edge| edge.relation_id)
                        .collect::<std::collections::BTreeSet<_>>()
                };
                let current = read(&candidate.pin_source(execution)?);
                assert_eq!(current.len(), usize::from(stage_linked));
                assert!(!current.contains(&retired_link));

                let retracted = candidate.pin_chain(execution, 0)?;
                let writes = retracted.coupled_chain_overlay().unwrap().records();
                assert!(writes.contains(&RecordRef::Relation(retired_link)));
                assert!(writes.contains(&RecordRef::Entity(record)));
                assert!(!writes.contains(&RecordRef::Entity(world.carrier)));
                let retracted_edges = read(&retracted);
                let stage_visible = !current.is_empty() && current.is_subset(&retracted_edges);
                let restored = retracted_edges.contains(&retired_link);
                let expected = current.into_iter().chain([retired_link]).collect();
                assert_eq!(
                    retracted_edges, expected,
                    "restore the cascade and keep the stage link"
                );
                observation.replace(Some(serde_json::json!({
                "stageLinked": stage_linked, "restored": restored, "stageVisible": stage_visible,
            })));

                successor(
                    execution,
                    candidate,
                    preserve(&world, &prior),
                    vec![update(output(&prior), "successor")],
                )
            }),
        )
        .unwrap();
    let _ = committed(&world, execution, proposal, &meaning);
    assert_eq!(
        links_into_carrier(&world, execution).len(),
        1 + usize::from(stage_linked)
    );
    assert_eq!(
        reads(&world, execution, (record, retired_link)),
        (true, true)
    );
    observation.into_inner().expect("retracted observation")
}
