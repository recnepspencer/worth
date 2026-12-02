use super::super::{
    WorthQueryInstalledPackageIndexDenial, WorthQueryInstalledPackageIndexDenialKind,
};
use crate::application_schema::WorthQueryApplicationValueBindingInstallationDenialKind as ValueBindingDenialKind;
use crate::application_schema::{
    ApplicationSchemaCompilationDenial, WorthQueryApplicationSchemaContractCatalogDenial,
    WorthQueryApplicationSchemaContractCatalogDenialKind as CatalogDenialKind,
    WorthQueryInstalledApplicationSchemaDenial, WorthQueryInstalledApplicationSchemaDenialKind,
};

pub(super) fn map_compilation_denial(
    schema: &str,
    denial: ApplicationSchemaCompilationDenial,
) -> WorthQueryInstalledApplicationSchemaDenial {
    let canonical_denial = match &denial {
        ApplicationSchemaCompilationDenial::Canonical(cause) => Some(*cause),
        ApplicationSchemaCompilationDenial::Query(denial) => denial.canonical_denial().copied(),
        ApplicationSchemaCompilationDenial::Operation(denial) => denial.canonical_denial().copied(),
        ApplicationSchemaCompilationDenial::Resource(denial) => denial.canonical_denial().copied(),
        ApplicationSchemaCompilationDenial::Capability(denial) => {
            denial.canonical_denial().copied()
        }
        _ => None,
    };
    let operation_denial = match &denial {
        ApplicationSchemaCompilationDenial::Operation(denial) => Some(denial.clone()),
        _ => None,
    };
    let (kind, subject) = match denial {
        ApplicationSchemaCompilationDenial::CascadeAuthority(gap) => {
            return WorthQueryInstalledApplicationSchemaDenial::missing_cascade_authority(gap);
        }
        ApplicationSchemaCompilationDenial::DerivedSourceUnavailable(subject) => (
            WorthQueryInstalledApplicationSchemaDenialKind::DerivedSourceUnavailable,
            subject,
        ),
        ApplicationSchemaCompilationDenial::Resource(denial) => (
            WorthQueryInstalledApplicationSchemaDenialKind::ResourceInstallationDenied,
            denial.subject().to_string(),
        ),
        ApplicationSchemaCompilationDenial::Capability(denial) => {
            let kind = match denial.kind() {
                crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::CanonicalEntryLimitExceeded => {
                    WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEntryBudgetExceeded
                }
                crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::CanonicalByteLimitExceeded => {
                    WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEncodedByteBudgetExceeded
                }
                crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::CapabilityNotInstalled
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::CapabilityMeaningChanged
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::ForeignRuntime
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::StaleGeneration
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::PackageIdentityChanged
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::SchemaMeaningChanged
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::CanonicalDigestSlotRejected
                | crate::application_capability::WorthQueryApplicationCapabilityInstallationDenialKind::AuthorityMismatch => {
                    WorthQueryInstalledApplicationSchemaDenialKind::CapabilityInstallationDenied
                }
            };
            (kind, denial.subject().to_string())
        }
        ApplicationSchemaCompilationDenial::Canonical(
            worth_foundational::facade::CanonicalDigestDerivationDenial::EntryLimitExceeded {
                ..
            },
        ) => (
            WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEntryBudgetExceeded,
            schema.to_string(),
        ),
        ApplicationSchemaCompilationDenial::Canonical(
            worth_foundational::facade::CanonicalDigestDerivationDenial::EncodedByteLimitExceeded {
                ..
            },
        ) => (
            WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEncodedByteBudgetExceeded,
            schema.to_string(),
        ),
        ApplicationSchemaCompilationDenial::Canonical(
            worth_foundational::facade::CanonicalDigestDerivationDenial::AllocationUnavailable
            | worth_foundational::facade::CanonicalDigestDerivationDenial::LengthOverflow
            | worth_foundational::facade::CanonicalDigestDerivationDenial::UnsupportedAlgorithm
            | worth_foundational::facade::CanonicalDigestDerivationDenial::RuleVersionMismatch
            | worth_foundational::facade::CanonicalDigestDerivationDenial::InputDomainMismatch
            | worth_foundational::facade::CanonicalDigestDerivationDenial::InputShapeMismatch,
        ) => (
            WorthQueryInstalledApplicationSchemaDenialKind::CanonicalDigestSlotRejected,
            schema.to_string(),
        ),
        ApplicationSchemaCompilationDenial::Contribution(_) => (
            WorthQueryInstalledApplicationSchemaDenialKind::SchemaMeaningChanged,
            schema.to_string(),
        ),
        ApplicationSchemaCompilationDenial::Query(denial) => {
            let kind = match denial.kind() {
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::InvalidInspectionDefinition => WorthQueryInstalledApplicationSchemaDenialKind::InvalidInspectionDefinition,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::InspectionBindingMeaningChanged => WorthQueryInstalledApplicationSchemaDenialKind::InspectionBindingMeaningChanged,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::InspectionUnavailable => WorthQueryInstalledApplicationSchemaDenialKind::InspectionUnavailable,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::InvalidManagedIndexDefinition => WorthQueryInstalledApplicationSchemaDenialKind::InvalidManagedIndexDefinition,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::ManagedIndexBindingMeaningChanged => WorthQueryInstalledApplicationSchemaDenialKind::ManagedIndexBindingMeaningChanged,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::ManagedIndexSourceUnsupported => WorthQueryInstalledApplicationSchemaDenialKind::ManagedIndexSourceUnsupported,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::ManagedIndexParentUnsupported => WorthQueryInstalledApplicationSchemaDenialKind::ManagedIndexParentUnsupported,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::ManagedIndexUnavailable => WorthQueryInstalledApplicationSchemaDenialKind::ManagedIndexUnavailable,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::CanonicalEntryBudgetExceeded => WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEntryBudgetExceeded,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::CanonicalEncodedByteBudgetExceeded => WorthQueryInstalledApplicationSchemaDenialKind::CanonicalEncodedByteBudgetExceeded,
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::CanonicalDigestSlotRejected => WorthQueryInstalledApplicationSchemaDenialKind::CanonicalDigestSlotRejected,
                _ => WorthQueryInstalledApplicationSchemaDenialKind::QueryInstallationDenied,
            };
            (kind, denial.subject().to_string())
        }
        ApplicationSchemaCompilationDenial::Operation(denial) => (
            if denial.kind()==crate::application_operation::WorthQueryApplicationOperationInstallationDenialKind::PreImageDemandNotCoveredByAuthoredAnchors {
                WorthQueryInstalledApplicationSchemaDenialKind::PreImageDemandNotCoveredByAuthoredAnchors
            } else { WorthQueryInstalledApplicationSchemaDenialKind::OperationInstallationDenied },
            denial.operation().to_string(),
        ),
        ApplicationSchemaCompilationDenial::ValueBinding(denial) => {
            let kind = match denial.kind() {
                ValueBindingDenialKind::MissingContentBinding => WorthQueryInstalledApplicationSchemaDenialKind::ContentBindingMissing,
                ValueBindingDenialKind::DuplicateContentFormat => WorthQueryInstalledApplicationSchemaDenialKind::ContentFormatDuplicate,
                ValueBindingDenialKind::ContentFormatMismatch => WorthQueryInstalledApplicationSchemaDenialKind::ContentFormatMismatch,
                ValueBindingDenialKind::MissingBinding => {
                    WorthQueryInstalledApplicationSchemaDenialKind::FieldBindingMissing
                }
                ValueBindingDenialKind::UnexpectedBinding => {
                    WorthQueryInstalledApplicationSchemaDenialKind::FieldBindingUnexpected
                }
                ValueBindingDenialKind::ContractMismatch => {
                    WorthQueryInstalledApplicationSchemaDenialKind::FieldBindingContractMismatch
                }
                ValueBindingDenialKind::NativeContractMissing => {
                    WorthQueryInstalledApplicationSchemaDenialKind::FieldBindingNativeContractMissing
                }
            };
            (kind, denial.subject().to_string())
        }
        ApplicationSchemaCompilationDenial::Naming(denial) => {
            use worth_query_declaration::facade::application_naming::{
                ApplicationGroupSchemeDenial as GroupDenial,
                ApplicationNameSchemeDenial as NamingDenial,
            };
            let (kind, subject) = match denial {
                GroupDenial::Scheme(inner) => match inner {
                    NamingDenial::CyclicRoleOrder { scheme_id, .. } => (
                        WorthQueryInstalledApplicationSchemaDenialKind::NamingSchemeCyclicRoleOrder,
                        scheme_id,
                    ),
                    NamingDenial::MissingSplitDiscriminator { scheme_id } => (
                        WorthQueryInstalledApplicationSchemaDenialKind::NamingSchemeMissingSplitDiscriminator,
                        scheme_id,
                    ),
                    NamingDenial::DuplicateScheme { scheme_id, .. } => (
                        WorthQueryInstalledApplicationSchemaDenialKind::NamingSchemeDuplicate,
                        scheme_id,
                    ),
                    NamingDenial::InvalidSchemeIdentifier { scheme_id }
                    | NamingDenial::InvalidSubjectName { scheme_id, .. }
                    | NamingDenial::EmptyRoleOrder { scheme_id }
                    | NamingDenial::InvalidRoleName { scheme_id, .. }
                    | NamingDenial::InvalidDiscriminatorIdentity { scheme_id, .. }
                    | NamingDenial::UndeclaredRoleDependency { scheme_id, .. }
                    | NamingDenial::MissingSubjectTarget { scheme_id, .. } => (
                        WorthQueryInstalledApplicationSchemaDenialKind::NamingSchemeInvalid,
                        scheme_id,
                    ),
                },
                GroupDenial::MissingContinuityRole { scheme_id, .. }
                | GroupDenial::UndeclaredContinuityRole { scheme_id, .. }
                | GroupDenial::AmbiguousContinuityRole { scheme_id, .. } => (
                    WorthQueryInstalledApplicationSchemaDenialKind::NamingSchemeInvalid,
                    scheme_id,
                ),
            };
            (kind, subject)
        }
    };
    let mut denial = WorthQueryInstalledApplicationSchemaDenial::new(kind, subject);
    if let Some(cause) = canonical_denial {
        denial = denial.with_canonical_denial(cause);
    }
    match operation_denial {
        Some(cause) => denial.with_operation_denial(cause),
        None => denial,
    }
}

