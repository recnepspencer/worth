use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::fragment::select_field;
pub(crate) use worth_query_testkit_certification_canonical::facade::certification::application_graph::canonical_admission::retained_snapshot::*;

#[test]
fn retained_snapshot_multi_read_vetoes_swallowed_refusal_and_retries_at_original_pin() {
    let (host, authority) = host::install_with_projection(super::FUNDED_WORK);
    let runtime = host.program.runtime();
    let scope = request_scope();
    let completed = runtime
        .with_application_advancement(&scope, |phase| {
            authority.project(
                &phase,
                |reader| {
                    ["root", "child"].map(|name| {
                        reader
                            .resolve_entity(
                                select_field::<_, _, _, String, _, _>(
                                    StorageModel,
                                    Document,
                                    DocumentFacts,
                                    "DocumentIdentityField",
                                ),
                                name.to_owned(),
                            )
                            .unwrap()
                    })
                },
                ExecutionAllocationPolicy::SystemAllocation,
            )
        })
        .unwrap()
        .unwrap();
    let (identities, snapshot, _) = completed.into_parts();
    let pinned_version = snapshot.version();

    // Advance the real native source while the observation remains pinned.
    // This is an ordinary installed command, not a relabelled snapshot or an
    // edited checkpoint. The later reads must still see the original counter.
    super::assert_committed(host::advance(&host, Reads::Root, 71_401), 1);
    assert_eq!(host::read(&host, "root").counter, 1);

    runtime
        .with_application_advancement(&scope, |phase| {
            let execution = phase
                .checked_execution_request_for(runtime.product_runtime())
                .unwrap();
            let run = |work, cancel_at_handoff| {
                opaque::reset();
                let first_read = Cell::new(false);
                let callback_returned = Cell::new(false);
                let cancellation = CancellationSource::new();
                let lease = execution
                    .in_scope(|parent| {
                        let parent = parent.expect("the native host lends its original lease");
                        parent
                            .child(LeaseRequest {
                                policy: ExecutionRequestPolicy::new(
                                    parent.policy().posture(),
                                    parent.policy().determinism(),
                                    ExecutionBudget::new(NonZeroUsize::MIN, Some(64 * 1024 * 1024), Some(work)),
                                ),
                                cancellation: cancellation.token(),
                                deadline: scope.deadline(),
                            })
                            .unwrap()
                    })
                    .unwrap();
                let request = ExecutionRequest::leased(&lease);
                let (result, report) = request
                    .run(ExecutionWorkCeiling::new(Some(work)), |_| {
                        snapshot.read_fields(&request, |reader| {
                            let first = reader
                                .field(&identities[0], select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(StorageModel, Document, DocumentFacts, "DocumentValueField"))
                                .expect("the first nested decode fits this native allowance")
                                .expect("the pinned source has its root value");
                            assert_eq!(first.0, super::value());
                            first_read.set(true);
                            // The opaque seed can swallow its callback refusal;
                            // the caller can also swallow the field error. The
                            // native completion owner must veto either case.
                            let second = reader
                                .field(&identities[1], select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(StorageModel, Document, DocumentFacts, "DocumentValueField"))
                                .ok()
                                .flatten();
                            if cancel_at_handoff {
                                cancellation.cancel();
                            }
                            callback_returned.set(true);
                            (first, second)
                        })
                    })
                    .expect("the real original execution scope ran the pinned read");
                (result, first_read.get(), callback_returned.get(), report)
            };

            // The first real read certifies the stored bytes. Measure the warm
            // path used by the following narrowed request, on the same pin.
            assert!(run(super::FUNDED_WORK, false).0.is_ok());
            let (funded, first, returned, report) = run(super::FUNDED_WORK, false);
            let (root, child) = funded.expect("funded cumulative retained reads complete");
            assert!(first && returned);
            assert_eq!(root.0, super::value());
            assert_eq!(child.unwrap().0, super::value());
            assert_eq!(opaque::ignored_refusals(), 0);

            let worth_foundational::facade::AspectValue::String(
                wire,
            ) = super::binding::NestedBinding::encode(&opaque::SwallowingValue(super::value())).unwrap()
            else { panic!("the installed canonical value uses a string carrier"); };
            let wire = wire.raw_text().expect("canonical string carrier is textual");
            // The carried seal removes the canonical comparison. Subtract only
            // half a wire from the real native bill to reach the final nested
            // seed; independent assertions require the first read and a genuine
            // swallowed callback refusal rather than accepting a lookup stop.
            let narrow_work = report.charged_work()
                .checked_sub(u64::try_from(wire.len() / 2).unwrap()).unwrap();
            // The later cancellation cannot replace the seed's first refusal.
            let (refused, first, returned, _) = run(narrow_work, true);
            let refused = refused.expect_err("swallowed second decode cannot publish output");
            assert!(first && returned);
            assert!(
                opaque::ignored_refusals() > 0,
                "the actual nested seed swallowed the real native refusal; funded={}, narrow={narrow_work}, wire={}", report.charged_work(), wire.len()
            );
            assert_eq!(
                refused.kind(),
                WorthQueryInvariantProjectionDenialKind::ExecutionRequest(
                    worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkExhausted
                )
            );

            let (cancelled, first, returned, _) = run(super::FUNDED_WORK, true);
            assert!(first && returned);
            assert_eq!(
                cancelled
                    .expect_err("late cancellation vetoes the completed callback")
                    .kind(),
                // The final handoff reports the original request's own stop.
                WorthQueryInvariantProjectionDenialKind::ExecutionRequest(
                    worth_relational::facade::transactions::RelationalExecutionDenialCause::Cancelled
                )
            );

            let (retried, first, returned, _) = run(super::FUNDED_WORK, false);
            let (root, child) = retried.expect("a fresh request reuses the same native pin");
            assert!(first && returned);
            assert_eq!(root.0, super::value());
            assert_eq!(child.unwrap().0, super::value());
            assert_eq!(snapshot.version(), pinned_version);
            assert_eq!(
                snapshot
                    .field(&execution, &identities[0], select_field::<_, _, _, u64, _, _>(StorageModel, Document, DocumentFacts, "CounterField"))
                    .unwrap(),
                Some(0),
                "the native retained pin keeps its old value after a committed source edit"
            );
        })
        .unwrap();
}
