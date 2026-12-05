//! The derive parsers refuse malformed authored clauses before Rust type checking.
use crate::{
    component_set, context, derived, derived_relation, edit, feature, finite_case, invariant,
    one_of, producer, program, projected_domain, reading, resource, vocabulary,
};

macro_rules! derive_contract {
    ($name:ident, $expand:path, $valid:literal, $emits:literal, $invalid:literal, $refuses:literal) => {
        #[test]
        fn $name() {
            let valid = syn::parse_str($valid).expect("the input is a Rust item");
            let output = $expand(&valid).expect("the declaration expands");
            syn::parse2::<syn::File>(output.clone()).expect("the expansion consists of Rust items");
            assert!(output.to_string().contains($emits), "{output}");
            let invalid = syn::parse_str($invalid).expect("the input is a Rust item");
            let denial = $expand(&invalid).expect_err("the malformed declaration is refused");
            assert!(denial.to_string().contains($refuses), "{denial}");
        }
    };
}

derive_contract!(
    one_of_emits_the_exclusive_group_and_rejects_payload_tuples,
    one_of::expand,
    r#"#[worth_query(bindings = Codecs)] enum State { Draft, Live { id: u64 } }"#,
    "OneOf",
    r#"#[worth_query(bindings = Codecs)] enum State { Live(u64) }"#,
    "named"
);

derive_contract!(
    scalar_preserves_its_wire_code_and_rejects_duplicate_codes,
    vocabulary::expand_scalar,
    r#"#[worth_query(identity = "example.state")] enum State { Draft = 1, Live = 7 }"#,
    "7",
    r#"#[worth_query(identity = "example.state")] enum State { Draft = 1, Live = 1 }"#,
    "used twice"
);

derive_contract!(
    resource_emits_its_binding_and_requires_its_access_type,
    resource::expand,
    r#"#[worth_query(schema = Schema, identity = "example.resource", access = Access, input = Input,
        result = Output, failure = Failure, provider = Provider, scope = scope, query_parameters = parameters)] struct Resource;"#,
    "ApplicationResourceBinding",
    r#"#[worth_query(schema = Schema, identity = "example.resource")] struct Resource;"#,
    "access"
);

derive_contract!(
    reading_emits_its_access_projection_and_rejects_two_read_owners,
    reading::expand,
    r#"#[worth_query(schema = Schema, identity = "example.reading", scope = Entity, reads(Entity))] struct Reading;"#,
    "declared_operation",
    r#"#[worth_query(schema = Schema, identity = "example.reading", scope = Entity, reads(Entity), operation = Read)] struct Reading;"#,
    "existing read operation"
);

derive_contract!(
    derived_relation_emits_a_registration_and_requires_a_recipe,
    derived_relation::expand,
    r#"#[worth_query(schema = Schema, id = "neighbor", from = Node, to = Node, recipe = recipe)] struct Neighbor;"#,
    "derived_relation",
    r#"#[worth_query(schema = Schema, id = "neighbor", from = Node, to = Node)] struct Neighbor;"#,
    "recipe"
);

derive_contract!(
    projected_domain_emits_the_finite_case_binding_and_requires_it,
    projected_domain::expand,
    r#"#[worth_query(schema = Schema, id = "stages", carrier = Item, case = Stage)] struct Stages;"#,
    "ApplicationProjectedDomain",
    r#"#[worth_query(schema = Schema, id = "stages", carrier = Item)] struct Stages;"#,
    "case"
);

derive_contract!(
    producer_emits_the_authoring_binding_and_requires_reuse_meaning,
    producer::expand,
    r#"#[worth_query(schema = Schema, identity = "example.producer", operation = Op, family = Family,
        provider = Provider, role = Role, applicability = Applies, reuse = "same-inputs")] struct Producer;"#,
    "WorthQueryApplicationProducerBinding",
    r#"#[worth_query(schema = Schema, identity = "example.producer", operation = Op, family = Family,
        provider = Provider, role = Role, applicability = Applies)] struct Producer;"#,
    "reuse"
);

derive_contract!(
    finite_cases_emit_the_wire_name_and_reject_duplicate_names,
    finite_case::expand,
    r#"enum State { Draft, #[worth_query(rename = "published")] Live }"#,
    "published",
    r#"enum State { Draft, #[worth_query(rename = "Draft")] Live }"#,
    "duplicate"
);

