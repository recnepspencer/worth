//! Stored self-relation reads follow only endpoints in the pinned and current audience.
use super::super::queries::*;
use super::*;
use worth_query_decl::facade::{
    application_query::*, worth_query_application_query, worth_query_query_binding,
    worth_query_structured_value_binding,
};

pub struct LinksTo;
impl Relation for LinksTo {
    const NAME: &'static str = "LinksTo";
    type To = TaskItem;
}
impl LinksTo {
    fn reference() -> ApplicationRelationRef<DaymarkSchema, Self, TaskItem, TaskItem> {
        relation(Daymark, TaskItem, Self)
    }
}

#[derive(Clone, Copy)]
pub struct AtDistanceTwo(u64);
#[derive(Clone, Copy)]
pub struct Reachable(u64);

worth_query_application_query!(pub TwoLinks for DaymarkSchema,
    identity "ordered-index-adapter.two-links.v1", parameters ParamsBinding, result TaskRowBinding,
    scope TaskItem => "TaskItem", name "disclosed_two_links");
worth_query_application_query!(pub LinkClosure for DaymarkSchema,
    identity "ordered-index-adapter.link-closure.v1", parameters ParamsBinding, result TaskRowBinding,
    scope TaskItem => "TaskItem", name "disclosed_link_closure");
worth_query_structured_value_binding!(pub TwoLinksInput for AtDistanceTwo { identity: "ordered-index-adapter.two-links-input.v1" });
worth_query_structured_value_binding!(pub LinkClosureInput for Reachable { identity: "ordered-index-adapter.link-closure-input.v1" });
worth_query_query_binding!(pub TwoLinksBinding for AtDistanceTwo, schema DaymarkSchema,
    identity "ordered-index-adapter.two-links-binding.v1", input TwoLinksInput,
    query TwoLinks, parameters ParamsBinding => |_| ApplicationQueryParameterSet::new(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope TaskKeyField, field select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
    value two_link_scope, limits results 16);
worth_query_query_binding!(pub LinkClosureBinding for Reachable, schema DaymarkSchema,
    identity "ordered-index-adapter.link-closure-binding.v1", input LinkClosureInput,
    query LinkClosure, parameters ParamsBinding => |_| ApplicationQueryParameterSet::new(),
    result TaskRowBinding, principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope TaskKeyField, field select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
    value closure_scope, limits results 16);

fn two_link_scope(input: AtDistanceTwo) -> u64 {
    input.0
}
fn closure_scope(input: Reachable) -> u64 {
    input.0
}

pub(super) fn register(
    schema: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
) -> ApplicationSchemaDeclarationBuilder<DaymarkSchema> {
    let task = TaskItem::reference();
    let links = LinksTo::reference();
    schema
        .application_query(disclosed_path(
            TwoLinks::reference(),
            ApplicationQueryRootPath::from(task)
                .forward(links)
                .forward(links),
        ))
        .application_query_binding::<TwoLinksBinding>()
        .application_query(disclosed_path(
            LinkClosure::reference(),
            ApplicationQueryRootPath::from(task).forward_closure(links),
        ))
        .application_query_binding::<LinkClosureBinding>()
}

fn disclosed_path<
    Q: ApplicationQueryMarkerIdentity<DaymarkSchema, ResultBinding = TaskRowBinding>,
>(
    reference: ApplicationQueryReference<DaymarkSchema, Q, Params, TaskRow, TaskItem>,
    path: ApplicationQueryRootPath<DaymarkSchema, TaskItem, TaskItem>,
) -> ApplicationQueryDefinitionBuilder<DaymarkSchema, Q, Params, TaskRow, TaskItem> {
    let task = TaskItem::reference();
    ApplicationQueryDefinitionBuilder::declare(reference)
        .root(task)
        .scope(task)
        .result_shape(ApplicationQueryResultShapeBuilder::<DaymarkSchema, Q, TaskItem, TaskRow, TaskRowBinding>::new(task)
            .field(task_key()).field(task_title()).field(start_min()).field(end_min()).build())
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .disclose_rows_by(row_ability())
        .root_path(path)
        .order_by(task_key(), ApplicationQueryOrderingDirection::Ascending)
}

fn config_with_edges(
    hidden: bool,
) -> WorthQueryHomeConfig<'static, DaymarkSchema, super::super::Program> {
    WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (Configuration::default(),),
    )
    .with_initial_state(move |_, graph, installed| {
        let mut tasks = vec![
            (1, "Withheld", 10, 20),
            (8, "Start", 10, 20),
            (9, "Middle", 10, 20),
            (10, "Disclosed endpoint", 10, 20),
            (12, "Unreachable endpoint", 10, 20),
        ];
        if hidden {
            tasks.push((20, "Hidden endpoint", 10, 20));
        }
        seed_workspace(graph, installed, &tasks)?;
        seed_grants(graph, installed, false)?;
        for row in [10, 12] {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                ContainsTask::reference(),
                format!("audience-a-contains-{row}"),
                WorthQueryApplicationEntityKey::new("audience-a").unwrap(),
                task_key_for(row),
            ))?;
        }
        let mut edges = vec![(8, 9), (9, 10)];
        if hidden {
            edges.extend([(8, 1), (1, 12), (8, 20)]);
        }
        for (from, to) in edges {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                LinksTo::reference(),
                format!("link-{from}-{to}"),
                task_key_for(from),
                task_key_for(to),
            ))?;
        }
        Ok(())
    })
}

