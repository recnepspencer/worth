//! Declarations for duplicate query definitions and conflicting binding identities.
use super::super::reads::{RowBinding, TaskRow};
use super::super::schema::*;
use super::{board, GenericBoardContext, GenericBoardPrincipal};
use worth_query_decl::facade::application_identity::ApplicationIdentityNamespace;
use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_query::*;
use worth_query_decl::facade::application_schema::fragment::{entity, relation, Registration};
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{
    worth_query_identity, worth_query_identity_namespace, worth_query_query_binding,
    worth_query_structured_value_binding, WorthQuery, WorthQuerySchema,
};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::application_installation::{
    in_memory_program, ApplicationBuildIdentity, WorthQueryApplicationLimits,
    WorthQueryApplicationPreparationDenial,
};
use worth_query_host::facade::worth_query_application_program;

const CONFLICT_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("macros.parity.conflict-query.v1");

#[derive(Clone, Debug, serde::Serialize, WorthQuery)]
#[worth_query(
    schema = Schema,
    context = BoardContext,
    namespace = CONFLICT_NS,
    query = DuplicateQuery,
    binding = DuplicateBinding,
    result = RowBinding,
    public = true, root = Task,
    limits = 2,
    name = "duplicate_query",
)]
pub struct DuplicateReq {
    #[worth_query(scope = ProjectFactsValue::COL.key)]
    pub project: u64,
}

mod conflicting {
    use super::*;

    #[derive(Clone, Copy, WorthQuerySchema)]
    #[worth_query(
        schema,
        owner = "macros.parity.conflict",
        name = "conflict_board",
        members(ConflictContribution)
    )]
    pub struct ConflictSchema;

    #[derive(Clone, Debug, serde::Serialize, WorthQuery)]
    #[worth_query(
        schema = ConflictSchema,
        context = GenericBoardContext,
        namespace = CONFLICT_NS,
        query = ConflictQuery,
        binding = ConflictBindingA,
        result = RowBinding,
        public = true, root = Task,
        explicit_shape,
        limits = 2,
        name = "conflict_query",
    )]
    pub struct ConflictReqA {
        #[worth_query(scope = ProjectFactsValue::COL.key)]
        pub project: u64,
    }

    #[derive(Clone, Debug, serde::Serialize)]
    pub struct ConflictReqB {
        pub project: u64,
    }
    worth_query_structured_value_binding!(pub ConflictInputB for ConflictReqB {
        identity: worth_query_identity!(CONFLICT_NS, request)
    });
    fn project_of(req: ConflictReqB) -> u64 {
        req.project
    }
    worth_query_query_binding!(pub ConflictBindingB for ConflictReqB, schema ConflictSchema,
        context GenericBoardContext,
        identity worth_query_identity!(CONFLICT_NS, binding),
        input ConflictInputB,
        query ConflictQuery,
        scope <ProjectFactsValue as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("key") }>>::Selector, field ProjectFactsValue::COL.key, value project_of,
        limits results 9
    );

    pub struct ConflictExtra;
    impl Registration<ConflictSchema> for ConflictExtra {
        fn register(
            builder: ApplicationSchemaDeclarationBuilder<ConflictSchema>,
        ) -> Result<
            ApplicationSchemaDeclarationBuilder<ConflictSchema>,
            ApplicationSchemaDeclarationDenial,
        > {
            Ok(builder.application_query_binding::<ConflictBindingB>())
        }
    }

    fn conflict_def(
    ) -> ApplicationQueryDefinitionBuilder<ConflictSchema, ConflictQuery, (), TaskRow, Project>
    {
        let shape = ApplicationQueryResultShapeBuilder::<
            ConflictSchema,
            ConflictQuery,
            Task,
            TaskRow,
            RowBinding,
        >::new(entity(Board, Task))
        .build();
        ConflictQuery::definition_with(shape).root_path(
            ApplicationQueryRootPath::from(entity(Board, Project))
                .forward(relation(Board, Project, Contains)),
        )
    }

    worth_query_application_program! {
        pub program ConflictProgram for ConflictSchema {
            identity: "macros.parity.conflict-program.v1",
            contribution: ConflictContribution {
                identity: "macros.parity.conflict-contribution.v1",
                members: [Board, GenericBoardPrincipal, ConflictExtra],
            },
            feature: ConflictFeature => ConflictDef / ConflictRt {
                identity: "macros.parity.conflict-feature.v1",
                query(ConflictBindingA) { definition: conflict_def(); };
            }
        }
    }
}

