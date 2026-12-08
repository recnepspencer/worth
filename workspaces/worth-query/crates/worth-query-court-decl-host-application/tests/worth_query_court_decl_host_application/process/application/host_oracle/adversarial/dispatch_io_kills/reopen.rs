use super::*;

pub(super) fn verify_dispatch_reopen(
    paths: (&Path, &Path),
    reference: &DispatchRef,
    label: (&str, u64),
    execution: &ExecutionRequest<'_, '_>,
) -> bool {
    let (location, log_path) = paths;
    let (tag, ordinal) = label;
    let handler_contacts = Arc::new(AtomicUsize::new(0));
    let transport = Arc::new(DurableTransportLog::file_backed(log_path.to_path_buf()));
    let home = open_dispatch_home(
        DispatchOpen {
            location: Location::Directory(location.to_path_buf()),
            seed: false,
            handler_contacts: handler_contacts.clone(),
            placement: None,
            transport: transport.clone(),
        },
        execution,
    );
    assert_eq!(
        handler_contacts.load(Ordering::SeqCst),
        0,
        "{tag}#{ordinal}: no reopen handler"
    );
    assert_eq!(
        transport.local_calls.load(Ordering::SeqCst),
        0,
        "{tag}#{ordinal}: no eager dispatch"
    );
    assert!(
        durable_dispatch_count(log_path) <= 1,
        "{tag}#{ordinal}: killed child <= 1 dispatch"
    );
    let had_custody = settle_dispatch_custody(&home, &handler_contacts, label, execution);
    verify_dispatch_retry(&home, (&handler_contacts, log_path), reference, label);
    home.close(execution)
        .unwrap_or_else(|e| panic!("{tag}#{ordinal}: dispatch close: {e:?}"))
        .reclaim();
    had_custody
}

fn settle_dispatch_custody(
    home: &DispatchHome,
    handler_contacts: &AtomicUsize,
    label: (&str, u64),
    execution: &ExecutionRequest<'_, '_>,
) -> bool {
    let (tag, ordinal) = label;
    let handles: Vec<_> = home
        .runtime()
        .runtime()
        .product_publication_recovery_page(None, std::num::NonZeroUsize::new(8).unwrap())
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.handle().clone())
        .collect();
    if handles.is_empty() {
        return false;
    }
    assert_eq!(
        handles.len(),
        1,
        "{tag}#{ordinal}: at most one unpublished original"
    );
    let recovery = home
        .runtime()
        .runtime()
        .readmit_product_publication_recovery(&handles[0])
        .unwrap();
    loop {
        match recovery.continue_original_in_request(execution).unwrap() {
            WorldRecoveredContinuationOutcome::Pending(c) => drop(c),
            WorldRecoveredContinuationOutcome::Published { .. } => break,
            other => panic!("{tag}#{ordinal}: dispatch custody continue: {other:?}"),
        }
    }
    assert_eq!(handler_contacts.load(Ordering::SeqCst), 0);
    true
}

fn verify_dispatch_retry(
    home: &DispatchHome,
    obs: (&AtomicUsize, &Path),
    reference: &DispatchRef,
    label: (&str, u64),
) {
    let (handler_contacts, log_path) = obs;
    let (tag, ordinal) = label;
    let outbox = match notify(home, DISPATCH_KEY, DISPATCH_BALANCE) {
        Outcome::Committed { receipt, result } => {
            assert_eq!(result, reference.balance);
            assert_eq!(
                handler_contacts.load(Ordering::SeqCst),
                1,
                "{tag}#{ordinal}"
            );
            assert_eq!(
                durable_dispatch_count(log_path),
                1,
                "{tag}#{ordinal}: exact 1 send"
            );
            let row = receipt.dispatch_outbox().unwrap().clone();
            let custody = home
                .runtime()
                .runtime()
                .durable_dispatch_custody(row.correlation().bytes())
                .unwrap();
            assert_eq!(
                custody.observation(),
                Some(QueryDispatchRecordedObservation::Completed),
                "{tag}#{ordinal}: durable observation Completed"
            );
            drop(receipt);
            assert!(matches!(
                notify(home, DISPATCH_KEY, DISPATCH_BALANCE),
                Outcome::AlreadyCommitted(_) | Outcome::RecoveredCommitted(_)
            ));
            assert_eq!(
                durable_dispatch_count(log_path),
                1,
                "{tag}#{ordinal}: retry no 2nd send"
            );
            row
        }
        Outcome::RecoveredCommitted(receipt) => {
            assert_eq!(
                handler_contacts.load(Ordering::SeqCst),
                0,
                "{tag}#{ordinal}: zero replay"
            );
            let row = receipt
                .dispatch_outbox()
                .unwrap()
                .readmitted_record()
                .unwrap();
            let custody = home
                .runtime()
                .runtime()
                .durable_dispatch_custody(row.correlation().bytes());
            let observed_completed = custody.and_then(|c| c.observation())
                == Some(QueryDispatchRecordedObservation::Completed);
            let sends = durable_dispatch_count(log_path);
            if observed_completed {
                assert_eq!(
                    sends, 1,
                    "{tag}#{ordinal}: Completed custody requires exact 1 send"
                );
            } else {
                assert!(sends <= 1, "{tag}#{ordinal}: total sends <= 1");
            }
            row
        }
        other => panic!("{tag}#{ordinal}: unexpected dispatch retry outcome: {other:?}"),
    };
    assert_eq!(
        outbox.payload(),
        reference.payload.as_slice(),
        "{tag}#{ordinal}: MemoryOnly payload"
    );
    let req_scope = scope();
    let observed = home
        .runtime()
        .runtime()
        .with_application_advancement(&req_scope, |phase| {
            home.runtime()
                .runtime()
                .observe_committed_dispatch_outbox_by_correlation(&phase, outbox.correlation())
        })
        .unwrap()
        .unwrap_or_else(|e| panic!("{tag}#{ordinal}: same-open correlation lookup failed: {e:?}"));
    assert_eq!(observed.record().payload(), reference.payload.as_slice());
    // Follow-up mutation on the same Account proves recovered graph state accepts fresh mutations.
    let Outcome::Committed {
        result: follow_bal,
        receipt: follow_rec,
    } = notify(home, DISPATCH_KEY + 1, DISPATCH_BALANCE + 1)
    else {
        panic!("{tag}#{ordinal}: post-recovery follow-up dispatch must commit");
    };
    assert_eq!(follow_bal, DISPATCH_BALANCE + 1);
    drop(follow_rec);
}
