//! Compare ordinary and explicitly limited reads on the same admitted basis.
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
use super::{Pin, Session};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Refusal {
    Authority(WorthQueryOperationAuthorizationDenialKind),
    RetiredPin,
    Principal,
}

pub(super) fn compared(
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
    let observe = |limit| {
        let result = match pin {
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
    let actual = observe(None);
    assert_eq!(actual, observe(Some(NonZeroUsize::MIN)));
    actual
}
