use super::*;

#[test]
fn schema_transition_summary_derives_changed_strata_without_duplicate_noise() {
    let fingerprint = SchemaBoundaryFingerprint::new([11_u8; 32]);
    let artifact = SchemaTransitionArtifact::new(
        SchemaId("geom".to_string()),
        SchemaVersionId(2),
        SchemaId("geom".to_string()),
        SchemaVersionId(3),
        vec![
            SchemaDiffAtom::new(
                SchemaElementRef::new(
                    SchemaElementKind::Field,
                    SchemaId("geom".to_string()),
                    SchemaVersionId(3),
                    None,
                    Arc::<str>::from("length_units"),
                ),
                vec![
                    SchemaStratum::ValueDomain,
                    SchemaStratum::PublicationContract,
                ],
                SchemaPublicationImpact::ObservableSurfaceChanged,
                SchemaSubscriberImpact::RenegotiationRequired,
                HistoricalInterpretationSensitivity::SensitiveToValueMeaning,
                SchemaDiffDetail::FreeText {
                    detail: Arc::<str>::from("unit semantics widened").into(),
                    declared_intent: FreeFormSchemaDiffIntent::StructuralContinuityDenied,
                },
            ),
            SchemaDiffAtom::new(
                SchemaElementRef::new(
                    SchemaElementKind::ProjectionContract,
                    SchemaId("geom".to_string()),
                    SchemaVersionId(3),
                    None,
                    Arc::<str>::from("mass-properties"),
                ),
                vec![SchemaStratum::PublicationContract],
                SchemaPublicationImpact::ProjectionContractChanged,
                SchemaSubscriberImpact::ConsumableSurfaceChanged,
                HistoricalInterpretationSensitivity::SensitiveToPublicationMeaning,
                SchemaDiffDetail::ProjectionContractChanged {
                    projection_name: Arc::<str>::from("mass-properties").into(),
                },
            ),
        ],
        SchemaContinuationDescriptor::new(
            fingerprint,
            SchemaBridgeDescriptor::new(
                fingerprint,
                DescriptorSemanticsVersion::default(),
                DescriptorCanonicalBasisVersion::default(),
                SchemaContinuationClassification::RequireRenegotiation,
                SchemaBridgeabilityClassification::RenegotiationOnly,
                HistoricalInterpretationSensitivity::SensitiveToPublicationMeaning,
                vec![
                    SchemaStratum::ValueDomain,
                    SchemaStratum::PublicationContract,
                ],
            ),
            1,
        ),
        SchemaReconciliationDescriptor::new(
            DescriptorSemanticsVersion::default(),
            DescriptorCanonicalBasisVersion::default(),
            SchemaReconciliationClassification::Narrowing,
            SchemaReconciliationPolicy::RejectLossyNarrowing,
            SchemaLineageArtifact::new(
                SchemaId("geom".to_string()),
                SchemaVersionId(3),
                vec![SchemaId("geom".to_string())],
                vec![SchemaVersionId(2)],
                None,
                SchemaReconciliationOrderingMode::CanonicalizedPair,
                SchemaLineageOrderingSemantics::SymmetricResult,
            ),
        ),
    );

    let summary = SchemaTransitionSummary::from_artifact(&artifact);

    assert_eq!(summary.changed_atom_count, 2);
    assert_eq!(
        summary.changed_strata,
        vec![
            SchemaStratum::ValueDomain,
            SchemaStratum::PublicationContract
        ]
    );
    assert_eq!(
        summary.continuation,
        SchemaContinuationClassification::RequireRenegotiation
    );
}

#[test]
fn descriptor_semantics_policy_supports_explicit_historical_versions() {
    let policy = crate::schema::data::DescriptorSemanticsSupportPolicy::new(
        DescriptorSemanticsVersion(3),
        [DescriptorSemanticsVersion(1), DescriptorSemanticsVersion(2)],
    );

    assert_eq!(
        policy.current_write_version(),
        DescriptorSemanticsVersion(3)
    );
    assert!(policy.supports(DescriptorSemanticsVersion(1)));
    assert!(policy.supports(DescriptorSemanticsVersion(2)));
    assert!(policy.supports(DescriptorSemanticsVersion(3)));
    assert!(!policy.supports(DescriptorSemanticsVersion(4)));
}
