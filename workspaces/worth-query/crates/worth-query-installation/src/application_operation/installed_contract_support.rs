use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaBindingIdentity,
};

use crate::application_schema::WorthQueryInstalledApplicationSchema;
use crate::authority_cryptography::{
    AuthoritySeal, AuthoritySealDomain, AuthorityTranscript, PackageAuthorityKey,
};
use crate::canonical_digest_derivation::InstallationCanonicalIdentityBasis;
use crate::graph_obligation::{
    WorthQueryGraphObligationInstallationDenial, WorthQueryInstalledGraphCapabilityRequirement,
    WorthQueryInstalledGraphObligationSetIdentity,
};

use super::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind,
    WorthQueryInstalledApplicationOperationAuthorization,
};

pub(super) fn operation_authorization(
    operation: &str,
    ability_count: usize,
    capability_count: usize,
    principal_only: bool,
) -> Result<
    WorthQueryInstalledApplicationOperationAuthorization,
    WorthQueryApplicationOperationInstallationDenial,
> {
    match (ability_count > 0, capability_count > 0, principal_only) {
        (true, true, _) | (true, _, true) | (_, true, true) => Err(operation_denial(
            WorthQueryApplicationOperationInstallationDenialKind::ConflictingAuthorizationContract,
            operation,
        )),
        (true, false, false) => Ok(WorthQueryInstalledApplicationOperationAuthorization::Abilities),
        (false, true, false) => {
            Ok(WorthQueryInstalledApplicationOperationAuthorization::Capability)
        }
        (false, false, true) => Ok(WorthQueryInstalledApplicationOperationAuthorization::Principal),
        (false, false, false) => Err(operation_denial(
            WorthQueryApplicationOperationInstallationDenialKind::MissingAuthorizationContract,
            operation,
        )),
    }
}

pub(super) fn authority_identity(
    key: &PackageAuthorityKey,
    identity: &ApplicationSchemaBindingIdentity,
    operation: &str,
    input_type: &str,
    obligations: &WorthQueryInstalledGraphObligationSetIdentity,
) -> AuthoritySeal {
    authority_transcript(key, identity, operation, input_type, obligations).finish()
}

/// The identity of an installed operation's definition: its package, schema,
/// operation and input type.
///
/// Unlike the authority seal it names no installation key and no runtime, so
/// every runtime that installs the same package derives the same value, before
/// and after a restore or reopen. Durable records that must match the same
/// request in a later runtime bind this identity, never the seal.
pub(super) fn definition_identity(
    budget: worth_foundational::facade::CanonicalDigestWorkBudget,
    identity: &ApplicationSchemaBindingIdentity,
    operation: &str,
    input_type: &str,
) -> Result<[u8; 32], WorthQueryApplicationOperationInstallationDenial> {
    derive_definition_identity(budget, identity, operation, input_type).map_err(|denial| {
        graph_obligation_denial(
            operation,
            WorthQueryGraphObligationInstallationDenial::Canonical(denial),
        )
    })
}

fn derive_definition_identity(
    budget: worth_foundational::facade::CanonicalDigestWorkBudget,
    identity: &ApplicationSchemaBindingIdentity,
    operation: &str,
    input_type: &str,
) -> Result<[u8; 32], worth_foundational::facade::CanonicalDigestDerivationDenial> {
    let mut basis = InstallationCanonicalIdentityBasis::new(
        "worth-query.installed-operation-definition",
        "worth-query-installed-operation-definition-v1",
        budget,
    );
    basis.digest("package", *identity.package_identity())?;
    basis.digest("schema", *identity.schema_identity())?;
    basis.text("operation", operation)?;
    basis.text("input-type", input_type)?;
    let (digest, _work) = basis.derive()?;
    Ok(*digest.bytes())
}

pub(super) fn authority_transcript(
    key: &PackageAuthorityKey,
    identity: &ApplicationSchemaBindingIdentity,
    operation: &str,
    input_type: &str,
    obligations: &WorthQueryInstalledGraphObligationSetIdentity,
) -> AuthorityTranscript {
    let mut transcript =
        AuthorityTranscript::new(key, AuthoritySealDomain::InstalledApplicationOperation);
    transcript.bytes("package", identity.package_identity().bytes());
    transcript.bytes("schema", identity.schema_identity().bytes());
    transcript.text("operation", operation);
    transcript.text("input-type", input_type);
    transcript.bytes("graph-obligations", obligations.bytes());
    transcript
}

