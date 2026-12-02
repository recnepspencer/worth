//! Directory-Home admission and supplied-transport execution for emitting handlers:
//! - Directly asserts BOTH `SendMoneyHandler::capabilities()` and
//!   `DisburseEstateHandler::capabilities()` declare `Capability::ExternalEmission`
//!   alongside `Capability::RelationalMutation`.
//! - Installs a real supplied `WorthQueryExternalEffectTransport` via
//!   `open_bank_application_home_with_transport` on BOTH initial Directory open
//!   AND cold Directory reopen, exercising pre-readmission transport installation.
//! - Verifies BOTH `SendMoney` AND `DisburseEstate` commit strictly cleanly (`Ok`)
//!   on a durable Directory Home, emit account activity, and preserve their exact
//!   updated balances across cold close and reopen.
//! - Verifies rail-escaping `NotifyEstateDeath` dispatches through the supplied
//!   transport both before close and after cold Directory reopen.
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;

use bank_domain::estate::{
    DeathNoticeId, EstateAction, EstateCaseId, EstateDisbursement, EstatePosting,
};
use bank_domain::model::{AccountId, BankPrincipalId, Money, SignedMoney};
use bank_domain::queries;
use bank_domain::schema::{DisburseEstate, NotifyEstateDeath, SendMoney};
use bank_server::{
    mutations, open_bank_application_home_with_transport, BankAuthenticatedPrincipal,
    BankClosedSourceCompletion, BankIdentityRuntime, BankMutationControls, BankReadControls,
    DisburseEstateHandler, SendMoneyHandler,
};
use worth_query_bank_testkit_server::facade::ordinary_reads::fixture::proposals::key;
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance as Advance;
use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
};

use super::estate_ledger::SpyTransport;

mod seed;
use seed::EmissionFixture;

fn authenticate(
    bank: &BankIdentityRuntime,
    identity: &DynamicIdentity,
) -> BankAuthenticatedPrincipal {
    let boundary = bank
        .admit_authentication_adapter(authentication_configuration(), local_principal(identity))
        .expect("adapter admits");
    bank.authenticate_local(&boundary, &request_scope())
        .expect("principal authenticates")
}

fn balance(
    bank: &BankIdentityRuntime,
    actor: &BankAuthenticatedPrincipal,
    account: AccountId,
) -> i64 {
    let controls = BankReadControls::current(request_scope(), 1).unwrap();
    let published = bank
        .query(queries::account_summary(account))
        .as_principal(actor)
        .controls(controls)
        .execute()
        .expect("account summary reads");
    published.into_rows()[0].current_balance().minor_units()
}

fn activity_count(
    bank: &BankIdentityRuntime,
    actor: &BankAuthenticatedPrincipal,
    account: AccountId,
) -> usize {
    let controls = BankReadControls::current(request_scope(), 1).unwrap();
    let published = bank
        .account_activity(account)
        .as_principal(actor)
        .execute(controls)
        .expect("account activity reads");
    published.rows()[0].entries().len()
}

fn notify_death(
    bank: &BankIdentityRuntime,
    specialist: &BankAuthenticatedPrincipal,
    estate: EstateCaseId,
    notice: DeathNoticeId,
    subject: BankPrincipalId,
    request_key: &str,
) {
    let scope = request_scope();
    let intent = NotifyEstateDeath::try_from(EstateAction::NotifyDeath {
        estate,
        notice,
        subject,
    })
    .expect("notify_estate_death intent");
    let op = bank
        .mutate(mutations::notify_estate_death(intent))
        .as_principal(specialist)
        .controls(BankMutationControls::new(scope.clone(), key(request_key)))
        .retain_operation()
        .expect("notify_estate_death constructs on Directory Home");
    let req = bank.request(specialist, &scope);
    let Advance::Completed(done) = op.advance(&req) else {
        panic!("notify_estate_death commits cleanly on Directory Home");
    };
    let closed = done
        .close_with_evidence(&req)
        .unwrap_or_else(|(_, cause)| panic!("notify_estate_death closes cleanly: {cause:?}"));
    let receipt = BankClosedSourceCompletion::from_query(closed);
    let live = receipt.live_receipt().expect("live commit receipt");
    assert!(live.co_committed_dispatch_outbox());
    assert!(
        live.external_dispatch_posture()
            .expect("external dispatch declared")
            .failure()
            .is_none(),
        "supplied transport must acknowledge outbound dispatch cleanly"
    );
}

fn close_home(bank: BankIdentityRuntime) {
    let home = bank.into_home().ok().expect("Home custody");
    let policy = home
        .runtime()
        .runtime()
        .installed_execution_policy()
        .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    let scope = request_scope();
    home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
        .expect("Home closes cleanly")
        .reclaim();
}

