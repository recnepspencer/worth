use worth_testkit_compiler::{
    ProductionDiagnosticExpectation as Diagnostic, ProductionSemanticDenialContract as Contract,
};

pub(super) fn contracts() -> Vec<Contract<'static>> {
    vec![
        Contract {
            fixture: "subscription_certification_types_are_test_only.rs",
            errors: &[Diagnostic::Code {
                code: "E0432",
                symbols: &[
                    "BridgeSubscriptionCertificationBundleSealed",
                    "BridgeSubscriptionTemporalAsyncCertificationCloseoutArtifact",
                    "BridgeTemporalAsyncCertificationBundleSealed",
                ],
            }],
        },
        Contract {
            fixture: "subscription_certification_methods_are_test_only.rs",
            errors: &[
                Diagnostic::Code {
                    code: "E0599",
                    symbols: &["seal_subscription_certification_bundle", "RuntimeBridge"],
                },
                Diagnostic::Code {
                    code: "E0599",
                    symbols: &[
                        "seal_subscription_temporal_async_certification_closeout",
                        "RuntimeBridge",
                    ],
                },
                Diagnostic::Code {
                    code: "E0599",
                    symbols: &["seal_temporal_async_certification_bundle", "RuntimeBridge"],
                },
            ],
        },
    ]
}