#[test]
fn bound_application_query_still_refuses_duplicate_query_definitions() {
    let duplicate_def = || {
        DuplicateQuery::definition().root_path(
            ApplicationQueryRootPath::from(Project::reference()).forward(Contains::reference()),
        )
    };
    let dup_err = board()
        .bound_application_query::<DuplicateBinding>(duplicate_def())
        .bound_application_query::<DuplicateBinding>(duplicate_def())
        .build()
        .expect_err("duplicate query definition is still refused");
    assert!(
        matches!(dup_err, ApplicationSchemaDeclarationDenial::DuplicateMember),
        "unexpected error: {dup_err:?}"
    );
    let _ = (
        DuplicateReq { project: 1 }.project,
        TaskRow::key::<DuplicateQuery>(),
    );
}

pub(super) fn conflicting_binding_refusal() -> WorthQueryApplicationPreparationDenial {
    let conflict_decl = conflicting::ConflictSchema::declaration()
        .expect("conflicting bindings reach installation intact");
    let clock = WorthQueryAdmissionClock::system();
    let limits = WorthQueryApplicationLimits::bounded_serial(clock)
        .install()
        .expect("limits install");
    let validated = ApplicationProgramAuthoring::<
        conflicting::ConflictSchema,
        conflicting::ConflictProgram,
    >::begin()
    .with_schema(&conflict_decl)
    .validated_program()
    .expect("program validates");
    let _ = conflicting::ConflictReqA { project: 1 };
    in_memory_program(
        validated,
        conflict_decl,
        (conflicting::ConflictRt::new(),),
        ApplicationBuildIdentity::parse("7a7a7a7a-7a7a-7a7a-7a7a-7a7a7a7a7a7a").unwrap(),
        limits,
        |_, _, _| Ok(()),
    )
    .err()
    .expect("conflicting binding identity is refused at installation")
}

pub(super) struct RepeatedBindingSchema;

impl ApplicationSchema for RepeatedBindingSchema {
    const OWNER: &'static str = "macros.parity.repeated";
    const NAME: &'static str = "repeated_board";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        let shape = ApplicationQueryResultShapeBuilder::<
            Self,
            RepeatedQuery,
            Task,
            TaskRow,
            RowBinding,
        >::new(entity(Board, Task))
        .build();
        let definition = RepeatedQuery::definition_with(shape).root_path(
            ApplicationQueryRootPath::from(entity(Board, Project))
                .forward(relation(Board, Project, Contains)),
        );
        ApplicationSchemaDeclarationBuilder::from_fragment(Board)?
            .principal_binding(GenericBoardPrincipal::reference())
            .bound_application_query::<RepeatedBinding>(definition)
            .application_query_binding::<RepeatedBinding>()
            .build()
    }
}

#[derive(Clone, Debug, serde::Serialize, WorthQuery)]
#[worth_query(
    schema = RepeatedBindingSchema,
    context = GenericBoardContext,
    namespace = CONFLICT_NS,
    query = RepeatedQuery,
    binding = RepeatedBinding,
    result = RowBinding,
    public = true, root = Task,
    explicit_shape,
    limits = 2,
    name = "repeated_query",
)]
struct RepeatedRequest {
    #[worth_query(scope = ProjectFactsValue::COL.key)]
    project: u64,
}
