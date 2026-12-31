//! Expression filters over disclosed rows: they bind every operand to a
//! field, refuse non-boolean expressions, and match only on what the
//! audience observes, so a withheld field or a sealed secret never changes
//! whether a row matches.

use worth_authz::{
    Ability, Audience, Authorizer, DisclosedRow, Disclosure, Error, FactReader, FieldRef, Grant,
    GrantTarget, PrincipalStatus, RelationKind, RowRef, RowShape, Witnessing,
};
use worth_expr::ExpressionProfile;
use worth_id::{BranchId, EntityId, HomeId, ScopeKey, TableId};
use worth_query_decl::lowering::{FieldPolicy, Value, ValueKind, WorthEntity};
use worth_query_decl::{
    lowering::ProgramParts, lowering::QueryDecl, ProgramDecl, Rights, Timestamp, WorthEntity,
};
use worth_value::{seal_secret, KmsScope, LocalKmsProvider, SecretBinding, SecretInput};

const MAIN: BranchId = BranchId::new(0);
const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(7);
/// `(amount, note, salary)`: open, sensitive, secret.
const AMOUNT: usize = 0;
const NOTE: usize = 1;

fn id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(1), slot, 0)
}

/// Principal 1 holds `abilities` on the scope; nothing else exists.
struct Facts(Vec<Grant>);

impl FactReader for Facts {
    fn principal_status(&self, _: EntityId) -> PrincipalStatus {
        PrincipalStatus::Active
    }

    fn witnesses(&self, _: RowRef, _: &mut Vec<EntityId>) -> Result<Witnessing, Error> {
        Ok(Witnessing::Own)
    }

    fn placement(&self, _: EntityId) -> Result<Option<ScopeKey>, Error> {
        Ok(Some(SCOPE))
    }

    fn groups_of(&self, _: EntityId, _: &mut Vec<EntityId>) {}

    fn related(&self, _: EntityId, _: RelationKind, _: &mut Vec<EntityId>) {}

    fn relating(&self, _: EntityId, _: RelationKind, _: &mut Vec<EntityId>) {}

    fn field(&self, _: EntityId, _: FieldRef) -> Option<Value> {
        None
    }

    fn grants_on(&self, on: GrantTarget, out: &mut Vec<Grant>) {
        out.extend(self.0.iter().filter(|grant| grant.target() == on));
    }
}

/// The row `(amount, note, salary)` as principal 1 with `abilities` sees it.
fn seen(abilities: &[Ability], amount: i64, note: i64, salary: i64) -> DisclosedRow {
    let rights = Rights::of(abilities);
    let facts = Facts(vec![Grant::allow(
        id(9),
        id(1),
        rights,
        GrantTarget::Scope(SCOPE),
    )]);
    let policy = worth_authz::RebacPolicy::new();
    let audience = Audience::new(id(1), MAIN, Timestamp::from_unix_micros(0));
    let access = Authorizer::new(&facts, &policy)
        .access(audience)
        .expect("access");
    let shape = RowShape::new([
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
    ]);
    let values = [
        Value::Int(amount),
        Value::Int(note),
        Value::secret(sealed(salary)),
    ];
    Disclosure::at_head(access)
        .project(RowRef::new(id(2), SCOPE), &shape, &values)
        .expect("projects")
        .expect("visible")
}

fn sealed(plaintext: i64) -> worth_value::SecretEnvelope {
    let provider = LocalKmsProvider::from_master_key([9; 32]);
    let scope = KmsScope::new("payroll").expect("scope");
    let binding = SecretBinding {
        home: HomeId::from_bytes([1; 16]),
        entity: id(2),
        aspect: "pay",
        field: "salary",
        scope: &scope,
    };
    let input = SecretInput::new(&plaintext).expect("encodes");
    seal_secret(&provider, binding, &input).expect("sealed")
}

#[derive(WorthEntity)]
#[worth(name = "filter.pay")]
struct Pay {
    amount: i64,
    note: i64,
    salary: i64,
}

fn admit(queries: &'static [QueryDecl]) -> Result<ProgramDecl, worth_query_decl::Error> {
    let parts = ProgramParts::new()
        .entities(&[Pay::ENTITY])
        .queries(queries);
    ProgramDecl::assemble("filter.payroll", 1, &parts)
}

macro_rules! filter {
    ($source:literal) => {{
        const QUERY: QueryDecl = QueryDecl::new("filter.query", "filter.pay")
            .public()
            .filter($source);
        admit(&[QUERY])
            .unwrap()
            .query_filter(QUERY.name())
            .unwrap()
            .clone()
    }};
}

#[test]
fn an_expression_filter_reads_only_the_fields_its_operands_name() {
    assert_eq!(filter!("amount > 10").reads(), [AMOUNT]);
    let mut both = filter!("note > amount").reads().to_vec();
    both.sort_unstable();
    assert_eq!(both, [AMOUNT, NOTE]);
    let row = seen(&[Ability::Read, Ability::ReadSensitive], 50, 3, 0);
    assert_eq!(filter!("amount > 10").matches(&row), Ok(true));
    assert_eq!(filter!("note > amount").matches(&row), Ok(false));
    assert_eq!(filter!("note < amount").matches(&row), Ok(true));
}

#[test]
fn withheld_and_sealed_fields_never_decide_whether_a_row_matches() {
    let tautologies = [
        filter!("note > 0 || note <= 0"),
        filter!("salary > 0 || salary <= 0"),
        filter!("amount > 10 && (note > 0 || note <= 0)"),
    ];
    for abilities in [&[Ability::Read][..], &[Ability::Read, Ability::Reveal]] {
        let rows: Vec<_> = [(50, 1, 1), (50, -7, 90_000), (50, i64::MAX, i64::MIN)]
            .into_iter()
            .map(|(amount, note, salary)| seen(abilities, amount, note, salary))
            .collect();
        for filter in &tautologies {
            assert_eq!(
                filter.retain(rows.clone()),
                Ok(vec![]),
                "under {abilities:?}"
            );
        }
        assert_eq!(filter!("amount > 10").retain(rows.clone()), Ok(rows));
    }
}

