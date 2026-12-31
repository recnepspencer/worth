//! The provider checks pass a provider that keeps the effect contract and
//! name the fault of each one that breaks it.

pub(super) mod courier;

use courier::{Courier, Defect};
use worth_devtools::{
    check_provider, Error, ProviderBench, ProviderCheck as Check, ProviderFault as Fault,
    ProviderReport, SandboxProvider,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, RebacPolicy, Rights, WorthAction,
    WorthEntity,
};
use worth_query_host::{Acted, Grant, GrantTarget, Home, RawBytes, Run, MAIN};
use worth_query_open::{HomeConfig, RamMedia};
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{EffectIntent, EffectPayload};

#[derive(WorthEntity)]
#[worth(name = "post.parcel")]
pub struct Parcel {
    pub label: BoundedString<16>,
}

#[derive(WorthAction)]
#[worth(name = "post.ship", writes(Parcel), effect = external)]
pub struct Ship {}

worth_program! {
    pub struct Post;
    name: "post",
    version: 1,
    entities: [Parcel],
    actions: [Ship],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) type HostResult<T> = Result<T, worth_query_host::Error>;

pub(super) fn open(media: RamMedia, config: HomeConfig) -> HostResult<Home<Post>> {
    Ok(worth_query_open::HomeBuilder::<Post>::new(media, config)
        .open()?
        .0)
}

/// Ships `parcels` parcels in one commit, the first numbered `number`.
pub(super) fn ship(home: &Home<Post>, number: u64, parcels: u64) -> HostResult<()> {
    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let main = GrantTarget::Branch(MAIN);
    let rights = Rights::of(&[Ability::Enter, Ability::Commit]);
    let id = worth_query_host::grant_named(b"clerk@main");
    home.govern(|tx| tx.grant(&Grant::allow(id, clerk, rights, main)))?;
    let session = home.session(clerk)?;
    let shipped = session.act(Run::fresh(clerk, Ship {}), |draft, _| {
        for operation in number..number + parcels {
            let payload = EffectPayload::Inline(RawBytes::try_new(b"parcel".to_vec())?);
            draft.send_effect(EffectIntent {
                destination: 1,
                operation,
                payload,
                max_sends: None,
            })?;
        }
        Ok(())
    });
    shipped.and_then(Acted::executed).map(|_| ())
}

fn check(provider: &impl ProviderBench, run: u64) -> Result<ProviderReport, Error> {
    check_provider(provider, run, open, |home, number| ship(home, number, 1))
}

fn report(defect: Defect) -> ProviderReport {
    check(&Courier::new(defect), 1).expect("the checks run")
}

/// Every finding, in the order the checks ran.
fn findings(defect: Defect) -> Vec<(Check, Fault)> {
    let found = report(defect).findings;
    found.iter().map(|one| (one.check, one.fault)).collect()
}

#[test]
fn a_provider_that_closes_sends_before_it_denies_them_conforms() {
    let courier = report(Defect::None);
    assert!(courier.conforms(), "{:?}", courier.findings);
    assert!(courier.closes_queued_sends && courier.confirms_lost_replies);

    let sandbox = SandboxProvider::new();
    for run in 1..=2 {
        let report = check(&sandbox, run).expect("the checks run");
        assert!(report.conforms(), "run {run}: {:?}", report.findings);
        assert!(report.closes_queued_sends && report.confirms_lost_replies);
    }
}

#[test]
fn a_provider_that_never_settles_a_lost_reply_conforms_but_claims_no_closure() {
    let report = report(Defect::NeverSure);
    assert!(report.conforms(), "{:?}", report.findings);
    assert!(!report.closes_queued_sends && !report.confirms_lost_replies);
}