fn scratch(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "bank-durable-emit-{label}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn send_money_and_disburse_estate_commit_cleanly_on_a_directory_home() {
    // 0. Directly verify both emitting handlers declare ExternalEmission
    //    alongside RelationalMutation so dropping ExternalEmission from either
    //    handler immediately fails this test.
    let send_caps =
        SendMoneyHandler::capabilities().expect("SendMoneyHandler declares capabilities");
    assert!(
        send_caps.contains(&Capability::RelationalMutation)
            && send_caps.contains(&Capability::ExternalEmission),
        "SendMoneyHandler must declare RelationalMutation + ExternalEmission: {send_caps:?}"
    );
    let disburse_caps =
        DisburseEstateHandler::capabilities().expect("DisburseEstateHandler declares capabilities");
    assert!(
        disburse_caps.contains(&Capability::RelationalMutation)
            && disburse_caps.contains(&Capability::ExternalEmission),
        "DisburseEstateHandler must declare RelationalMutation + ExternalEmission: {disburse_caps:?}"
    );

    let fixture = EmissionFixture::new();
    let dir = scratch("send-and-disburse");
    let (seed, sender_account, recipient_account) = fixture.build_seed();
    let initial_transport = Arc::new(SpyTransport::default());
    let bank = open_bank_application_home_with_transport(
        Location::Directory(dir.clone()),
        seed,
        Some(initial_transport.clone()),
    )
    .expect("Directory Home opens with supplied external-effect transport");

    // 1. SendMoney commits cleanly on Directory Home (with ExternalEmission declared).
    let sender = authenticate(&bank, &fixture.beneficiary_identity);
    let scope = request_scope();
    let send_op = bank
        .mutate(mutations::send_money(SendMoney {
            from: sender_account,
            recipient: fixture.executor_id,
            amount: Money::from_minor(1_250).unwrap(),
        }))
        .as_principal(&sender)
        .controls(BankMutationControls::new(scope.clone(), key("dir-send")))
        .retain_operation()
        .expect("send_money constructs on Directory Home");
    let send_req = bank.request(&sender, &scope);
    let Advance::Completed(done) = send_op.advance(&send_req, NonZeroUsize::new(20_000)) else {
        panic!("send_money must commit cleanly on Directory Home");
    };
    done.close(&send_req)
        .unwrap_or_else(|(_, cause)| panic!("send_money closes cleanly: {cause:?}"));

    // 2. DisburseEstate commits STRICTLY cleanly on a durable Directory Home
    //    (runtime-alone Compensatable aftermath + ExternalEmission capability).
    let specialist = authenticate(&bank, &fixture.specialist_identity);
    let scope = request_scope();
    let disburse_intent =
        DisburseEstate::try_from(EstateAction::DisburseEstate(EstateDisbursement {
            estate: fixture.estate_id,
            source_account: fixture.estate_account,
            destination_account: sender_account,
            beneficiary: fixture.beneficiary_id,
            amount: Money::from_minor(750).unwrap(),
            postings: [
                EstatePosting {
                    account: fixture.estate_account,
                    amount: SignedMoney::from_minor(-750),
                },
                EstatePosting {
                    account: sender_account,
                    amount: SignedMoney::from_minor(750),
                },
            ],
        }))
        .expect("disburse_estate intent");
    let disburse_op = bank
        .mutate(mutations::disburse_estate(disburse_intent))
        .as_principal(&specialist)
        .controls(BankMutationControls::new(
            scope.clone(),
            key("dir-disburse"),
        ))
        .retain_operation()
        .expect("disburse_estate constructs on Directory Home");
    let disburse_req = bank.request(&specialist, &scope);
    let Advance::Completed(done) = disburse_op.advance(&disburse_req) else {
        panic!("disburse_estate must commit strictly cleanly on Directory Home");
    };
    done.close_with_evidence(&disburse_req)
        .unwrap_or_else(|(_, cause)| panic!("disburse_estate closes cleanly: {cause:?}"));

    // 3. Exercise the supplied transport installed prior to custody readmission
    //    on initial Directory open.
    notify_death(
        &bank,
        &specialist,
        fixture.wire_open_estate_id,
        fixture.wire_open_notice_id,
        fixture.wire_open_deceased_id,
        "dir-notify-open",
    );
    assert_eq!(
        initial_transport.dispatches().len(),
        1,
        "initial Directory Home must dispatch through its supplied transport"
    );
    close_home(bank);

    // 4. Cold-reopen the Directory Home with a FRESH supplied transport,
    //    exercising pre-readmission transport install on an existing Directory.
    let (seed, _, _) = fixture.build_seed();
    let reopen_transport = Arc::new(SpyTransport::default());
    let reopened = open_bank_application_home_with_transport(
        Location::Directory(dir.clone()),
        seed,
        Some(reopen_transport.clone()),
    )
    .expect("Directory Home reopens cleanly with supplied external-effect transport");

    // 5. Verify exact durable balances and account activity after BOTH
    //    SendMoney (-1,250) and DisburseEstate (+750 to sender, -750 from estate).
    let sender = authenticate(&reopened, &fixture.beneficiary_identity);
    let executor = authenticate(&reopened, &fixture.executor_identity);
    let deceased = authenticate(&reopened, &fixture.deceased_identity);
    let specialist = authenticate(&reopened, &fixture.specialist_identity);
    assert_eq!(
        balance(&reopened, &sender, sender_account),
        5_000 - 1_250 + 750
    );
    assert_eq!(balance(&reopened, &executor, recipient_account), 1_250);
    assert_eq!(
        balance(&reopened, &deceased, fixture.estate_account),
        4_000 - 750
    );
    assert_eq!(activity_count(&reopened, &sender, sender_account), 3);
    assert_eq!(
        activity_count(&reopened, &deceased, fixture.estate_account),
        2
    );

    // 6. Verify the reopened Directory Home actively dispatches through the
    //    freshly supplied pre-readmission transport.
    notify_death(
        &reopened,
        &specialist,
        fixture.wire_reopen_estate_id,
        fixture.wire_reopen_notice_id,
        fixture.wire_reopen_deceased_id,
        "dir-notify-reopen",
    );
    assert_eq!(
        reopen_transport.dispatches().len(),
        1,
        "cold-reopened Directory Home must dispatch through its newly supplied transport"
    );
    assert_eq!(
        initial_transport.dispatches().len(),
        1,
        "initial transport must not receive post-reopen dispatches"
    );
    close_home(reopened);
    let _ = std::fs::remove_dir_all(dir);
}
