use super::*;

#[test]
fn native_home_composition_capabilities_have_distinct_caller_classes() {
    let attachment =
        "workspaces/worth-store/crates/worth-store-application/src/world_section/attachment.rs";
    let readmission =
        "workspaces/worth-store/crates/worth-store-application/src/world_section/readmission.rs";
    for (factory, caller, other) in [
        ("world_composition_runtime", attachment, readmission),
        ("world_recovery_authority", readmission, attachment),
    ] {
        let reference = format!("{factory}();");
        let allowed = format!(
            "native-home-composition {attachment}\nnative-world-readmission {readmission}\n"
        );
        let mut input = Inputs::fixture(&[(caller, &reference)], "");
        input.files.insert(
            format!("{CONFIG}certification-construction-callers.txt"),
            allowed.clone(),
        );
        assert!(check(&input).is_empty(), "{factory}: intended exact caller");
        let mut foreign = Inputs::fixture(&[(other, &reference)], "");
        foreign.files.insert(
            format!("{CONFIG}certification-construction-callers.txt"),
            allowed,
        );
        assert_eq!(
            check(&foreign).len(),
            1,
            "{factory}: the other capability's caller is insufficient"
        );
    }
}
#[test]
fn every_control_reference_requires_its_owner_or_an_exact_caller() {
    for declaration in [
        "fn arm_for_test() {}",
        "pub const arm_for_test: usize = 0;",
        "pub static arm_for_test: usize = 0;",
        "pub struct Control<T: Fn() -> Option<()>, const N: usize = { 1 }> { pub arm_for_test: (), marker: std::marker::PhantomData<T> }",
        "fn\u{200e}arm_for_test() {}",
        "static mut arm_for_test: () = ();",
        "pub macro arm_for_test() {}",
        "pub struct Control { #[cfg(test)] pub arm_for_test: () }",
        "union Control { arm_for_test: () }",
        "enum Control { arm_for_test }",
        "enum Control { Armed { arm_for_test: () } }",
        "pub use ordinary as arm_for_test;",
        "pub use {crate::ordinary as arm_for_test};",
        "pub use ::ordinary as arm_for_test;",
        "extern crate ordinary as arm_for_test;",
        "#[proc_macro_derive(arm_for_test)] fn derive() {}",
        "#[cfg(test)] impl Private { fn arm_for_test() {} }",
        "pub(in crate) fn r#arm_for_test() {}",
        "pub struct Other { #[cfg(test)] pub x: (), } pub fn arm_for_test() {}",
        "declare! { pub fn arm_for_test() {} }",
        "fn hidden() { #[macro_export] macro_rules! arm_for_test { () => {} } }",
    ] {
        let mut input = Inputs::fixture(
            &[
                ("crates/worth-signal/src/control.rs", declaration),
                ("app/src/lib.rs", "r#arm_for_test();"),
            ],
            "",
        );
        assert_eq!(check(&input).len(), 1, "{declaration}");
        input.files.insert(
            format!("{CONFIG}control-callers.txt"),
            "crates/worth-signal/ app/src/lib.rs".into(),
        );
        assert!(check(&input).is_empty(), "{declaration}");
    }
}
#[test]
fn comments_and_literals_do_not_create_control_references() {
    let input = Inputs::fixture(
        &[
            ("crates/worth-signal/src/control.rs", "struct DoorForTest;"),
            (
                "app/src/lib.rs",
                "// DoorForTest\nlet text = r#\"DoorForTest\"#; noop!(\"ignored\"DoorForTest); /* DoorForTest */",
            ),
        ],
        "",
    );
    let errors = check(&input);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].subject, "crates/worth-signal/src/control.rs");
    assert!(errors[0].message.contains("no references"));
}
#[test]
fn cross_owner_composition_does_not_grant_ownership() {
    let input = Inputs::fixture(
        &[
            ("crates/worth-signal/src/control.rs", "fn arm_for_test() {}"),
            (
                "crates/worth-runtime-bridge/src/lib.rs",
                "fn bridge_for_test() { arm_for_test(); } fn check() { bridge_for_test(); }",
            ),
        ],
        "",
    );
    assert_eq!(check(&input).len(), 1);
}
#[test]
fn field_initializers_and_renamed_imports_cannot_claim_a_foreign_door() {
    for reference in [
        "fn build() { Control { arm_for_test: () }; }",
        "use owner::Control as r#struct; fn build() { r#struct { arm_for_test: () }; }",
        "use owner::arm_for_test as bridge_for_test; fn local() { bridge_for_test(); }",
        "use owner::arm_for_test as arm_for_test;",
        "use owner::ControlForTest; fn borrow(_: &'static ControlForTest) {}",
        "use owner::ControlForTest; fn borrow(_: *const ControlForTest) {}",
        "#[cfg(any())] struct Binder { field: Box<dyn owner::Trait<ControlForTest: Copy>> } fn borrow(_: owner::ControlForTest) {}",
        "macro_rules! noop { ($lit:literal $name:ident) => {} } noop!(\"ignored\"struct ControlForTest);",
        "fn union(_: owner::Control) {} fn build() { union(owner::Control { arm_for_test: () }); }",
        "fn borrow<T: Fn(<owner::ControlForTest as Trait>::Item), const ControlForTest: usize>(_: owner::ControlForTest) {}",
        "fn borrow<const ControlForTest: usize>(_: owner::ControlForTest) {}",
        "fn borrow<#[allow(non_upper_case_globals)] const ControlForTest: usize>(_: owner::ControlForTest) {}",
    ] {
        let mut input = Inputs::fixture(
            &[
                (
                    "owner/src/lib.rs",
                    "pub struct Control { pub arm_for_test: () } pub struct ControlForTest; fn keep() { let _ = (Control { arm_for_test: () }, ControlForTest); }",
                ),
                ("app/src/lib.rs", reference),
            ],
            "",
        );
        assert_eq!(check(&input).len(), 1, "{reference}");
        input.files.insert(
            format!("{CONFIG}control-callers.txt"),
            "owner/ app/src/lib.rs".into(),
        );
        assert!(check(&input).is_empty(), "{reference}");
    }
}
#[test]
fn certification_factory_callers_are_class_and_file_exact() {
    for (factory, class) in [
        (
            "begin_fresh_home_initialization",
            "native-fresh-initialization",
        ),
        (
            "prepare_fresh_home_schema_installation",
            "native-durable-initial-installation",
        ),
        ("from_home_original_bytes", "native-home-original-source"),
        (
            "copy_home_input_for_request",
            "native-home-original-source-copy",
        ),
        ("from_absent_home_read", "native-source-origin-preparation"),
        (
            "from_original_home_read",
            "native-source-origin-preparation",
        ),
        (
            "home_fresh_schema_initialization",
            "native-home-schema-installation",
        ),
        ("certification_query", "installation"),
        ("readmit_world_home", "world-home"),
        ("readmit_prepared_home", "native-selected-home-readmission"),
        ("begin_after_world_seal", "query-home-retirement"),
        ("retire_home_maintenance", "query-home-retirement"),
        ("with_query_retirement_owners", "query-home-retirement"),
        (
            "prepare_initial_empty_home_stop",
            "application-home-bridge-stop",
        ),
        ("world_composition_runtime", "native-home-composition"),
        ("world_recovery_authority", "native-world-readmission"),
        (
            "readmit_no_pending_owners",
            "application-home-owner-admission",
        ),
        ("into_no_pending_home", "application-home-owner-admission"),
        (
            "discover_recovered_associated_effects",
            "native-recovered-inventory",
        ),
        ("query_runtime_handle", "query-registered-native"),
        (
            "capture_complete_checkpoint",
            "native-home-complete-checkpoint",
        ),
        (
            "complete_checkpoint_service",
            "native-home-complete-checkpoint",
        ),
        (
            "from_native_checkpoint_source",
            "native-checkpoint-read-protection",
        ),
        (
            "from_home_checkpoint_selection",
            "world-home-checkpoint-selection",
        ),
        ("from_protected_home_source", "world-home-checkpoint-source"),
        (
            "from_protected_world_journal",
            "world-home-checkpoint-source",
        ),
        ("admit_query_obligation_prefix", "query-obligation-prefix"),
        (
            "acknowledge_query_obligation_commit",
            "query-obligation-publication",
        ),
        (
            "acknowledge_query_obligation_no_effect",
            "query-obligation-publication",
        ),
        ("query_obligations_medium", "query-home-obligations"),
        ("admit_query_obligations", "query-home-obligations"),
        ("admit_query_dispatch_prefix", "query-dispatch-prefix"),
        (
            "acknowledge_query_dispatch_commit",
            "query-dispatch-publication",
        ),
        (
            "acknowledge_query_dispatch_no_effect",
            "query-dispatch-publication",
        ),
        ("query_dispatch_journal_operation", "query-home-dispatch"),
        ("admit_query_dispatch", "query-home-dispatch"),
        ("prepare_home_program", "query-home-preparation"),
        ("initialize_home_native_schema", "query-home-preparation"),
        (
            "prepare_home_native_receiver_schema",
            "query-home-preparation",
        ),
        (
            "finish_fresh_home_native_readmission",
            "query-home-preparation",
        ),
        ("attach_home_registered_source", "query-home-preparation"),
        ("attach_home_world", "query-home-preparation"),
        (
            "finish_existing_home_native_readmission",
            "query-home-preparation",
        ),
        (
            "attach_existing_home_registered_source",
            "query-home-preparation",
        ),
        ("attach_existing_home_world", "query-home-preparation"),
        (
            "prepare_native_schema_for_home",
            "native-home-query-preparation",
        ),
        ("query_finalization_parts", "native-home-query-preparation"),
        ("admit_fresh_home_source", "native-fresh-home-source"),
        (
            "validate_fresh_source_runtime",
            "native-fresh-source-affinity",
        ),
        (
            "validate_fresh_initial_schema_installation",
            "native-fresh-initial-installation",
        ),
        ("admit_fresh_world_home", "world-fresh-home"),
        (
            "admit_fresh_home_from_source",
            "native-fresh-home-readmission",
        ),
        ("world_fresh_source_admission", "native-world-fresh-source"),
        (
            "home_fresh_query_finalization_parts",
            "native-home-source-finalization",
        ),
        (
            "home_recovered_query_finalization_parts",
            "native-home-source-finalization",
        ),
        (
            "fresh_query_finalization_parts",
            "application-home-fresh-finalization",
        ),
        (
            "recovered_query_finalization_parts",
            "application-home-recovered-finalization",
        ),
        ("initialize_new_home", "native-home-query-preparation"),
        ("query_composition_parts", "native-home-query-preparation"),
        ("attach_fresh_home", "native-home-attachment"),
        ("attach_prepared_home", "native-home-attachment"),
        (
            "home_schema_installation_runtime",
            "native-home-schema-installation",
        ),
        (
            "home_query_finalization_parts",
            "native-home-query-finalization",
        ),
        (
            "query_publication_home_binding",
            "query-world-commit-preparation",
        ),
        (
            "prepare_query_publication_without_signal",
            "query-world-commit-preparation",
        ),
        (
            "bind_query_native_proposal",
            "query-world-commit-preparation",
        ),
        (
            "complete_query_native_preparation",
            "query-world-commit-preparation",
        ),
    ] {
        let reference = format!("{factory}();");
        let mut input = Inputs::fixture(&[("app/src/lib.rs", &reference)], "");
        assert_eq!(check(&input).len(), 1);
        for denied in [
            "other app/src/lib.rs".to_owned(),
            format!("{class} app/src/sibling.rs"),
        ] {
            input.files.insert(
                format!("{CONFIG}certification-construction-callers.txt"),
                denied,
            );
            assert_eq!(check(&input).len(), 1);
        }
        input.files.insert(
            format!("{CONFIG}certification-construction-callers.txt"),
            format!("{class} app/src/lib.rs"),
        );
        assert!(check(&input).is_empty());
    }
}

