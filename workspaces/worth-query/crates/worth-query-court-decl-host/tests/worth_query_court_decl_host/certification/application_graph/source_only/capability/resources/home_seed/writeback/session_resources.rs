//! Consumer journey through the funded Session resource and writeback entrances.
use super::*;
use worth_query_host::facade::application_entry::WorthQueryGovernedReadAccess;
use worth_query_testkit_certification_operation::facade::certification::source_only::capability::readback::ReadBinding;

#[test]
fn session_resource_result_can_be_retained_and_written_back() {
    let directory = std::env::temp_dir().join(format!(
        "worth-session-resource-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(256 << 20)),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial);
    let contacts = Arc::new(Contacts::default());
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request(
            directory.clone(),
            contacts.clone(),
            Arc::new(AtomicUsize::new(0)),
        )
        .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| {
        let phase = refused.phase();
        panic!(
            "fixture opening refused: {}; preparation: {:?}; Native schema: {:?}",
            phase.detail(),
            phase.preparation_denial(),
            phase.native_preparation_denial()
        );
    });
    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let session = home.session(&actor);
    let exhausted =
        session
            .clone()
            .with_budget(worth_query_host::facade::runtime::ExecutionBudget::new(
                std::num::NonZeroUsize::MIN,
                Some(0),
                Some(0),
            ));
    assert!(!matches!(
        exhausted
            .resources()
            .with_request(|resources| resources.start::<Resource>(99)),
        Ok(Ok(_))
    ));
    assert_eq!(contacts.resource.counts(), (0, 0, 0));
    let access = WorthQueryGovernedReadAccess::new(
        metadata::ResourceDisclosure::reference(),
        metadata::InspectResource::reference(),
        metadata::MetadataInput {
            identity: DOCUMENT_IDENTITY.to_owned(),
        },
    );
    let metadata = || {
        session
            .admit_read_access::<ReadBinding, _, _, _>(&access)
            .unwrap()
    };
    let (staged, mut handle) = session
        .resources()
        .with_request(|resources| {
            // This installed definition specifies all twelve policy families.
            let mut handle = resources.start::<Resource>(41).unwrap_or_else(|stop| {
                panic!("resource start refused: {:?}", stop.into_parts().1.kind())
            });
            let identity = handle.obligation_identity().unwrap();
            assert_eq!(contacts.resource.input(0), 41);
            contacts.resource.send(0, 23).unwrap();
            resources.advance(&mut handle).unwrap();
            let state = resources
                .retained_state_governed::<Resource, _, _, _>(&41, identity, metadata())
                .unwrap();
            assert!(!state.released);
            assert!(resources
                .discharge_retained::<Resource>(&41, identity)
                .is_err());
            let result = resources
                .with_result_governed(&handle.receipt(), metadata(), |value| *value)
                .unwrap();
            assert_eq!(result, Some(23));
            let staged = resources
                .prepare_result_writeback_governed(&handle.receipt(), metadata(), None, effect)
                .unwrap()
                .unwrap();
            (staged, handle)
        })
        .unwrap();
    {
        let authority = session
            .truth_writeback_authority(mutation, |_| false)
            .unwrap();
        assert!(authority.writeback_resource(&staged).committed().is_some());
    }
    drop(staged);
    assert_eq!(
        session
            .query(ReadRetention {
                identity: DOCUMENT_IDENTITY.to_owned()
            })
            .unwrap()[0]
            .retention_days,
        23,
    );
    let selected = session.pin_snapshot().unwrap().selected_commit().clone();
    let publications = home
        .streams()
        .performed_publication_page(&session, None, std::num::NonZeroUsize::new(16).unwrap())
        .unwrap();
    assert!(publications
        .rows()
        .iter()
        .any(|row| row.commit().identity() == &selected));
    drop(publications);
    session.resources().close_occurrence(&mut handle).unwrap();
    {
        use std::error::Error;
        use worth_query_host::facade::{DenialClass, Reportable, SessionResourceCloseDenial};

        let Err(denial @ SessionResourceCloseDenial::Close(_)) =
            session.resources().close_occurrence(&mut handle)
        else {
            panic!("closing a released occurrence must refuse at the resource owner");
        };
        let SessionResourceCloseDenial::Close(cause) = &denial else {
            unreachable!()
        };
        assert!(Error::source(&denial)
            .and_then(|source| {
                source.downcast_ref::<
                worth_query_host::facade::primary_graph::WorthQueryResourceActionDenial,
            >()
            })
            .is_some_and(|source| std::ptr::eq(source, cause.as_ref())));
        assert_eq!(cause.denial_class(), DenialClass::NotFound);
        assert_eq!(denial.denial_class(), DenialClass::NotFound);
    }

    let (mut pending, mut sibling) = session
        .resources()
        .with_request(|resources| {
            let pending = resources.start::<Resource>(42).unwrap_or_else(|stop| {
                panic!(
                    "first pending occurrence refused: {:?}",
                    stop.into_parts().1.kind()
                )
            });
            let sibling = resources.start::<Resource>(43).unwrap_or_else(|stop| {
                panic!(
                    "second pending occurrence refused: {:?}",
                    stop.into_parts().1.kind()
                )
            });
            (pending, sibling)
        })
        .unwrap();
    assert_eq!(contacts.resource.input(1), 42);
    assert_eq!(contacts.resource.input(2), 43);
    session.resources().close_occurrence(&mut pending).unwrap();
    assert!(
        contacts.resource.send(1, 99).is_err(),
        "the closed occurrence fences its sender"
    );
    contacts
        .resource
        .send(2, 24)
        .expect("the sibling still accepts its own completion");
    session
        .resources()
        .with_request(|resources| {
            resources.advance(&mut sibling).unwrap();
            let value = resources
                .with_result_governed(&sibling.receipt(), metadata(), |value| *value)
                .unwrap();
            assert_eq!(value, Some(24));
        })
        .unwrap();
    session.resources().close_occurrence(&mut sibling).unwrap();
    home.close(&execution).unwrap().reclaim();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn resource_close_denial_preserves_its_funding_cause() {
    use std::error::Error;
    use worth_query_host::facade::{
        application_contribution::{
            WorthQueryAdvancementDenial, WorthQueryManagedComputationInterruption,
        },
        DenialClass, DiagnosticDetail, ReportProjection, SessionResourceCloseDenial,
    };

    let cause = WorthQueryAdvancementDenial::Interrupted(
        WorthQueryManagedComputationInterruption::Cancelled,
    );
    let denial = SessionResourceCloseDenial::Funding(cause);
    assert_eq!(
        denial.to_string(),
        "The resource occurrence could not close."
    );
    assert_eq!(
        denial
            .source()
            .unwrap()
            .downcast_ref::<WorthQueryAdvancementDenial>(),
        Some(&cause)
    );
    let report = denial.to_operator_report(DiagnosticDetail::Standard);
    assert_eq!(report.denial_class(), DenialClass::Cancelled);
}
