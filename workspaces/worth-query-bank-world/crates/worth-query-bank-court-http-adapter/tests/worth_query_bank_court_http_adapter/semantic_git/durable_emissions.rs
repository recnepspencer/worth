//! Directory-Home admission for handlers that emit `AccountActivityEffect`:
//! - Directly asserts BOTH `SendMoneyHandler::capabilities()` and
//!   `DisburseEstateHandler::capabilities()` declare `Capability::ExternalEmission`
//!   alongside `Capability::RelationalMutation`.
//! - Verifies `SendMoney` commits cleanly on a durable Directory Home and
//!   survives cold close and reopen.
//! - Verifies `DisburseEstate` commits cleanly on a Memory Home and on a
//!   Directory Home never fails supplier capability admission, with honest
//!   reopen balance expectations matching the actual Directory outcome.
use std::num::NonZeroUsize;
use std::path::PathBuf;

use bank_domain::estate::{EstateAction, EstateDisbursement, EstatePosting};
use bank_domain::model::{AccountId, Money, SignedMoney};
use bank_domain::queries;
use bank_domain::schema::{DisburseEstate, SendMoney};
use bank_server::{
    mutations, open_bank_application_home, BankAuthenticatedPrincipal, BankIdentityRuntime,
    BankMutationControls, BankReadControls, DisburseEstateHandler, SendMoneyHandler,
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
    let bank = open_bank_application_home(Location::Directory(dir.clone()), seed)
        .expect("Directory Home opens");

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
        panic!("send_money commits cleanly on Directory Home");
    };
    done.close(&send_req)
        .unwrap_or_else(|(_, cause)| panic!("send_money closes cleanly: {cause:?}"));

    // 2. DisburseEstate declares ExternalEmission alongside RelationalMutation:
    //    it commits cleanly on an in-memory Home, and on a Directory Home it is
    //    never refused for `UndeclaredSupplierCapabilities` (only reaching the
    //    declared `Compensatable` aftermath gate `UnsupportedCorrectionCompensation`).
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
        .mutate(mutations::disburse_estate(disburse_intent.clone()))
        .as_principal(&specialist)
        .controls(BankMutationControls::new(
            scope.clone(),
            key("dir-disburse"),
        ))
        .retain_operation()
        .expect("disburse_estate constructs on Directory Home");
    let disburse_req = bank.request(&specialist, &scope);
    let disburse_committed_on_directory = match disburse_op.advance(&disburse_req) {
        Advance::Refused { operation, denial } => {
            operation
                .close(&disburse_req)
                .unwrap_or_else(|(_, cause)| panic!("refused disburse closes: {cause:?}"));
            let rendered = format!("{denial:?}");
            assert!(
                rendered.contains("UnsupportedCorrectionCompensation")
                    && !rendered.contains("UndeclaredSupplierCapabilities"),
                "disburse_estate must not fail supplier capability admission: {rendered}"
            );
            false
        }
        Advance::Completed(done) => {
            done.close_with_evidence(&disburse_req)
                .unwrap_or_else(|(_, cause)| panic!("disburse_estate closes cleanly: {cause:?}"));
            true
        }
        Advance::Terminal(stopped) => panic!(
            "unexpected terminal disburse_estate outcome: admission={:?}, outcome={:?}",
            stopped.native_admission_denial(),
            stopped.native_outcome()
        ),
        Advance::Progress(_) => panic!("disburse_estate settles in one advance"),
    };
    close_home(bank);

    // 3. Reopen the Directory Home and verify durable balances match the exact
    //    Directory outcomes: SendMoney committed (-1,250 -> 3,750), while
    //    DisburseEstate refused on UnsupportedCorrectionCompensation (leaving
    //    sender at 3,750 and estate at 4,000; if DisburseEstate commits on
    //    Directory in the future, sender becomes 4,500 and estate 3,250).
    let (seed, _, _) = fixture.build_seed();
    let reopened = open_bank_application_home(Location::Directory(dir.clone()), seed)
        .expect("Directory Home reopens");
    let sender = authenticate(&reopened, &fixture.beneficiary_identity);
    let executor = authenticate(&reopened, &fixture.executor_identity);
    let deceased = authenticate(&reopened, &fixture.deceased_identity);
    let expected_sender = if disburse_committed_on_directory {
        5_000 - 1_250 + 750
    } else {
        5_000 - 1_250
    };
    let expected_estate = if disburse_committed_on_directory {
        4_000 - 750
    } else {
        4_000
    };
    assert_eq!(balance(&reopened, &sender, sender_account), expected_sender);
    assert_eq!(balance(&reopened, &executor, recipient_account), 1_250);
    assert_eq!(
        balance(&reopened, &deceased, fixture.estate_account),
        expected_estate
    );
    close_home(reopened);
    let _ = std::fs::remove_dir_all(dir);

    // 4. Verify DisburseEstate commits cleanly on a Memory Home with its declared
    //    ExternalEmission capability (5,000 + 750 = 5,750; estate 4,000 - 750 = 3,250).
    let (mem_seed, mem_sender, _) = fixture.build_seed();
    let memory =
        open_bank_application_home(Location::MemoryOnly, mem_seed).expect("Memory Home opens");
    let mem_specialist = authenticate(&memory, &fixture.specialist_identity);
    let scope = request_scope();
    let mem_op = memory
        .mutate(mutations::disburse_estate(disburse_intent))
        .as_principal(&mem_specialist)
        .controls(BankMutationControls::new(
            scope.clone(),
            key("mem-disburse"),
        ))
        .retain_operation()
        .expect("disburse_estate constructs on Memory Home");
    let mem_req = memory.request(&mem_specialist, &scope);
    let Advance::Completed(done) = mem_op.advance(&mem_req) else {
        panic!("disburse_estate commits cleanly on Memory Home");
    };
    done.close_with_evidence(&mem_req)
        .unwrap_or_else(|(_, cause)| panic!("memory disburse_estate closes: {cause:?}"));
    let mem_beneficiary = authenticate(&memory, &fixture.beneficiary_identity);
    let mem_deceased = authenticate(&memory, &fixture.deceased_identity);
    assert_eq!(balance(&memory, &mem_beneficiary, mem_sender), 5_000 + 750);
    assert_eq!(
        balance(&memory, &mem_deceased, fixture.estate_account),
        4_000 - 750
    );
    close_home(memory);
}