pub(super) fn map_index_denial_to_schema_denial(
    denial: WorthQueryInstalledPackageIndexDenial,
) -> WorthQueryInstalledApplicationSchemaDenial {
    let kind = match denial.kind() {
        WorthQueryInstalledPackageIndexDenialKind::DomainNotInstalled => {
            WorthQueryInstalledApplicationSchemaDenialKind::DomainNotInstalled
        }
        WorthQueryInstalledPackageIndexDenialKind::ForeignRuntime => {
            WorthQueryInstalledApplicationSchemaDenialKind::ForeignRuntime
        }
        WorthQueryInstalledPackageIndexDenialKind::StaleGeneration => {
            WorthQueryInstalledApplicationSchemaDenialKind::StaleGeneration
        }
        WorthQueryInstalledPackageIndexDenialKind::PackageIdentityChanged => {
            WorthQueryInstalledApplicationSchemaDenialKind::PackageIdentityChanged
        }
        WorthQueryInstalledPackageIndexDenialKind::AdmissionIdentityChanged => {
            WorthQueryInstalledApplicationSchemaDenialKind::AdmissionIdentityChanged
        }
        WorthQueryInstalledPackageIndexDenialKind::AuthorityMismatch => {
            WorthQueryInstalledApplicationSchemaDenialKind::AuthorityMismatch
        }
        WorthQueryInstalledPackageIndexDenialKind::AuthorityEntropyUnavailable
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingPackage
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingAdmissionProfile
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingDefinition
        | WorthQueryInstalledPackageIndexDenialKind::OperationNotInstalled
        | WorthQueryInstalledPackageIndexDenialKind::OperationSemanticsChanged
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingArtifactContract
        | WorthQueryInstalledPackageIndexDenialKind::ArtifactContractNotInstalled
        | WorthQueryInstalledPackageIndexDenialKind::ArtifactContractSemanticsChanged
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingApplicationSchema
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateAspectIdentity
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateAspectLocus
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateFieldLocus
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaAspectRevisionZero
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaMissingAspectFieldClosure
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaFieldWithoutAspect
        | WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaInvalidAspectContract
        | WorthQueryInstalledPackageIndexDenialKind::ConflictingConditionalApplicationOperation
        | WorthQueryInstalledPackageIndexDenialKind::ConditionalApplicationOperationNotInstalled
        | WorthQueryInstalledPackageIndexDenialKind::ConditionalApplicationOperationMeaningChanged
        | WorthQueryInstalledPackageIndexDenialKind::CanonicalEntryBudgetExceeded
        | WorthQueryInstalledPackageIndexDenialKind::CanonicalEncodedByteBudgetExceeded
        | WorthQueryInstalledPackageIndexDenialKind::CanonicalDigestSlotRejected => {
            WorthQueryInstalledApplicationSchemaDenialKind::SchemaMeaningChanged
        }
    };
    WorthQueryInstalledApplicationSchemaDenial::new(kind, denial.subject())
}