fn task_key_for(key: u64) -> WorthQueryApplicationEntityKey<DaymarkSchema, TaskItem> {
    WorthQueryApplicationEntityKey::new(format!("task-{key}")).unwrap()
}

#[test]
fn memory_home_discloses_all_hops_of_stored_self_relations() {
    let base = Home::open_memory(config_with_edges(false)).unwrap();
    let hidden = Home::open_memory(config_with_edges(true)).unwrap();
    compare_worlds(&base, &hidden);
}

#[test]
fn directory_home_discloses_all_hops_of_stored_self_relations() {
    let open = |label, hidden| {
        let location = std::env::temp_dir().join(format!(
            "worth-self-relations-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir(&location).unwrap();
        let directory = super::super::ranked_disclosure_court::RankedSourceDirectory(location);
        let home = Home::open_directory(&directory.0, config_with_edges(hidden)).unwrap();
        (directory, home)
    };
    let (_base_root, base) = open("base", false);
    let (_hidden_root, hidden) = open("hidden", true);
    compare_worlds(&base, &hidden);
    let lease = super::super::home_lease();
    for home in [base, hidden] {
        home.close(&worth_execution::ExecutionRequest::leased(&lease))
            .unwrap()
            .reclaim();
    }
}

fn compare_worlds(base: &Home, hidden: &Home) {
    let scope = request_scope();
    let reader = |home: &Home| authenticate_reviewer(home.runtime().installed_schema(), &scope);
    let base_reader = base.session(reader(base));
    let hidden_reader = hidden.session(reader(hidden));
    let base_pin = base_reader.pin_snapshot().unwrap();
    let hidden_pin = hidden_reader.pin_snapshot().unwrap();
    let before = base_reader.query_result(AtDistanceTwo(8)).unwrap();
    assert_eq!(keys(before.rows()), [10]);
    for observed in [
        hidden_reader.query_result(AtDistanceTwo(8)).unwrap(),
        hidden_pin.query_result(AtDistanceTwo(8)).unwrap(),
    ] {
        assert_eq!(observed.rows(), before.rows());
        assert_eq!(observed.receipt(), before.receipt());
    }
    let closure = base_reader.query_result(Reachable(8)).unwrap();
    assert_eq!(keys(closure.rows()), [8, 9, 10]);
    let observed = hidden_pin.query_result(Reachable(8)).unwrap();
    assert_eq!(observed.rows(), closure.rows());
    assert_eq!(observed.receipt(), closure.receipt());

    let absent = base_reader.query(Reachable(20)).unwrap_err();
    assert!(absent.is_not_found());
    assert_eq!(
        format!("{absent:?}"),
        format!("{:?}", hidden_reader.query(Reachable(20)).unwrap_err())
    );
    assert_eq!(
        format!("{absent:?}"),
        format!("{:?}", hidden_pin.query(Reachable(20)).unwrap_err())
    );

    for home in [base, hidden] {
        let operator = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        operator
            .run_with_key(
                SetTaskVisibility {
                    workspace: "audience-a".into(),
                    key: 9,
                    disclosed: false,
                },
                &201,
            )
            .unwrap();
    }
    let revoked = base_pin.query_result(AtDistanceTwo(8)).unwrap();
    assert!(revoked.rows().is_empty());
    for observed in [
        base_reader.query_result(AtDistanceTwo(8)).unwrap(),
        hidden_reader.query_result(AtDistanceTwo(8)).unwrap(),
        hidden_pin.query_result(AtDistanceTwo(8)).unwrap(),
    ] {
        assert!(observed.rows().is_empty());
        assert_eq!(observed.receipt(), revoked.receipt());
    }
    let base_closure = base_pin.query_result(Reachable(8)).unwrap();
    let hidden_closure = hidden_pin.query_result(Reachable(8)).unwrap();
    assert_eq!(keys(base_closure.rows()), [8]);
    assert_eq!(hidden_closure.rows(), base_closure.rows());
    assert_eq!(hidden_closure.receipt(), base_closure.receipt());
}