#[test]
fn a_denial_that_leaves_a_queued_send_open_is_caught_executing_it() {
    let found = [
        (Check::QueuedSends, Fault::ExecutedTwice),
        (Check::QueuedSends, Fault::ClosedSendExecuted),
        (Check::LateDelivery, Fault::ExecutedTwice),
        (Check::CrashWhileQueued, Fault::ClosedSendExecuted),
        (Check::CrashWhileQueued, Fault::ExecutedTwice),
        (Check::ParkedOperation, Fault::ClosedSendExecuted),
    ];
    assert_eq!(findings(Defect::ClosesNothing), found);

    let found = [
        (Check::QueuedSends, Fault::ClosedSendExecuted),
        (Check::QueuedSends, Fault::ExecutedTwice),
    ];
    assert_eq!(findings(Defect::ClosesOneGeneration), found);
}

#[test]
fn a_closure_that_reaches_past_its_own_sends_is_caught_blocking_the_next() {
    let found = [
        (Check::QueuedSends, Fault::Unsettled),
        (Check::LateDelivery, Fault::Unsettled),
    ];
    assert_eq!(findings(Defect::ClosesRetries), found);

    let found = [(Check::ParkedOperation, Fault::Unsettled)];
    assert_eq!(findings(Defect::StallsBehindClosed), found);
}

#[test]
fn a_denied_execution_is_caught_with_the_second_one_it_causes() {
    let found = [
        (Check::DelayedSend, Fault::DeniedExecution),
        (Check::DelayedSend, Fault::ExecutedTwice),
        (Check::CrashAfterSend, Fault::DeniedExecution),
        (Check::CrashAfterSend, Fault::ExecutedTwice),
    ];
    assert_eq!(findings(Defect::ForgetsExecutions), found);

    let found = [
        (Check::DelayedSend, Fault::DeniedExecution),
        (Check::CrashAfterSend, Fault::DeniedExecution),
    ];
    assert_eq!(findings(Defect::ForgetsConfirmed), found);

    let failed = findings(Defect::FailsExecuted);
    assert!(failed.contains(&(Check::PlainSend, Fault::DeniedExecution)));
}

#[test]
fn an_execution_claimed_before_it_happens_is_caught_in_either_answer() {
    let claimed = [
        (Check::QueuedSends, Fault::ClaimedExecution),
        (Check::LateDelivery, Fault::ClaimedExecution),
        (Check::CrashWhileQueued, Fault::ClaimedExecution),
        (Check::ParkedOperation, Fault::ClaimedExecution),
    ];
    assert_eq!(findings(Defect::ConfirmsUnexecuted), claimed);

    let completed = findings(Defect::CompletesQueued);
    let (first, later) = completed.split_first().expect("a finding");
    assert_eq!(*first, (Check::DelayedSend, Fault::ClaimedExecution));
    assert_eq!(later, claimed);
}

#[test]
fn a_question_that_executes_the_send_it_asks_about_is_caught() {
    let found = [
        (Check::QueuedSends, Fault::QuestionExecuted),
        (Check::LateDelivery, Fault::QuestionExecuted),
        (Check::CrashWhileQueued, Fault::QuestionExecuted),
        (Check::ParkedOperation, Fault::QuestionExecuted),
    ];
    assert_eq!(findings(Defect::ExecutesOnQuestion), found);
}

#[test]
fn a_bench_that_cannot_delay_a_send_or_a_caller_that_sends_none_gets_no_report() {
    let refused = |outcome: Result<ProviderReport, Error>| {
        let refusal = outcome.expect_err("the checks cannot run");
        assert!(matches!(refusal, Error::Unchecked(_)), "{refusal:?}");
        refusal.to_string()
    };
    let bench = |defect| refused(check(&Courier::new(defect), 1));
    assert!(bench(Defect::HoldsNothing).contains("`hold_next_send`"));
    assert!(bench(Defect::DropsHeld).contains("`deliver_held`"));

    for parcels in [0, 2] {
        let sandbox = SandboxProvider::new();
        let outcome = check_provider(&sandbox, 1, open, |home, number| {
            ship(home, number, parcels)
        });
        assert!(refused(outcome).contains("`send`"), "{parcels} parcels");
    }
}
