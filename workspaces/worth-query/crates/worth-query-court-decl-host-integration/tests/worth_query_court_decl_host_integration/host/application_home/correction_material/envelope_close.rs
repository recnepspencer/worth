//! Directory retirement and recovery of ordered authored envelopes.
use super::numeric_home::{
    model, open_output_home, open_program_home_with, read_calc, OutputNumericHome, STAGE_NUMBERS,
};
use super::{checkpoint_capture, fixture};
use model::{
    authentication::{authenticate_operator, request_scope},
    authored_identity_model::Create,
    edit::{Edit, Value},
    output_program::Root,
    query::{Read, Row},
    schema::NumericSchema,
};
use worth_execution::ExecutionRequest;
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationRequest, WorthQueryApplicationRequestExt,
    WorthQueryApplicationRequestQueryDenial, WorthQueryEditEnvelopeOutcome,
    WorthQueryEditEnvelopeReceipt,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQueryHomeRetirementDenial, WorthQueryHomeRetirementOwner,
};
use worth_query_host::facade::WorthQueryApplicationHomeClosePhase;

const EDITS: [u64; 3] = [10, 20, 30];

#[test]
fn directory_closes_after_one_authored_stage_without_outputs() {
    assert_directory_closes_after_authored_envelope(1);
}

#[test]
fn directory_closes_after_two_authored_stages_without_outputs() {
    assert_directory_closes_after_authored_envelope(2);
}

#[test]
fn directory_closes_after_three_authored_stages_without_outputs() {
    assert_directory_closes_after_authored_envelope(3);
}

fn assert_directory_closes_after_authored_envelope(stages: usize) {
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = ExecutionRequest::leased(&lease);
    let location = fixture::location();
    let home = open_program_home_with(location.clone(), execution, true, STAGE_NUMBERS);
    {
        let runtime = home.runtime();
        let scope = request_scope();
        let principal = authenticate_operator(runtime.installed_schema(), &scope);
        let request = runtime.runtime().request(&principal, &scope);
        let mut envelope = request
            .edit_envelope()
            .ordered()
            .idempotency("ordered-numbers".to_owned())
            .runtime_stages(runtime);
        for (key, value) in STAGE_NUMBERS.iter().zip(EDITS).take(stages) {
            envelope.push_stage::<ApplicationNoOutputGraph, _>(Edit {
                key: (*key).to_owned(),
                value: Value::Primary(value),
            });
        }
        drop(committed(
            envelope
                .execute_performed(execution)
                .expect("ordered envelope executes"),
            stages,
        ));
    }
    home.close(&execution)
        .unwrap_or_else(|denial| panic!("close after {stages} authored stages: {denial:?}"))
        .reclaim();

    let home = open_program_home_with(location, execution, false, STAGE_NUMBERS);
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let request = runtime.request(&principal, &scope);
    for (index, (key, value)) in STAGE_NUMBERS.iter().zip(EDITS).enumerate() {
        let primary = if index < stages { value } else { 5 };
        assert_eq!(
            rows(&request, key),
            [Row {
                primary,
                secondary: 7,
                operand: None
            }]
        );
    }
    home.close(&execution)
        .expect("reopened Home closes")
        .reclaim();
}

#[test]
fn directory_closes_after_ordered_envelope_with_required_output() {
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = ExecutionRequest::leased(&lease);
    for stages in 1..=STAGE_NUMBERS.len() {
        let location = fixture::location();
        let home = open_output_home("ordered envelope", location.clone(), execution, true);
        drop(commit_with_output(&home, execution, stages));
        home.close(&execution)
            .unwrap_or_else(|denial| panic!("close after {stages} stages with output: {denial:?}"))
            .reclaim();

        let home = open_output_home("ordered envelope", location, execution, false);
        assert_reopened_output(&home, stages);
        home.close(&execution)
            .expect("reopened Home closes")
            .reclaim();
    }
}

#[test]
fn directory_close_refuses_while_envelope_receipt_is_live() {
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = ExecutionRequest::leased(&lease);
    let home = open_output_home("live receipt", fixture::location(), execution, true);
    let receipt = commit_with_output(&home, execution, 1);
    let refused = home
        .close(&execution)
        .err()
        .expect("live receipt blocks close");
    assert_eq!(
        refused.phase(),
        WorthQueryApplicationHomeClosePhase::QueryAdmission
    );
    assert!(
        matches!(
            refused.query_denial(),
            Some(WorthQueryHomeRetirementDenial::Busy(
                WorthQueryHomeRetirementOwner::PublicationReceipts
            ))
        ),
        "live receipt refusal: {refused:?}"
    );
    drop(receipt);
    let home = refused
        .resume()
        .expect("preflight refusal returns serving Home");
    home.close(&execution)
        .expect("close after dropping the receipt")
        .reclaim();
}

fn commit_with_output(
    home: &OutputNumericHome,
    execution: ExecutionRequest<'_, '_>,
    stages: usize,
) -> WorthQueryEditEnvelopeReceipt {
    let runtime = home.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let request = runtime.runtime().request(&principal, &scope);
    let mut envelope = request
        .edit_envelope()
        .ordered()
        .idempotency("ordered-output".to_owned())
        .runtime_stages(runtime);
    envelope.push_stage::<Root, _>(Edit {
        key: "numeric".to_owned(),
        value: Value::Primary(10),
    });
    for (&name, &payload) in STAGE_NUMBERS[1..stages].iter().zip(&EDITS[1..]) {
        envelope.push_stage::<ApplicationNoOutputGraph, _>(Create {
            key: "numeric".to_owned(),
            name: name.to_owned(),
            payload,
            inverse_target: None,
            collateral: None,
        });
    }
    committed(
        envelope
            .execute_performed(execution)
            .expect("ordered envelope executes"),
        stages,
    )
}

fn assert_reopened_output(home: &OutputNumericHome, stages: usize) {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let request = runtime.request(&principal, &scope);
    assert_eq!(
        rows(&request, "numeric"),
        [Row {
            primary: 10,
            secondary: 7,
            operand: None
        }]
    );
    for (index, (name, primary)) in STAGE_NUMBERS.iter().zip(EDITS).enumerate().skip(1) {
        if index < stages {
            assert_eq!(
                rows(&request, name),
                [Row {
                    primary,
                    secondary: 3,
                    operand: None
                }]
            );
        } else {
            let missing = request
                .query(Read {
                    key: (*name).to_owned(),
                })
                .execute();
            assert!(
                matches!(
                    missing,
                    Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(cause))
                        if cause.kind() == WorthQueryEntityResolutionDenialKind::Refused(
                            WorthQueryEntityResolutionRefusalKind::UnknownEntity
                        )
                ),
                "unexpected authored Number {name}"
            );
        }
    }
    assert_eq!(read_calc(home.runtime()), 21);
}

fn committed(
    outcome: WorthQueryEditEnvelopeOutcome,
    stages: usize,
) -> WorthQueryEditEnvelopeReceipt {
    let WorthQueryEditEnvelopeOutcome::Committed(receipt) = outcome else {
        panic!("{stages} authored stages must commit: {outcome:?}");
    };
    assert_eq!(receipt.stage_count(), stages);
    receipt
}

fn rows(request: &WorthQueryApplicationRequest<'_, '_, '_, NumericSchema>, key: &str) -> Vec<Row> {
    request
        .query(Read {
            key: key.to_owned(),
        })
        .execute()
        .unwrap()
        .rows()
        .to_vec()
}