#[test]
fn a_reference_outside_the_definition_keeps_a_test_door_live() {
    let input = Inputs::fixture(
        &[(
            "owner/src/lib.rs",
            "fn r#arm_for_test() {} fn test() { arm_for_test(); }",
        )],
        "",
    );
    assert!(check(&input).is_empty());
}

#[test]
fn unused_test_doors_fail_even_if_named_in_other_definitions() {
    let input = Inputs::fixture(
        &[(
            "owner/src/lib.rs",
            "mod a { fn arm_for_test() { arm_for_test(); } }
             mod b { pub fn arm_for_test() {} }",
        )],
        "",
    );
    let errors = check(&input);
    assert!(!errors.is_empty());
    assert!(errors
        .iter()
        .all(|error| error.message.contains("no references")));
}

#[test]
fn a_test_trait_requires_a_reference_outside_its_own_body() {
    let declaration = "trait DoorForTest { fn matches(&self, other: &dyn DoorForTest); }";
    let live = format!(
        "{declaration} impl DoorForTest for () {{ fn matches(&self, _: &dyn DoorForTest) {{}} }} const _: () = ();"
    );
    let unused = Inputs::fixture(&[("owner/src/lib.rs", declaration)], "");
    let errors = check(&unused);
    assert_eq!(errors.len(), 1);
    assert!(errors[0]
        .message
        .contains("`DoorForTest` has no references"));

    let used = Inputs::fixture(&[("owner/src/lib.rs", &live)], "");
    assert!(check(&used).is_empty());
}
