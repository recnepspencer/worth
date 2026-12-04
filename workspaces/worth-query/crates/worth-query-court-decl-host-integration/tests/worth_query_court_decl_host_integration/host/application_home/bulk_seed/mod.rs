mod invoice;

mod cost {
    use super::super::correction_material::program::{Home, HomeLabelProgram};
    use super::super::fixture;
    use worth_foundational::facade::ApplicationBuildIdentity;
    use worth_query_host::facade::{
        primary_graph::{
            WorthQueryApplicationEntityKey, WorthQueryApplicationPrincipalKey,
            WorthQueryApplicationRelationSeed,
        },
        WorthQueryHomeConfig,
    };
    use worth_relational::facade::inspection::observe_maintenance_work;
    use worth_query_host::facade::{DEFAULT_HOST_EXECUTION_WORK_CEILING as INTERACTIVE_WORK_CEILING,
        WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
    };
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture as label;

    fn seed_rows() -> usize {
        std::env::var("WORTH_BULK_SEED_ROWS")
            .map(|rows| rows.parse().unwrap())
            .unwrap_or(120_000)
    }

    fn initial_state_config(
        rows: usize,
    ) -> WorthQueryHomeConfig<'static, label::IdentityExecutionSchema, HomeLabelProgram> {
        WorthQueryHomeConfig::desktop_default(
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        )
        .with_initial_state(move |_, graph, schema| {
            let binding = schema
                .principal_binding(label::IdentityBinding::reference())
                .unwrap();
            graph.bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new("principal-0").unwrap(),
                1,
                label::schema_types::external_identity("alice"),
                worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            for row in 0..rows {
                let key = format!("seeded-account-{row}");
                label::account_seed::bind_account(
                    graph,
                    label::account_seed::AccountSeedSpec {
                        key: &key,
                        status: "open",
                        label: "seeded",
                        note: None,
                    },
                );
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                    label::AccountOwner::reference(),
                    &format!("ownership-{row}"),
                    WorthQueryApplicationEntityKey::new("principal-0").unwrap(),
                    WorthQueryApplicationEntityKey::new(key).unwrap(),
                ))?;
            }
            Ok(())
        })
    }

    fn seed(directory: bool) {
        let rows = seed_rows();
        let config = initial_state_config(rows).with_initial_state_rows(2 * rows as u64 + 3);
        let started = std::time::Instant::now();
        let path = fixture::location();
        let (home, observation) = observe_maintenance_work(32, || {
            if directory {
                Home::open_directory(path, config)
            } else {
                Home::open_memory(config)
            }
        });
        let home = home.unwrap_or_else(|cause| {
            panic!("opening {rows}-row seed (directory={directory}): {cause:?}")
        });
        println!(
            "seed rows={rows} directory={directory} elapsed={:?} resident_bytes={}",
            started.elapsed(),
            resident_bytes()
        );
        let seed_rows: Vec<_> = observation
            .published_rows
            .into_iter()
            .filter(|count| *count >= rows)
            .collect();
        assert_eq!(observation.omitted_publications, 0);
        assert_eq!(seed_rows, vec![2 * rows + 3]);
        let publication = home.runtime().runtime().publication();
        assert_eq!(publication.policy_entity_count(), rows);
        assert_eq!(publication.policy_relation_count(), rows);
        assert_interactive_ceiling(home.runtime().runtime());
        let retained = home
            .inspect_retained_storage()
            .expect("installed store census");
        println!(
            "authoritative_owner_bytes={}",
            retained.authoritative_owner_footprint_bytes
        );
    }

    pub(super) fn assert_interactive_ceiling<
        Schema: worth_query_decl::facade::application_schema::ApplicationSchema,
    >(
        graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) {
        let mut stopped = None;
        let _ = graph.with_host_advancement(|phase| {
            let request = phase
                .checked_execution_request_for(graph.product_runtime())
                .unwrap();
            assert_eq!(request.work_ceiling(), Some(INTERACTIVE_WORK_CEILING));
            request.run_native_with_checkpoint(|kernel| {
                stopped = Some(kernel.checkpoint(INTERACTIVE_WORK_CEILING + 1));
            })
        });
        assert_eq!(
            stopped,
            Some(Err(worth_execution::MapKernelStop::WorkCeiling))
        );
    }

    pub(super) fn resident_bytes() -> u64 {
        let sample = std::process::Command::new("/bin/ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        assert!(sample.status.success());
        let kibibytes: u64 = std::str::from_utf8(&sample.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        kibibytes * 1024
    }

    #[test]
    #[ignore = "release ceiling run"]
    fn memory_seed_work_refusal_reports_capacity() {
        let opened = Home::open_memory(initial_state_config(seed_rows()));
        let Err(denial) = opened else {
            panic!("the undeclared seed must exhaust the original opening work ceiling");
        };
        use worth_query_execution::facade::{
            application_contribution::WorthQueryManagedComputationResourceDenial,
            application_installation::WorthQueryApplicationPreparationDenial,
            domain_computation::WorthQueryProviderSessionDenialKind,
            primary_graph::WorthQueryPrimaryGraphInstallationDenialKind,
        };
        let Some(WorthQueryApplicationPreparationDenial::Publication(cause)) = denial
            .home_refusal()
            .and_then(|failure| failure.phase().preparation_denial())
        else {
            panic!("expected a seed publication refusal: {denial:?}");
        };
        assert!(matches!(
            cause.kind(),
            WorthQueryPrimaryGraphInstallationDenialKind::ExecutionDenied {
                kind: WorthQueryProviderSessionDenialKind::ExecutionResource {
                    denial: WorthQueryManagedComputationResourceDenial::WorkExhausted,
                    ..
                },
            },
        ));
        let summary = denial.user_summary();
        assert_eq!(summary.category(), WorthQueryRefusalCategory::Capacity);
        assert!(!summary.user_message().contains("disk"));
    }

    #[test]
    #[ignore = "release ceiling run"]
    fn bulk_seed_publishes_on_memory_home() {
        seed(false);
    }

    #[test]
    #[ignore = "release ceiling run"]
    fn bulk_seed_publishes_on_directory_home() {
        seed(true);
    }
}
