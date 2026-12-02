//! Signal-changing steps select the same immutable point live and on reopen.
use super::super::owner_evidence::mixed_definition;
use super::*;

#[test]
fn signal_only_and_mixed_steps_restore_their_selected_points_on_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for mixed in [false, true] {
        let mut f = if mixed {
            Fixture::bridge_journal(&request)
        } else {
            Fixture::journal(&request)
        };
        let base = root(&mut f, &request);
        let signal_generation = |head: &ProductBranchObservation| {
            head.basis().signal_basis().observation().generation().get()
        };
        let native_target = |head: &ProductBranchObservation| {
            head.basis()
                .relational_basis()
                .descriptor()
                .reference()
                .target()
                .clone()
        };
        let (old_signal, old_native) = (signal_generation(&base), native_target(&base));
        let token = RuntimeWorldCancellationSource::new().token();
        let port = f.world.publication_port();
        let outcome = if mixed {
            let prepared = mixed_definition::prepare(&f, &request, &base, "next");
            mixed_definition::publish(&port, &request, prepared, &token)
        } else {
            let WorldOpenAttemptOutcome::Opened(opened) = port
                .prepare_query_publication_with_signal(
                    &request,
                    base.clone(),
                    f.recorder.program_source(&base),
                    None,
                    &token,
                    None,
                )
                .unwrap()
                .advance(&request)
            else {
                panic!("Signal open")
            };
            let prepared = opened.prepare_signal(&f.native, &request, None).unwrap();
            port.execute_durable_with_signal(request, prepared, &mut (), &token, |_| Ok(()))
        };
        let WorldDurablePublicationOutcome::Performed(done) = outcome else {
            panic!("Signal-changing publication: {outcome:?}");
        };
        drop(done.consume());
        let tip = head(&f);
        let (tip_signal, tip_native) = (signal_generation(&tip), native_target(&tip));
        assert_ne!(old_signal, tip_signal);
        assert_eq!(old_native != tip_native, mixed);
        let (base_commit, tip_commit) = (at(&base).0, at(&tip).0);
        let undone = step_to(&f, &request, &tip, base_commit).unwrap();
        assert_eq!(signal_generation(&undone), old_signal);
        owners_agree(&f, &undone);
        drop((base, tip, undone));
        let f = f.reopen(&request);
        let reopened = head(&f);
        assert_eq!(
            (at(&reopened).0, signal_generation(&reopened)),
            (base_commit, old_signal)
        );
        owners_agree(&f, &reopened);
        let redone = step_to(&f, &request, &reopened, tip_commit).unwrap();
        assert_eq!(signal_generation(&redone), tip_signal);
        owners_agree(&f, &redone);
        drop((reopened, redone));
        let f = f.reopen(&request);
        let reopened = head(&f);
        assert_eq!(
            (at(&reopened).0, signal_generation(&reopened)),
            (tip_commit, tip_signal)
        );
        owners_agree(&f, &reopened);
        drop(reopened);
        f.finish(&request);
    }
}

#[test]
fn a_fresh_signal_edit_can_commit_after_undo_and_cold_readmission() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let publish = |f: &Fixture, from: &ProductBranchObservation| {
        let token = RuntimeWorldCancellationSource::new().token();
        let port = f.world.publication_port();
        let WorldOpenAttemptOutcome::Opened(opened) = port
            .prepare_query_publication_with_signal(
                &request,
                from.clone(),
                f.recorder.program_source(from),
                None,
                &token,
                None,
            )
            .unwrap()
            .advance(&request)
        else {
            panic!("Signal open")
        };
        let prepared = opened.prepare_signal(&f.native, &request, None).unwrap();
        let outcome = port.execute_durable_with_signal(request, prepared, &mut (), &token, |tx| {
            tx.emit_event(());
            Ok(())
        });
        let WorldDurablePublicationOutcome::Performed(done) = outcome else {
            panic!("Signal edit from the selected point: {outcome:?}");
        };
        drop(done.consume());
        head(f)
    };
    for reopen in [false, true] {
        let mut f = Fixture::journal(&request);
        let base_commit = at(&root(&mut f, &request)).0;
        let tip = publish(&f, &head(&f));
        let prior_generation = tip.basis().signal_basis().observation().generation();
        let undone = step_to(&f, &request, &tip, base_commit).unwrap();
        assert_eq!(at(&undone).0, base_commit);
        drop((tip, undone));
        let f = if reopen { f.reopen(&request) } else { f };
        let edited = publish(&f, &head(&f));
        assert_eq!(parent(&edited), Some(base_commit));
        assert!(edited.basis().signal_basis().observation().generation() > prior_generation);
        let selected = at(&edited);
        drop(edited);
        let f = f.reopen(&request);
        assert_eq!(at(&head(&f)), selected);
        f.finish(&request);
    }
}