pub(in crate::installed_index) fn map_catalog_denial_to_index_denial(
    denial: WorthQueryApplicationSchemaContractCatalogDenial,
) -> WorthQueryInstalledPackageIndexDenial {
    let kind = match denial.kind() {
        CatalogDenialKind::DuplicateAspectIdentity => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateAspectIdentity
        }
        CatalogDenialKind::DuplicateAspectLocus => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateAspectLocus
        }
        CatalogDenialKind::DuplicateFieldLocus => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaDuplicateFieldLocus
        }
        CatalogDenialKind::RevisionZero => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaAspectRevisionZero
        }
        CatalogDenialKind::MissingAspectFieldClosure => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaMissingAspectFieldClosure
        }
        CatalogDenialKind::FieldWithoutAspect => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaFieldWithoutAspect
        }
        CatalogDenialKind::CanonicalEntryBudgetExceeded => {
            WorthQueryInstalledPackageIndexDenialKind::CanonicalEntryBudgetExceeded
        }
        CatalogDenialKind::CanonicalEncodedByteBudgetExceeded => {
            WorthQueryInstalledPackageIndexDenialKind::CanonicalEncodedByteBudgetExceeded
        }
        CatalogDenialKind::InvalidAspectKey
        | CatalogDenialKind::InvalidFieldKey
        | CatalogDenialKind::InvalidAspectShape
        | CatalogDenialKind::ProjectionMaskRejected
        | CatalogDenialKind::CanonicalContractRejected
        | CatalogDenialKind::UnsupportedRecordBinding => {
            WorthQueryInstalledPackageIndexDenialKind::ApplicationSchemaInvalidAspectContract
        }
    };
    WorthQueryInstalledPackageIndexDenial::new(kind, denial.subject())
}

