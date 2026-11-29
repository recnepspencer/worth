use super::*;

impl OperationHandler<Schema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Decision, HandlerFailure<Denial>> {
        let result = (|| {
            let root = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"),
                if input.mode == 19 {
                    String::from_utf8(input.reference.clone()).unwrap()
                } else if input.mode == 16 {
                    "created".into()
                } else {
                    "record".into()
                },
            )?;
            if input.mode == 15 {
                let mut stopped = false;
                for _ in 0..64 {
                    match reader.content(&root, samples()) {
                        Ok(Some(_)) => {}
                        Err(ContentReadDenial::Admission(
                            WorthQueryValueDecodeDenial::ContentProjectionWorkExceeded,
                        )) => {
                            stopped = true;
                            break;
                        }
                        other => panic!("an exhausted content read cannot become absence or another value: {other:?}"),
                    }
                }
                assert!(
                    stopped,
                    "the declared projection bound must stop repeated content reads"
                );
            }
            let before = if matches!(input.mode, 30 | 31) {
                None
            } else {
                reader
                    .content(&root, samples())
                    .map_err(HandlerExecutionDenial::new)?
                    .map(|content| (content.identity(), content.payload().to_vec()))
            };
            let optional = reader
                .content(
                    &root,
                    content_field(
                        select_field::<_, _, _, <OptionalValues as RecordSelection>::Value, _, _>(
                            ContentModel,
                            Record,
                            Samples,
                            "OptionalValues",
                        ),
                        codec::GridFormat,
                    ),
                )
                .map_err(HandlerExecutionDenial::new)?
                .map(|content| content.identity());
            let _unbound = reader.field(
                &root,
                select_field::<_, _, _, <UnboundValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "UnboundValues",
                ),
            )?;
            let other = reader
                .field(
                    &root,
                    select_field::<_, _, _, <OtherValues as RecordSelection>::Value, _, _>(
                        ContentModel,
                        Record,
                        OtherSamples,
                        "OtherValues",
                    ),
                )?
                .map(|value| value.0);
            let version = reader
                .field(
                    &root,
                    select_field::<_, _, _, <VersionedValues as RecordSelection>::Value, _, _>(
                        ContentModel,
                        Record,
                        VersionedSamples,
                        "VersionedValues",
                    ),
                )?
                .map(|value| value.0);
            if input.mode == 6 {
                let _refused = reader.content(
                    &root,
                    content_field(
                        select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                            ContentModel,
                            Record,
                            Samples,
                            "Values",
                        ),
                        codec::Impostor,
                    ),
                );
            }
            Ok(Decision {
                target: reader.mutation_target(&root)?,
                before,
                other,
                version,
                optional,
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn prepare_decision(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> WorthQueryDecisionPlan<Decision, Denial> {
        if !matches!(input.mode, 30 | 31) {
            return WorthQueryDecisionPlan::immediate(HandlerResult::from_result(self.decide(input, reader)));
        }
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"),
            "record".to_owned(),
        ) {
            Ok(root) => root,
            Err(cause) => return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(cause)),
        };
        let prepared = self.computation.prepare(
            reader,
            &readers::computation::ReadInput {
                entity: root,
                impostor: input.mode == 31,
            },
        );
        let decided = HandlerResult::from_result(self.decide(input, reader));
        match prepared {
            Ok(prepared) => prepared.into_decision_plan(move |completed| match (completed, decided) {
                (Ok(completed), HandlerResult::Completed(mut decision)) => {
                    decision.before = completed.complete().unwrap();
                    HandlerResult::Completed(decision)
                }
                (Err(cause), _) => HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause)),
                (_, other) => other,
            }),
            Err(cause) => {
                WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause)))
            }
        }
    }
    fn build_candidate(
        &self,
        input: &Edit,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Edited, HandlerFailure<Denial>> {
        let result = (|| {
            let target = writer
                .projected_entity(&decision.target)
                .map_err(HandlerExecutionDenial::new)?;
            // A small operation input reaches Native's own frame bound, rather
            // than exhausting unrelated structured-input serialization first.
            let generated;
            let values = if input.mode == 20 {
                let [count] = input.samples.as_slice() else {
                    panic!("exact count stimulus")
                };
                generated = vec![0; usize::try_from(*count).expect("nonnegative court count")];
                &generated
            } else {
                &input.samples
            };
            let grid = codec::Grid {
                rows: 1,
                columns: values.len().try_into().expect("bounded court dimensions"),
                samples: values.clone(),
                corrupt_result: input.mode == 8,
                swallow_sink_refusal: input.mode == 9,
                cancel_during_encoding: if input.mode == 14 {
                    self.cancellation.clone()
                } else {
                    None
                },
            };
            match input.mode {
                savepoint_content::MODE => {
                    savepoint_content::stage(writer, &target);
                }
                0 | 8 | 9 | 14 | 19 | 20 => writer
                    .write_content(&target, samples(), &grid)
                    .map_err(HandlerExecutionDenial::new)?,
                18 => {
                    let key = String::from_utf8(input.reference.clone()).unwrap();
                    let child = writer
                        .create_entity_in_context(
                            &target,
                            Record::reference(),
                            WorthQueryApplicationEntityKey::new(&key).unwrap(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_field(
                            &child,
                            select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"),
                            key.clone(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_content(&child, samples(), &grid)
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .link(ContainsSamples::reference(), key, &target, &child)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                1 => {
                    let new = writer
                        .create_entity(
                            Record::reference(),
                            WorthQueryApplicationEntityKey::new("created").unwrap(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_field(
                            &new,
                            select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"),
                            "created".to_owned(),
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_content(&new, samples(), &grid)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                2 | 17 => {
                    let identity = ContentRefId(
                        input
                            .reference
                            .as_slice()
                            .try_into()
                            .expect("court reference has exact width"),
                    );
                    if input.mode == 17 {
                        writer
                            .write_optional_field(
                                &target,
                                select_field::<_, _, _, <UnboundValues as RecordSelection>::Value, _, _>(
                                    ContentModel,
                                    Record,
                                    Samples,
                                    "UnboundValues",
                                ),
                                Some(identity),
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                    } else {
                        writer
                            .write_field(
                                &target,
                                select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                                    ContentModel,
                                    Record,
                                    Samples,
                                    "Values",
                                ),
                                BoundReference::new(identity),
                            )
                            .map_err(HandlerExecutionDenial::new)?;
                    }
                }
                3 => {
                    let _refused = writer.write_content(&target, samples(), &grid);
                }
                4 => writer
                    .write_content(
                        &target,
                        content_field(
                            select_field::<_, _, _, <OtherValues as RecordSelection>::Value, _, _>(
                                ContentModel,
                                Record,
                                OtherSamples,
                                "OtherValues",
                            ),
                            codec::OtherGrid,
                        ),
                        &grid,
                    )
                    .map_err(HandlerExecutionDenial::new)?,
                5 => writer
                    .write_content(
                        &target,
                        content_field(
                            select_field::<_, _, _, <VersionedValues as RecordSelection>::Value, _, _>(
                                ContentModel,
                                Record,
                                VersionedSamples,
                                "VersionedValues",
                            ),
                            codec::GridV2,
                        ),
                        &grid,
                    )
                    .map_err(HandlerExecutionDenial::new)?,
                7 => {
                    let _refused = writer.write_content(
                        &target,
                        content_field(
                            select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                                ContentModel,
                                Record,
                                Samples,
                                "Values",
                            ),
                            codec::Impostor,
                        ),
                        &grid,
                    );
                }
                11 => writer
                    .remove_aspect(&target, Samples::reference())
                    .map_err(HandlerExecutionDenial::new)?,
                12 => writer
                    .write_content(
                        &target,
                        content_field(
                            select_field::<_, _, _, <OptionalValues as RecordSelection>::Value, _, _>(
                                ContentModel,
                                Record,
                                Samples,
                                "OptionalValues",
                            ),
                            codec::GridFormat,
                        ),
                        &grid,
                    )
                    .map_err(HandlerExecutionDenial::new)?,
                13 => writer
                    .write_optional_field(
                        &target,
                        select_field::<_, _, _, <OptionalValues as RecordSelection>::Value, _, _>(
                            ContentModel,
                            Record,
                            Samples,
                            "OptionalValues",
                        ),
                        None,
                    )
                    .map_err(HandlerExecutionDenial::new)?,
                _ => return Ok(()),
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(Edited {
                before: decision.before,
                other: decision.other,
                version: decision.version,
                optional: decision.optional,
            }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
