//! A `Home<P>` dispatches each committed external effect through the transport
//! its configuration names, on Memory and Directory Homes and after reopening;
//! its sessions lend the principal they act as; and a binding scoped by a
//! record column, or guarded by workflow requirements, declares exactly that.
//!
//! The module denies `clippy::needless_question_mark` as a consumer crate
//! does, so its derived `WorthQueryEdit` must expand without `Ok(..?)`.
#![deny(clippy::needless_question_mark)]
mod dispatch;
mod program;
mod schema;

use std::sync::{Arc, Mutex};

use crate::test_directory::TestDirectory;
use dispatch::{
    DispatchOrder, DispatchOrderBinding, HoldOrder, HoldOrderBinding, IssueOrderBinding, DISPATCHED,
};
use program::{DeskHome, DeskProgram, DRAFTED, ORDERS};
use schema::{DeskSchema, OrderRow, OrderView, ReadOrder};
use worth_query_decl::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent,
        ApplicationWorkflowExecutionRequirements,
    },
    application_schema::fragment::RecordSelection,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        primary_graph::{
            HandlerExecutionDenial, HandlerFailure, WorthQueryApplicationCommitReceipt,
            WorthQueryExternalDispatchPostureKind, WorthQueryExternalDispatchRequest,
            WorthQueryExternalEffectTransport, WorthQueryExternalTransportOutcome,
            WorthQueryOperationBodyDenial,
        },
        DEFAULT_HOST_EXECUTION_POLICY,
    },
    Session,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

/// The vendor's ERP gateway: it completes every effect and keeps what it got.
#[derive(Default)]
struct Gateway {
    received: Mutex<Vec<([u8; 32], Vec<u8>)>>,
}

impl Gateway {
    fn received(&self) -> Vec<([u8; 32], Vec<u8>)> {
        self.received.lock().unwrap().clone()
    }
}

impl WorthQueryExternalEffectTransport for Gateway {
    fn dispatch(
        &self,
        request: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        self.received
            .lock()
            .unwrap()
            .push((*request.correlation_token(), request.payload().to_vec()));
        WorthQueryExternalTransportOutcome::Completed
    }
}

fn session<'home>(
    home: &'home DeskHome,
    clock: &WorthQueryAdmissionClock,
) -> Session<'home, DeskProgram> {
    home.local_session(program::local_buyer(), clock)
        .expect("the buyer opens a local session")
}

fn dispatch(
    session: &Session<'_, DeskProgram>,
    po_number: &str,
    total_cents: u64,
) -> WorthQueryApplicationCommitReceipt {
    let order = DispatchOrder {
        po_number: po_number.to_owned(),
        total_cents,
    };
    session
        .run_with_key(order, &total_cents)
        .expect("the buyer dispatches the order")
        .into_parts()
        .0
}

fn order(session: &Session<'_, DeskProgram>, po_number: &str) -> OrderView {
    let read = ReadOrder {
        po_number: po_number.to_owned(),
    };
    let [order]: [OrderView; 1] = session.query(read).unwrap().try_into().unwrap();
    order
}

fn effect(receipt: &WorthQueryApplicationCommitReceipt) -> [u8; 32] {
    *receipt
        .dispatch_outbox()
        .expect("the effect is co-committed in the outbox")
        .correlation()
        .bytes()
}

fn posture(
    receipt: &WorthQueryApplicationCommitReceipt,
) -> Option<WorthQueryExternalDispatchPostureKind> {
    receipt
        .external_dispatch()
        .map(|dispatch| dispatch.posture().kind())
}