pub(in crate::installed_index) fn map_schema_digest_denial_to_index_denial(
    schema: &str,
    denial: worth_foundational::facade::CanonicalDigestDerivationDenial,
) -> WorthQueryInstalledPackageIndexDenial {
    let kind = match denial {
        worth_foundational::facade::CanonicalDigestDerivationDenial::EntryLimitExceeded {
            ..
        } => WorthQueryInstalledPackageIndexDenialKind::CanonicalEntryBudgetExceeded,
        worth_foundational::facade::CanonicalDigestDerivationDenial::EncodedByteLimitExceeded {
            ..
        } => WorthQueryInstalledPackageIndexDenialKind::CanonicalEncodedByteBudgetExceeded,
        worth_foundational::facade::CanonicalDigestDerivationDenial::AllocationUnavailable
        | worth_foundational::facade::CanonicalDigestDerivationDenial::LengthOverflow
        | worth_foundational::facade::CanonicalDigestDerivationDenial::UnsupportedAlgorithm
        | worth_foundational::facade::CanonicalDigestDerivationDenial::RuleVersionMismatch
        | worth_foundational::facade::CanonicalDigestDerivationDenial::InputDomainMismatch
        | worth_foundational::facade::CanonicalDigestDerivationDenial::InputShapeMismatch => {
            WorthQueryInstalledPackageIndexDenialKind::CanonicalDigestSlotRejected
        }
    };
    WorthQueryInstalledPackageIndexDenial::new(kind, schema)
}