derive_contract!(
    edit_emits_the_optional_replacement_and_rejects_two_selectors,
    edit::expand,
    r#"#[worth_query(fragment = Fragment, entity = Task, aspect = Facts)] struct Patch {
        #[worth_query(optional_record = Row::COL.schedule)] schedule: FieldEdit<Schedule>,
    }"#,
    "optional_record",
    r#"#[worth_query(fragment = Fragment, entity = Task, aspect = Facts)] struct Patch {
        #[worth_query(column = TITLE, optional_record = Row::COL.schedule)] schedule: FieldEdit<Schedule>,
    }"#,
    "does not apply to an optional record edit"
);

derive_contract!(
    component_set_emits_its_source_and_refuses_two_member_spaces,
    component_set::expand,
    r#"#[worth_query(schema = Schema, id = "connected", member = Entity, source = Source)] struct Connected;"#,
    "ApplicationDerivedComponentSetDefinition",
    r#"#[worth_query(schema = Schema, id = "connected", member = Entity, projected = Domain, source = Source)] struct Connected;"#,
    "exactly one"
);

derive_contract!(
    feature_emits_query_members_and_refuses_duplicate_identity,
    feature::expand,
    r#"#[worth_query(schema = Schema, identity = "example.feature", queries(Read))] struct Feature;"#,
    "query :: < Read >",
    r#"#[worth_query(schema = Schema, identity = "example.feature", identity = "example.other")] struct Feature;"#,
    "duplicate"
);

derive_contract!(
    program_emits_its_rules_and_requires_their_type,
    program::expand,
    r#"#[worth_query(schema = Schema, identity = "example.program", contributions = Contributions,
        features = Features, rules = RuleList)] struct Program;"#,
    "RuleList",
    r#"#[worth_query(schema = Schema, identity = "example.program", contributions = Contributions,
        features = Features)] struct Program;"#,
    "rules"
);

derive_contract!(
    derived_artifact_emits_its_condition_and_rejects_two_conditions,
    derived::expand,
    r#"#[worth_query(schema = Schema, feature = Feature, identity = "example.artifact", output = Output,
        locality = Locality, retention = Retained, succession = Replace, required = true,
        producer_family = "artifact", reuse = "same-inputs", stopped = "retry",
        aspect_filtered = FILTER)] struct Artifact;"#,
    "conditional_evaluation",
    r#"#[worth_query(schema = Schema, feature = Feature, identity = "example.artifact", output = Output,
        locality = Locality, retention = Retained, succession = Replace, required = true,
        producer_family = "artifact", reuse = "same-inputs", stopped = "retry",
        aspect_filtered = FILTER, delta_threshold(DEPENDENCY, 1))] struct Artifact;"#,
    "delta threshold"
);

derive_contract!(
    context_emits_the_principal_binding_and_requires_its_denial_type,
    context::expand,
    r#"#[worth_query(schema = Schema, principal_binding = Binding, mapping = Mapping, principal = User,
        principal_identity = u64, principal_identity_binding = U64, idempotency_key = u64,
        idempotency_identity = "example.key", denial = Failure)] struct Context;"#,
    "ApplicationBindingContext",
    r#"#[worth_query(schema = Schema, principal_binding = Binding, mapping = Mapping, principal = User,
        principal_identity = u64, principal_identity_binding = U64, idempotency_key = u64,
        idempotency_identity = "example.key")] struct Context;"#,
    "denial"
);

derive_contract!(
    invariant_rejects_a_dotted_id_at_the_declaration,
    invariant::expand,
    r#"#[worth_query(schema = Schema, id = "limit", point = CommitBoundary, enforce = BlockCommit,
        groups(RelationIntegrity), cost = Cost, reads(ITEM), applies = reads)] struct Limit;"#,
    "PRIMARY_RELATIONAL_PROVIDER",
    r#"#[worth_query(schema = Schema, id = "item.limit", point = CommitBoundary, enforce = BlockCommit,
        groups(RelationIntegrity), cost = Cost, reads(ITEM), applies = reads)] struct Limit;"#,
    "invariant id \"item.limit\""
);

derive_contract!(
    invariant_emits_its_source_requirement_and_refuses_partial_source_syntax,
    invariant::expand,
    r#"#[worth_query(schema = Schema, id = "limit", point = CommitBoundary, enforce = BlockCommit,
        groups(RelationIntegrity), cost = Cost, reads(ITEM), applies = reads,
        observed_rows(index = Index, entity = Entity))] struct Limit;"#,
    "managed_index_source",
    r#"#[worth_query(schema = Schema, id = "limit", point = CommitBoundary, enforce = BlockCommit,
        groups(RelationIntegrity), cost = Cost, reads(ITEM), applies = reads,
        observed_rows(index = Index))] struct Limit;"#,
    "entity"
);
