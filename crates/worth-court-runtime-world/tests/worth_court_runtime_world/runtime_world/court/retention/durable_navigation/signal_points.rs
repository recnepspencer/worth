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