#[cfg(test)]
mod tests {
    use crate::application_schema::{
        WorthQueryApplicationSchemaContractCatalogDenial,
        WorthQueryApplicationSchemaContractCatalogDenialKind as CatalogKind,
    };
    use crate::installed_index::WorthQueryInstalledPackageIndexDenialKind as IndexKind;

    use super::map_catalog_denial_to_index_denial;

    #[test]
    fn real_capability_budget_refusals_keep_their_cause_through_schema_mapping() {
        use crate::application_schema::ApplicationSchemaCompilationDenial;
        for (expected_kind, denial) in
            crate::application_capability::tests::budgets::over_limit_denials()
        {
            assert_eq!(denial.kind(), expected_kind);
            let cause = *denial
                .canonical_denial()
                .expect("real canonical budget cause");
            let subject = denial.subject().to_owned();
            let mapped = super::map_compilation_denial(
                "capability-budget-schema",
                ApplicationSchemaCompilationDenial::Capability(denial),
            );
            assert_eq!(mapped.canonical_denial(), Some(&cause));
            assert_eq!(mapped.subject(), subject);
        }
    }

    #[test]
    fn a_refused_operation_keeps_its_typed_denial_through_schema_mapping() {
        use crate::application_operation::{
            WorthQueryApplicationOperationInstallationDenial as OperationDenial,
            WorthQueryApplicationOperationInstallationDenialKind as OperationKind,
        };
        use crate::application_schema::ApplicationSchemaCompilationDenial;
        let refused = OperationDenial::new(OperationKind::MissingAuthorizationContract, "Scrap");
        let mapped = super::map_compilation_denial(
            "authorization-schema",
            ApplicationSchemaCompilationDenial::Operation(refused.clone()),
        );
        assert_eq!(mapped.subject(), "Scrap");
        assert_eq!(mapped.operation_denial(), Some(&refused));
        let source = std::error::Error::source(&mapped).expect("the operation refusal");
        assert_eq!(source.downcast_ref::<OperationDenial>(), Some(&refused));
    }

    #[test]
    fn canonical_catalog_budget_denials_keep_their_exact_public_kind() {
        for (catalog, expected) in [
            (
                CatalogKind::CanonicalEntryBudgetExceeded,
                IndexKind::CanonicalEntryBudgetExceeded,
            ),
            (
                CatalogKind::CanonicalEncodedByteBudgetExceeded,
                IndexKind::CanonicalEncodedByteBudgetExceeded,
            ),
        ] {
            let denial = WorthQueryApplicationSchemaContractCatalogDenial::new(catalog, "budget");
            assert_eq!(map_catalog_denial_to_index_denial(denial).kind(), expected);
        }
    }
}
