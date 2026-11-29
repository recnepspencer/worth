use bank_domain::schema::{Account, AccountRecords, AccountState};
pub(crate) use worth_query_bank_testkit_server::facade::ordinary_mutations::preconditions::*;
use worth_query_host::facade::declaration::application_schema::fragment::{
    select_field, RecordSelection,
};

#[test]
fn ordinary_send_money_carries_typed_preconditions_through_retry_receipts() {
    let fixture = ordinary_read_world("ordinary-preconditions", 0);
    let owner = fixture.authenticate(OWNER);
    let scope = request_scope();
    let request = fixture.world.runtime.request(&owner, &scope);
    let history = std::num::NonZeroUsize::new(20_000).unwrap();
    let before = account_summary(&fixture, &owner, fixture.personal_account);
    let send = SendMoney {
        from: fixture.personal_account,
        recipient: principal_id(RECIPIENT),
        amount: Money::from_minor(250).unwrap(),
    };

    let mismatch = fixture
        .world
        .runtime
        .mutate(mutations::send_money(send.clone()))
        .as_principal(&owner)
        .expect_version(
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
            before.accounting_revision(),
        )
        .unwrap()
        .expect_fact(
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            AccountStatus::Closed,
        )
        .unwrap()
        .controls(BankMutationControls::new(
            request_scope(),
            key("typed-mismatch"),
        ))
        .retain_operation()
        .unwrap_or_else(|cause| panic!("typed construction: {cause:?}"));
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Refused {
        operation,
        denial:
            worth_query_host::facade::application_entry::WorthQuerySourceOnlyDenial::Mutation(
                WorthQueryApplicationRequestMutationDenial::Handler(
                    MutationHandlerExecutionDenial::Attempt(denial),
                ),
            ),
    } = mismatch.advance(&request, Some(history))
    else {
        panic!("native typed mismatch")
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationAttemptDenialKind::MutationPreconditionMismatch
    );
    let _runtime = operation.into_runtime_for_cleanup();
    assert_eq!(
        account_summary(&fixture, &owner, fixture.personal_account)
            .current_balance()
            .minor_units(),
        before.current_balance().minor_units()
    );

    let committed = fixture
        .world
        .runtime
        .mutate(mutations::send_money(send.clone()))
        .as_principal(&owner)
        .expect_version(
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
            before.accounting_revision(),
        )
        .unwrap()
        .expect_fact(
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            before.status(),
        )
        .unwrap()
        .controls(BankMutationControls::new(
            request_scope(),
            key("typed-send"),
        ))
        .retain_operation()
        .unwrap_or_else(|cause| panic!("typed construction: {cause:?}"));
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Completed(
        committed,
    ) = committed.advance(&request, Some(history))
    else {
        panic!("typed fresh commit")
    };
    let worth_query_host::facade::application_entry::WorthQuerySourceCompletion::Fresh {
        receipt,
        ..
    } = committed.evidence()
    else {
        panic!("fresh evidence")
    };
    let receipt = receipt.clone();
    assert!(committed.close(&request).is_ok());
    assert_eq!(
        receipt.precondition_comparison().expected_version_count(),
        1
    );
    assert_eq!(receipt.precondition_comparison().expected_fact_count(), 1);
    assert_warm_canonical_work_is_zero(receipt.canonical_work());

    let retried = fixture
        .world
        .runtime
        .mutate(mutations::send_money(send.clone()))
        .as_principal(&owner)
        .expect_version(
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
            before.accounting_revision(),
        )
        .unwrap()
        .expect_fact(
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            before.status(),
        )
        .unwrap()
        .controls(BankMutationControls::new(
            request_scope(),
            key("typed-send"),
        ))
        .retain_operation()
        .unwrap_or_else(|cause| panic!("typed construction: {cause:?}"));
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Progress(retried) =
        retried.advance(&request, Some(history))
    else {
        panic!("native replay requires retained delivery")
    };
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Completed(
        retried,
    ) = retried.advance(&request, Some(history))
    else {
        panic!("native original retained delivery")
    };
    let worth_query_host::facade::application_entry::WorthQuerySourceCompletion::Recorded {
        receipt: recovered,
        ..
    } = retried.evidence()
    else {
        panic!("replay has no invented fresh result")
    };
    assert_eq!(recovered.commit_reference(), receipt.commit_reference());
    assert_eq!(
        Some(recovered.outcome_identity()),
        receipt.outcome_identity()
    );
    assert_eq!(
        recovered.idempotency_key_identity(),
        receipt.idempotency_binding().key_identity()
    );
    assert_eq!(
        recovered.changed_record_count(),
        receipt.changed_record_count()
    );
    assert_eq!(
        recovered.exact_output_settlement(),
        receipt.recorded_output_settlement()
    );
    assert!(!recovered.recorded_intent().contains(":precondition=-"));

    assert!(retried.close(&request).is_ok());
    let after = account_summary(&fixture, &owner, fixture.personal_account);
    assert_eq!(
        after.current_balance().minor_units(),
        before.current_balance().minor_units() - send.amount.minor_units()
    );

    let intent_drift = fixture
        .world
        .runtime
        .mutate(mutations::send_money(send))
        .as_principal(&owner)
        .expect_version(
            select_field::<_, _, _, <AccountingRevision as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "AccountingRevision",
            ),
            before.accounting_revision().next().unwrap(),
        )
        .unwrap()
        .expect_fact(
            select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                AccountState,
                "Status",
            ),
            before.status(),
        )
        .unwrap()
        .controls(BankMutationControls::new(
            request_scope(),
            key("typed-send"),
        ))
        .retain_operation()
        .unwrap_or_else(|cause| panic!("typed construction: {cause:?}"));
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Terminal(
        intent_drift,
    ) = intent_drift.advance(&request, Some(history))
    else {
        panic!("changed typed conditions are intent drift")
    };
    assert!(matches!(
        intent_drift.native_outcome(),
        Some(WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift)
    ));
    assert!(intent_drift.close(&request).is_ok());
    assert_eq!(
        account_summary(&fixture, &owner, fixture.personal_account)
            .current_balance()
            .minor_units(),
        after.current_balance().minor_units()
    );
}