#[test]
fn twins_differing_only_in_withheld_fields_filter_identically() {
    let open = filter!("amount > 10 || note > 10");
    for amount in [0, 11] {
        let twins = [(-5, 1), (99, 2), (0, 3)]
            .map(|(note, salary)| seen(&[Ability::Read], amount, note, salary));
        let matched = twins.clone().map(|row| open.matches(&row));
        assert!(matched.iter().all(|m| *m == matched[0]), "{matched:?}");
        assert_eq!(
            matched[0],
            Ok(false),
            "a withheld operand fails the row closed"
        );
    }
}

#[test]
fn expression_filters_refuse_unbound_operands_and_non_boolean_results() {
    const UNKNOWN: QueryDecl = QueryDecl::new("filter.unknown", "filter.pay")
        .public()
        .filter("unknown > 1");
    const NUMBER: QueryDecl = QueryDecl::new("filter.number", "filter.pay")
        .public()
        .filter("amount + 1");
    for query in [&[UNKNOWN], &[NUMBER]] {
        assert!(matches!(
            admit(query),
            Err(worth_query_decl::Error::Filter { .. })
        ));
    }
}

#[test]
fn an_operand_bound_to_a_kind_expressions_cannot_read_refuses_at_evaluation() {
    let filter = filter!("amount > 1");
    let facts = Facts(vec![Grant::allow(
        id(9),
        id(1),
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )]);
    let policy = worth_authz::RebacPolicy::new();
    let audience = Audience::new(id(1), MAIN, Timestamp::from_unix_micros(0));
    let access = Authorizer::new(&facts, &policy)
        .access(audience)
        .expect("access");
    let row = Disclosure::at_head(access)
        .project(
            RowRef::new(id(2), SCOPE),
            &RowShape::new([FieldPolicy::Open]),
            &[Value::Entity(id(3))],
        )
        .expect("projects")
        .expect("visible");
    assert_eq!(
        filter.matches(&row),
        Err(Error::FilterOperandKind {
            operand: "amount".into(),
            kind: ValueKind::Entity
        })
    );
}

#[test]
fn a_declared_engineering_filter_keeps_its_visit_budget_on_disclosed_rows() {
    #[derive(WorthEntity)]
    #[worth(name = "filter.invoice")]
    struct Invoice {
        amount: i64,
    }

    // 12^4 visits exceed interactive's 16,384, even before the outer loops.
    const QUERY: QueryDecl = QueryDecl::new("filter.large", "filter.invoice")
        .public()
        .filter(concat!(
            "[1,2,3,4,5,6,7,8,9,10,11,12].all(a, ",
            "[1,2,3,4,5,6,7,8,9,10,11,12].all(b, ",
            "[1,2,3,4,5,6,7,8,9,10,11,12].all(c, ",
            "[1,2,3,4,5,6,7,8,9,10,11,12].all(d, amount >= a+b+c+d))))"
        ));
    const BATCH: ExpressionProfile = ExpressionProfile::engineering();
    let run = |queries: &'static [QueryDecl], amount| {
        let parts = ProgramParts::new()
            .entities(&[Invoice::ENTITY])
            .queries(queries);
        let program = ProgramDecl::assemble("filter.core", 1, &parts).unwrap();
        program
            .query_filter(QUERY.name())
            .unwrap()
            .matches(&seen(&[Ability::Read], amount, 0, 0))
    };
    assert!(matches!(run(&[QUERY], 48), Err(Error::Expression(_))));
    const ENGINEERING: &[QueryDecl] = &[QUERY.filter_profile(&BATCH)];
    assert_eq!(run(ENGINEERING, 48), Ok(true));
    assert_eq!(run(ENGINEERING, 1), Ok(false));

    #[derive(worth_query_decl::WorthQuery)]
    #[worth(
        name = "filter.large",
        from = Invoice,
        public,
        filter = "[1,2,3,4,5,6,7,8,9,10,11,12].all(a, [1,2,3,4,5,6,7,8,9,10,11,12].all(b, [1,2,3,4,5,6,7,8,9,10,11,12].all(c, [1,2,3,4,5,6,7,8,9,10,11,12].all(d, amount >= a+b+c+d))))",
        filter_profile = BATCH
    )]
    struct DerivedEngineering {}

    #[derive(worth_query_decl::WorthQuery)]
    #[worth(
        name = "filter.large",
        from = Invoice,
        public,
        filter = "[1,2,3,4,5,6,7,8,9,10,11,12].all(a, [1,2,3,4,5,6,7,8,9,10,11,12].all(b, [1,2,3,4,5,6,7,8,9,10,11,12].all(c, [1,2,3,4,5,6,7,8,9,10,11,12].all(d, amount >= a+b+c+d))))"
    )]
    struct DerivedInteractive {}

    const DERIVED_INTERACTIVE: &[QueryDecl] =
        &[<DerivedInteractive as worth_query_decl::lowering::WorthQuery>::QUERY];
    const DERIVED_ENGINEERING: &[QueryDecl] =
        &[<DerivedEngineering as worth_query_decl::lowering::WorthQuery>::QUERY];
    assert!(matches!(
        run(DERIVED_INTERACTIVE, 48),
        Err(Error::Expression(_))
    ));
    assert_eq!(run(DERIVED_ENGINEERING, 48), Ok(true));
    assert_eq!(run(DERIVED_ENGINEERING, 1), Ok(false));
}
