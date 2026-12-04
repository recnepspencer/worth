//! Compare ordinary reads and cold pinned reads of the same admitted truth.
use std::num::NonZeroUsize;

use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationQueryRequest, WorthQueryApplicationRequestExt as _,
        WorthQueryApplicationRequestQueryDenial, WorthQueryApplicationRequestQueryDenialKind,
    },
    primary_graph::{
        WorthQueryApplicationQueryAdmissionDenialKind, WorthQueryOperationAuthorizationDenialKind,
    },
};

use super::super::retained_basis_cursor_disclosure_query::{
    InspectVault, ReadVault, ReadVaultAccess,
};
use super::super::retained_basis_cursor_disclosure_schema::HiddenSchema;
use super::super::retained_point_disclosure::{VaultPointRead, VaultPointRow};
use super::{Pin, Runtime, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Refusal {
    Authority(WorthQueryOperationAuthorizationDenialKind),
    RetiredPin,
    Principal,
}

pub(super) fn compared(
    graph: &Runtime,
    reader: &Session<'_>,
    pin: Option<&Pin>,
    disclosure: u64,
) -> Result<(Vec<VaultPointRow>, u64), Refusal> {
    let point = || VaultPointRead { vault: "v1".into() };
    let read =
        |query: WorthQueryApplicationQueryRequest<'_, '_, '_, HiddenSchema, VaultPointRead>,
         limit: Option<NonZeroUsize>| {
            let query = match limit {
                Some(limit) => query.limit_results(limit),
                None => query,
            };
            query.execute_governed(
                ReadVault::reference(),
                InspectVault::reference(),
                ReadVaultAccess {
                    vault: "v1".into(),
                    disclosure,
                },
            )
        };
    let scope = reader.fresh_scope();
    let request = reader.request(&scope);
    let observe = |basis: Option<&Pin>, limit| {
        let result = match basis {
            Some(pin) => read(request.at(pin).query(point()), limit),
            None => read(request.query(point()), limit),
        };
        result
            .map(|published| {
                let version = published.receipt().inspect().basis().version();
                (published.into_rows(), version)
            })
            .map_err(|denial| match denial {
                WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(denial) => {
                    Refusal::Authority(denial.kind())
                }
                WorthQueryApplicationRequestQueryDenial::Admission(denial)
                    if denial.kind()
                        == WorthQueryApplicationQueryAdmissionDenialKind::ForeignBasis =>
                {
                    Refusal::RetiredPin
                }
                denial
                    if denial.kind()
                        == WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution =>
                {
                    Refusal::Principal
                }
                other => panic!("unexpected query denial: {other:?}"),
            })
    };
    let actual = observe(pin, None);
    // A retained observation disables live-head principal and Native scope
    // custody reuse. Pin the current head when there is no caller pin.
    let current;
    let oracle_pin = match pin {
        Some(pin) => pin,
        None => {
            current = graph
                .with_host_advancement(|phase| request.retain_read(&phase))
                .expect("host phase")
                .expect("pin the live head for the oracle");
            &current
        }
    };
    assert_eq!(actual, observe(Some(oracle_pin), Some(NonZeroUsize::MIN)));
    if let Ok((_, version)) = &actual {
        assert_eq!(*version, oracle_pin.relational_snapshot_version().as_u64());
    }
    actual
}