pub(super) fn operation_capability_requirements<Schema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    operation: &str,
    input_type: &str,
) -> Vec<WorthQueryInstalledGraphCapabilityRequirement>
where
    Schema: ApplicationSchema,
{
    schema
        .capability_registry
        .values()
        .filter(|compiled| {
            compiled.contract().operation() == operation
                && compiled.contract().input_type() == input_type
        })
        .map(|compiled| {
            WorthQueryInstalledGraphCapabilityRequirement::new(
                compiled.identity().clone(),
                compiled.contract().clone(),
            )
        })
        .collect()
}

pub(super) fn graph_obligation_denial(
    operation: &str,
    denial: WorthQueryGraphObligationInstallationDenial,
) -> WorthQueryApplicationOperationInstallationDenial {
    let canonical_denial = match &denial {
        WorthQueryGraphObligationInstallationDenial::Canonical(cause) => Some(*cause),
        WorthQueryGraphObligationInstallationDenial::InvalidContract => None,
    };
    let kind = match denial {
        WorthQueryGraphObligationInstallationDenial::InvalidContract => {
            WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract
        }
        WorthQueryGraphObligationInstallationDenial::Canonical(
            worth_foundational::facade::CanonicalDigestDerivationDenial::EntryLimitExceeded {
                ..
            },
        ) => WorthQueryApplicationOperationInstallationDenialKind::CanonicalEntryBudgetExceeded,
        WorthQueryGraphObligationInstallationDenial::Canonical(
            worth_foundational::facade::CanonicalDigestDerivationDenial::EncodedByteLimitExceeded {
                ..
            },
        ) => {
            WorthQueryApplicationOperationInstallationDenialKind::CanonicalEncodedByteBudgetExceeded
        }
        WorthQueryGraphObligationInstallationDenial::Canonical(_) => {
            WorthQueryApplicationOperationInstallationDenialKind::CanonicalDigestSlotRejected
        }
    };
    let denial = operation_denial(kind, operation);
    match canonical_denial {
        Some(cause) => denial.with_canonical_denial(cause),
        None => denial,
    }
}

pub(super) fn operation_denial(
    kind: WorthQueryApplicationOperationInstallationDenialKind,
    operation: &str,
) -> WorthQueryApplicationOperationInstallationDenial {
    WorthQueryApplicationOperationInstallationDenial::new(kind, operation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_byte_refusal_keeps_its_attempted_and_maximum_counts() {
        let cause =
            worth_foundational::facade::CanonicalDigestDerivationDenial::EncodedByteLimitExceeded {
                maximum: 1_048_576,
                attempted: 1_048_577,
            };
        let denial = graph_obligation_denial(
            "apply-preserve",
            WorthQueryGraphObligationInstallationDenial::Canonical(cause),
        );
        assert_eq!(denial.canonical_denial(), Some(&cause));
        assert_eq!(denial.kind(), WorthQueryApplicationOperationInstallationDenialKind::CanonicalEncodedByteBudgetExceeded);
    }

    #[test]
    fn authorization_mode_is_an_exclusive_installed_lattice() {
        assert_eq!(
            operation_authorization("operation", 0, 0, false)
                .unwrap_err()
                .kind(),
            WorthQueryApplicationOperationInstallationDenialKind::MissingAuthorizationContract
        );
        assert_eq!(
            operation_authorization("operation", 1, 0, false).unwrap(),
            WorthQueryInstalledApplicationOperationAuthorization::Abilities
        );
        assert_eq!(
            operation_authorization("operation", 0, 1, false).unwrap(),
            WorthQueryInstalledApplicationOperationAuthorization::Capability
        );
        assert_eq!(
            operation_authorization("operation", 0, 0, true).unwrap(),
            WorthQueryInstalledApplicationOperationAuthorization::Principal
        );
        for (abilities, capabilities) in [(1, 0), (0, 1)] {
            assert_eq!(
                operation_authorization("operation", abilities, capabilities, true)
                    .unwrap_err()
                    .kind(),
                WorthQueryApplicationOperationInstallationDenialKind::ConflictingAuthorizationContract
            );
        }
        let denial = operation_authorization("operation", 1, 1, false).unwrap_err();
        assert_eq!(
            denial.kind(),
            WorthQueryApplicationOperationInstallationDenialKind::ConflictingAuthorizationContract
        );
    }
}
