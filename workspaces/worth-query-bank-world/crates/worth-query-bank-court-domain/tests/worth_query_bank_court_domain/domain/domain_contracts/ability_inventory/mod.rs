pub(crate) use worth_query_bank_testkit_domain::facade::domain_contracts::ability_inventory::*;

#[test]
fn bank_ability_inventory_and_operation_requirements_are_exact() {
    let declaration = worth_query_decl::facade::application_schema::fragment::declare(BankSchema)
        .expect("bank schema must declare");
    let members = declaration.erased().members();
    let abilities = members
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Ability {
                ability,
                scope_entity,
            } => Some((ability.as_str(), scope_entity.as_str())),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        abilities,
        BTreeSet::from([
            ("ApproveBusinessFunds", "PaymentIntent"),
            ("AuditInstitution", "Institution"),
            ("DiscoverOwnAccounts", "Principal"),
            ("InitiateBusinessFunds", "Business"),
            ("ManageAccountAccess", "Account"),
            ("OpenAccount", "Institution"),
            ("RevokeProgramDeploymentGrant", "ProgramDeploymentGrant"),
            ("SendPersonalFunds", "Account"),
            ("ServiceInstitutionAccount", "Institution"),
            ("VerifyRailDeathNotice", "Principal"),
            ("ViewAccount", "Account"),
            ("ViewAccountAccess", "Account"),
            ("ViewEstateCase", "EstateCase"),
            ("ViewEstateLegalCompliance", "EstateCase"),
            ("ViewEstateMandatoryReview", "EstateCase"),
            ("ViewPayment", "PaymentIntent"),
        ])
    );

    let requirements = members
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::OperationAbility {
                operation,
                ability,
                scope_entity,
            } => Some((
                operation.as_str(),
                (ability.as_str(), scope_entity.as_str()),
            )),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        requirements,
        BTreeMap::from([
            (
                "ApplyOpeningFundingOperation",
                ("ServiceInstitutionAccount", "Institution")
            ),
            (
                "ApprovePaymentOperation",
                ("ApproveBusinessFunds", "PaymentIntent")
            ),
            (
                "CreateBusinessAccountOperation",
                ("OpenAccount", "Institution")
            ),
            (
                "CreatePersonalAccountOperation",
                ("OpenAccount", "Institution")
            ),
            (
                "DepositOperation",
                ("ServiceInstitutionAccount", "Institution")
            ),
            (
                "GrantAccountAuthorizationOperation",
                ("ManageAccountAccess", "Account")
            ),
            (
                "InitiateBusinessPaymentOperation",
                ("InitiateBusinessFunds", "Business")
            ),
            (
                "RejectPaymentOperation",
                ("ApproveBusinessFunds", "PaymentIntent")
            ),
            (
                "ReverseJournalOperation",
                ("ServiceInstitutionAccount", "Institution")
            ),
            (
                "RevokeAccountAuthorizationOperation",
                ("ManageAccountAccess", "Account")
            ),
            (
                "ProgramDeploymentRevocationOperation",
                ("RevokeProgramDeploymentGrant", "ProgramDeploymentGrant")
            ),
            ("SendMoneyOperation", ("SendPersonalFunds", "Account")),
            (
                "VerifyDeathNoticeOp",
                ("VerifyRailDeathNotice", "Principal")
            ),
            (
                "WithdrawOperation",
                ("ServiceInstitutionAccount", "Institution")
            ),
        ])
    );
}

#[test]
fn bank_ability_policies_are_closed_over_declared_graph_paths() {
    let declaration = worth_query_decl::facade::application_schema::fragment::declare(BankSchema)
        .expect("bank schema must declare");
    let policies = declaration
        .erased()
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::AbilityPolicy {
                ability,
                scope_entity,
                paths,
                ..
            } => Some((ability.as_str(), (scope_entity.as_str(), paths))),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();

    assert_eq!(policies.len(), 16);
    let (rail_scope, rail_paths) = policies.get("VerifyRailDeathNotice").unwrap();
    assert_eq!(*rail_scope, "Principal");
    let [rail_path] = rail_paths.as_slice() else {
        panic!("the verification policy must have one service-principal path");
    };
    assert_eq!(
        rail_path.effect(),
        ApplicationAuthorizationPathEffect::Allow
    );
    assert!(rail_path.traversals().is_empty());
    let [principal_predicate] = rail_path.predicates() else {
        panic!("the rail path must be restricted by principal identity");
    };
    assert_eq!(principal_predicate.field(), "PrincipalIdentityField");
    let (revocation_scope, revocation_paths) = policies
        .get("RevokeProgramDeploymentGrant")
        .expect("program grant revocation policy must be installed");
    assert_eq!(*revocation_scope, "ProgramDeploymentGrant");
    assert_eq!(revocation_paths.len(), 1);
    let issuer_path = &revocation_paths[0];
    assert_eq!(
        issuer_path.effect(),
        ApplicationAuthorizationPathEffect::Allow
    );
    assert_eq!(issuer_path.principal_entity(), "Principal");
    assert_eq!(issuer_path.scope_entity(), "ProgramDeploymentGrant");
    assert!(issuer_path.predicates().is_empty());
    assert_eq!(
        issuer_path
            .traversals()
            .iter()
            .map(|step| (step.relation(), step.from(), step.to(), step.direction()))
            .collect::<Vec<_>>(),
        vec![(
            "ProgramDeploymentGrantGrantor",
            "Principal",
            "ProgramDeploymentGrant",
            ApplicationAuthorizationTraversalDirection::Forward,
        )]
    );
    let (approval_scope, approval_paths) = policies
        .get("ApproveBusinessFunds")
        .expect("approval policy must be installed");
    assert_eq!(*approval_scope, "PaymentIntent");
    assert!(approval_paths.iter().any(|path| {
        path.effect() == ApplicationAuthorizationPathEffect::Allow
            && path
                .traversals()
                .iter()
                .any(|step| step.relation() == "AccountAuthorizedUser")
            && path
                .predicates()
                .iter()
                .any(|predicate| predicate.field() == "AuthorizationRole")
    }));
    assert!(approval_paths.iter().any(|path| {
        path.effect() == ApplicationAuthorizationPathEffect::Deny
            && path
                .traversals()
                .iter()
                .any(|step| step.relation() == "PaymentInitiator")
    }));
}
