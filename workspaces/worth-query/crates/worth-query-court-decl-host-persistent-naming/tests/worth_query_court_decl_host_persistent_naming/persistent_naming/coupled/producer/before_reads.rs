//! In a world installed here, the producer's Preserve, for an edit value
//! registered here, resolves held names at a basis before the edit: the one its
//! previous publication consumed, or the one the edit was admitted on. Only
//! these worlds bind the two phases to producers that may (`Observing`), whose
//! publications a source scope owns; every other world's are independent.
use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use worth_query_decl::facade::application_naming::{
    NameResolutionDenial, NameSelection, ResolvedName,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::application_naming::{
    BeforeNameResolution, ExecutionNameResolveDenial, WorthQueryDecisionNameDenial,
};

worth_query_operation!(pub ReadNames for Schema, input preserve::InputBinding; access {
    read_entities: [Model, Member];
    read_fields: [ModelFactsRow::select_modelkey(), select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    read_relations: [ModelMember]; principal_only: [];
});
impl ApplicationOperationAuthorization<Schema> for ReadNames {
    type Mode = PrincipalOnly;
}

// The same reads, with work enough to admit a name and not to walk it.
worth_query_operation!(pub ReadNamesBriefly for Schema, input preserve::InputBinding; access {
    read_entities: [Model, Member];
    read_fields: [ModelFactsRow::select_modelkey(), select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    read_relations: [ModelMember]; principal_only: [];
});
impl ApplicationOperationAuthorization<Schema> for ReadNamesBriefly {
    type Mode = PrincipalOnly;
}

// The members alone, without the models that own them.
worth_query_operation!(pub ReadMemberNames for Schema, input preserve::InputBinding; access {
    read_entities: [Member];
    read_fields: [select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    principal_only: [];
});
impl ApplicationOperationAuthorization<Schema> for ReadMemberNames {
    type Mode = PrincipalOnly;
}

thread_local! {
    static INSTALLING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the installation running on this thread reads earlier bases.
pub(super) fn installing() -> bool {
    INSTALLING.with(Cell::get)
}

/// The seeded world on a Memory and on a Directory Home, whose producer reads
/// earlier bases.
pub(super) fn homes() -> [World; 2] {
    INSTALLING.with(|installing| installing.set(true));
    let homes = crate::persistent_naming::projection_reads::homes();
    INSTALLING.with(|installing| installing.set(false));
    homes
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    macro_rules! read {
        ($read:ty) => {
            <$read>::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish()
        };
    }
    schema
        .declared_operation::<ReadNames>(read!(ReadNames))
        .declared_operation::<ReadNamesBriefly>(read!(ReadNamesBriefly))
        .operation_projection_work_budget(ReadNamesBriefly::reference(), 1)
        .declared_operation::<ReadMemberNames>(read!(ReadMemberNames))
}

pub(super) fn contracts(
    contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    contracts.producer::<initial::Observing>()?;
    contracts.producer::<preserve::Observing>()?;
    contracts.conditional::<initial::Readiness<initial::Observing>>()?;
    contracts.conditional::<preserve::Readiness<preserve::Observing>>()?;
    Ok(())
}

pub(super) fn install(
    setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.producer::<initial::Observing>(initial::Provider)?;
    setup.producer::<preserve::Observing>(preserve::Provider)?;
    setup.conditional::<initial::Readiness<initial::Observing>>(())?;
    setup.conditional::<preserve::Readiness<preserve::Observing>>(())
}

/// The basis the names are resolved at.
#[derive(Clone, Copy, Debug)]
pub enum Basis {
    /// What the producer's previous publication consumed.
    Predecessor,
    /// What the edit was admitted on.
    Admitted,
}

/// The operation the names are resolved through.
#[derive(Clone, Copy, Debug)]
pub enum Through {
    Names,
    Briefly,
    MembersAlone,
}

#[derive(Clone, Debug)]
pub struct ReadPlan {
    pub basis: Basis,
    pub through: Through,
    pub held: Vec<(WorthQueryName<Member>, NameSelection)>,
    /// A member the Preserve also reads now, to compare with what it resolves.
    pub current: Option<String>,
}

/// What one held name resolved to, records read back at the same basis.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    Exact {
        key: String,
        value: u64,
        /// Whether reacquiring the plan's current member at this basis gives
        /// the resolved handle; `None` for a plan that reads none.
        is_current: Option<bool>,
    },
    Plural(Vec<String>),
    Retired,
    /// Each candidate and the keys of the models that own it.
    Ambiguous(Vec<(WorthQueryName<Member>, Vec<String>)>),
    Unknown,
    Refused(WorthQueryDecisionNameDenial),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Observed {
    pub answers: Vec<Answer>,
    /// The current member's value now.
    pub current_value: Option<u64>,
}

static PLANS: Mutex<BTreeMap<u64, ReadPlan>> = Mutex::new(BTreeMap::new());
static OBSERVED: Mutex<BTreeMap<u64, Observed>> = Mutex::new(BTreeMap::new());

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Has the Preserve for an edit to `value` read `plan`.
pub fn read_before(value: u64, plan: ReadPlan) {
    lock(&PLANS).insert(value, plan);
}

/// What the last Preserve for an edit to `value` read.
pub fn observed(value: u64) -> Option<Observed> {
    lock(&OBSERVED).remove(&value)
}

type MemberIdentity = WorthQueryInvariantEntityIdentity<Schema, Member>;
type Before<'borrow, 'reader, 'runtime, Read> =
    BeforeDecisionReader<'borrow, 'reader, 'runtime, Schema, Read>;

pub(super) fn decide(
    reader: &mut DecisionReader<'_, '_, '_, Schema, preserve::Binding>,
    value: u64,
) -> Result<(), HandlerExecutionDenial> {
    let Some(plan) = lock(&PLANS).get(&value).cloned() else {
        return Ok(());
    };
    let mut seen = Observed::default();
    let mut current = None;
    if let Some(key) = &plan.current {
        let member = reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"),
            key.clone(),
        )?;
        seen.current_value = reader.field(
            &member,
            select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue"),
        )?;
        current = Some(member);
    }
    let read = match plan.through {
        Through::Names => at(reader, &plan, ReadNames::reference(), |old| {
            seen.answers = answers(old, &plan, current.as_ref());
        }),
        Through::Briefly => at(reader, &plan, ReadNamesBriefly::reference(), |old| {
            seen.answers = answers(old, &plan, current.as_ref());
        }),
        Through::MembersAlone => at(reader, &plan, ReadMemberNames::reference(), |old| {
            seen.answers = answers(old, &plan, current.as_ref());
        }),
    };
    lock(&OBSERVED).insert(value, seen);
    read.map_err(HandlerExecutionDenial::new)
}

/// Reads at the plan's basis, as `operation`.
fn at<Read>(
    reader: &mut DecisionReader<'_, '_, '_, Schema, preserve::Binding>,
    plan: &ReadPlan,
    operation: ApplicationOperationRef<Schema, Read, preserve::Input>,
    read: impl FnOnce(&mut Before<'_, '_, '_, Read>),
) -> Result<(), WorthQueryProducerObservationReadDenial>
where
    Read: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Read::InputBinding: ApplicationStructuredValueBinding<Value = preserve::Input>,
{
    match plan.basis {
        Basis::Predecessor => reader.predecessor_observation(operation, read),
        Basis::Admitted => reader.original_observation(operation, read),
    }
}

fn answers<Read>(
    old: &mut Before<'_, '_, '_, Read>,
    plan: &ReadPlan,
    current: Option<&MemberIdentity>,
) -> Vec<Answer>
where
    Member: OperationReads<Read>,
{
    plan.held
        .iter()
        .map(|(name, selection)| match old.resolve(name, selection) {
            Ok(resolved) => answer(old, resolved, current),
            Err(refusal) => Answer::Refused(refusal),
        })
        .collect()
}

fn answer<Read>(
    old: &mut Before<'_, '_, '_, Read>,
    resolved: BeforeNameResolution<Schema, Member>,
    current: Option<&MemberIdentity>,
) -> Answer
where
    Member: OperationReads<Read>,
{
    let key_of = |old: &mut Before<'_, '_, '_, Read>, member: &BeforeEntity<Schema, Member>| {
        old.field(
            member,
            select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"),
        )
        .expect("a resolved member reads its key")
        .expect("a member has a key")
    };
    match resolved {
        Ok(ResolvedName::Exact(member)) => Answer::Exact {
            key: key_of(old, &member),
            value: old
                .field(
                    &member,
                    select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue"),
                )
                .expect("a resolved member reads its value")
                .expect("a member has a value"),
            is_current: current.map(|current| {
                old.entity(Member::reference(), current)
                    .expect("the member was live before the edit")
                    == member
            }),
        },
        Ok(ResolvedName::Plural(members)) => {
            let mut keys: Vec<_> = members.iter().map(|member| key_of(old, member)).collect();
            keys.sort();
            Answer::Plural(keys)
        }
        Ok(ResolvedName::Retired { .. }) => Answer::Retired,
        Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::Ambiguous {
            candidates,
        })) => Answer::Ambiguous(
            candidates
                .iter()
                .map(|candidate| {
                    let owners = candidate.owners().iter().map(|owner| {
                        old.field(owner, ModelFactsRow::select_modelkey())
                            .expect("an owner reads its key")
                            .expect("a model has a key")
                    });
                    (candidate.name(), owners.collect())
                })
                .collect(),
        ),
        Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::UnknownName)) => {
            Answer::Unknown
        }
        Err(refusal) => panic!("an unforeseen refusal: {refusal:?}"),
    }
}