#[test]
fn a_program_home_dispatches_through_its_configured_transport_on_each_medium() {
    let clock = WorthQueryAdmissionClock::system();
    let directory = TestDirectory::new("transport");
    for location in [None, Some(directory.path())] {
        let gateway = Arc::new(Gateway::default());
        let home = program::open(location, &clock, Some(gateway.clone()));
        let buyer = session(&home, &clock);
        let receipt = dispatch(&buyer, "PO-1", 1_250);
        assert_eq!(
            posture(&receipt),
            Some(WorthQueryExternalDispatchPostureKind::Completed)
        );
        let sent = (effect(&receipt), 1_250_u64.to_be_bytes().to_vec());
        assert_eq!(gateway.received(), std::slice::from_ref(&sent));
        let dispatched = order(&buyer, "PO-1");
        assert_eq!(
            (dispatched.total_cents, dispatched.state.as_str()),
            (1_250, DISPATCHED)
        );
        // A held receipt keeps its publication; release it before retiring.
        drop((receipt, buyer));
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
        let Some(path) = location else { continue };

        let reopened_gateway = Arc::new(Gateway::default());
        let home = program::open(Some(path), &clock, Some(reopened_gateway.clone()));
        let buyer = session(&home, &clock);
        assert_eq!(order(&buyer, "PO-1").state, DISPATCHED);
        let receipt = dispatch(&buyer, "PO-2", 2_500);
        assert_eq!(
            posture(&receipt),
            Some(WorthQueryExternalDispatchPostureKind::Completed)
        );
        let resent = (effect(&receipt), 2_500_u64.to_be_bytes().to_vec());
        assert_eq!(reopened_gateway.received(), [resent]);
        assert_eq!(
            gateway.received(),
            [sent],
            "the earlier opening's gateway hears nothing more"
        );
        // A held receipt keeps its publication; release it before retiring.
        drop((receipt, buyer));
        home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    }
}

#[test]
fn a_program_home_without_a_transport_commits_the_effect_and_contacts_no_one() {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(None, &clock, None);
    let buyer = session(&home, &clock);
    let receipt = dispatch(&buyer, "PO-3", 3_300);
    effect(&receipt);
    assert_eq!(posture(&receipt), None);
    assert_eq!(order(&buyer, "PO-3").state, DISPATCHED);
    assert_eq!(
        order(&buyer, "PO-2"),
        OrderView {
            po_number: "PO-2".to_owned(),
            total_cents: ORDERS[1].1,
            state: DRAFTED.to_owned(),
        }
    );
    drop((receipt, buyer));
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}

#[test]
fn borrowed_and_owned_sessions_lend_the_principal_they_act_as() {
    let clock = WorthQueryAdmissionClock::system();
    let gateway = Arc::new(Gateway::default());
    let home = program::open(None, &clock, Some(gateway.clone()));
    let buyer = session(&home, &clock);
    let local = program::local_buyer();
    assert_eq!(buyer.principal().identity(), local.identity());
    assert_eq!(buyer.current_principal().identity(), local.identity());
    let owned = buyer.clone().into_owned();
    assert_eq!(owned.principal().identity(), local.identity());
    assert_eq!(
        owned.principal().expires_at(),
        buyer.principal().expires_at()
    );

    // The lent proof is the one a Home call taking a principal acts under.
    let again = home.session(owned.principal());
    let receipt = dispatch(&again, "PO-1", 1_100);
    assert_eq!(
        gateway.received(),
        [(effect(&receipt), 1_100_u64.to_be_bytes().to_vec())]
    );
    drop((receipt, again, owned, buyer));
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}

#[test]
fn a_record_column_scopes_a_binding_and_workflow_requirements_guard_it() {
    let guarded = ApplicationWorkflowExecutionRequirements::occurrence_only();
    let hold = <HoldOrderBinding as ApplicationMutationBinding<DeskSchema>>::WORKFLOW_POSTURE;
    let issue = <IssueOrderBinding as ApplicationMutationBinding<DeskSchema>>::WORKFLOW_POSTURE;
    for posture in [hold, issue] {
        assert!(posture.requires_workflow_authority());
        assert_eq!(posture.execution_requirements(), guarded);
    }
    let direct = <DispatchOrderBinding as ApplicationMutationBinding<DeskSchema>>::WORKFLOW_POSTURE;
    assert!(direct.requires_program() && !direct.requires_workflow_authority());

    let column = OrderRow::COL.po_number;
    let scoped = <HoldOrderBinding as ApplicationMutationBinding<DeskSchema>>::scope_field();
    assert_eq!(
        (scoped.entity(), scoped.field()),
        (column.entity(), column.field())
    );
    let held = HoldOrder {
        po_number: "PO-7".to_owned(),
    };
    let (field, value) = held.scope_binding().into_field_parts(&());
    assert_eq!((field.field(), value.as_str()), (column.field(), "PO-7"));
}
