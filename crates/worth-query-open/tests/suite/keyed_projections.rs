//! Features in separate definitions follow named expressions in a shared workspace.
//! Only the binding and expression text are authored. Evaluating a reference
//! records the next lookup on the same subject, including a missing name.

use super::fixture::{config, grant, principal, text, EDITED_ELSEWHERE, OWNER, SCOPE, VIEWER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, ProducerRefusal,
    RebacPolicy, ScopeKey, WorthEntity, WorthKey, WorthProducer,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

type Name = BoundedString<24>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "model.param_key", version = 1, life = owner)]
pub struct ParamKey(pub Name);

#[derive(WorthEntity)]
#[worth(name = "model.workspace")]
pub struct Workspace {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "model.parameter", disclosed_with = Workspace, keyed = ParamKey)]
pub struct Parameter {
    pub workspace: EntityRef<Workspace>,
    #[worth(public_projection)]
    pub expression: Name,
    pub note: u64,
}

#[derive(WorthEntity)]
#[worth(name = "model.definition")]
pub struct Definition {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "model.feature", disclosed_with = Definition)]
pub struct Feature {
    pub definition: EntityRef<Definition>,
    pub binding: Name,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "model.source", from = Feature, to = Workspace, max_out = 1, cross_context)]
pub struct Source;

#[derive(worth_query_decl::WorthReads)]
#[worth(linked_keyed(Source, Parameter::NOTE))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "model.unevaluated")]
pub enum Unevaluated {
    #[worth(say = "expression too deep")]
    TooDeep,
}

#[derive(WorthProducer)]
#[worth(includes(Attempt), name = "model.evaluate", refusal = Unevaluated, subject = Feature, output = u64, linked_keyed(Source, Parameter::EXPRESSION), reads(Feature::BINDING))]
pub struct Evaluate;

#[worth_query_host::action(
    name = "model.seed_workspace_and_features",
    writes(Workspace, Definition, Feature, Source)
)]
pub fn seed_workspace_and_features(
    w: &mut Draft<'_, Model, SeedWorkspaceAndFeatures>,
    ws_scope: Option<ScopeKey>,
    first_key: Name,
    second_key: Name,
) -> Result<(EntityRef<Workspace>, [EntityRef<Feature>; 2]), Error> {
    let ws = match ws_scope {
        Some(scope) => w.in_scope(scope).insert(Workspace { number: 1 })?,
        None => w.insert(Workspace { number: 1 })?,
    };
    Ok((
        ws,
        [
            insert_feature(w, ws, first_key)?,
            insert_feature(w, ws, second_key)?,
        ],
    ))
}

#[worth_query_host::action(
    name = "model.seed_single_feature",
    writes(Workspace, Definition, Feature, Source)
)]
pub fn seed_single_feature(
    w: &mut Draft<'_, Model, SeedSingleFeature>,
    key: Name,
) -> Result<EntityRef<Feature>, Error> {
    let ws = w.insert(Workspace { number: 1 })?;
    insert_feature(w, ws, key)
}

#[worth_query_host::action(
    name = "model.seed_merge_world",
    writes(Workspace, Parameter, Definition, Feature, Source)
)]
pub fn seed_merge_world(
    w: &mut Draft<'_, Model, SeedMergeWorld>,
    initial: Name,
) -> Result<
    (
        [EntityRef<Feature>; 2],
        EntityRef<Parameter>,
        EntityRef<Parameter>,
        EntityRef<Parameter>,
    ),
    Error,
> {
    let ws = w.insert(Workspace { number: 1 })?;
    let left = insert_parameter(w, ws, "left", "20")?;
    let right = insert_parameter(w, ws, "right", "60")?;
    let half = insert_parameter(w, ws, "half", "left")?;
    Ok((
        [
            insert_feature(w, ws, initial)?,
            insert_feature(w, ws, text(""))?,
        ],
        left,
        right,
        half,
    ))
}

#[worth_query_host::action(name = "model.add_parameter", writes(Parameter))]
pub fn add_parameter(
    w: &mut Draft<'_, Model, AddParameter>,
    workspace: EntityRef<Workspace>,
    key: Name,
    expression: Name,
) -> Result<EntityRef<Parameter>, Error> {
    w.insert_child(
        workspace,
        &ParamKey(key),
        Parameter {
            workspace,
            expression,
            note: 0,
        },
    )
}

#[worth_query_host::action(name = "model.set_expression", writes(Parameter))]
pub fn set_expression(
    w: &mut Draft<'_, Model, SetExpression>,
    param: EntityRef<Parameter>,
    expression: Name,
) -> Result<(), Error> {
    w.set(param, Parameter::EXPRESSION, expression)
}

#[worth_query_host::action(name = "model.set_note_and_other", writes(Workspace, Parameter))]
pub fn set_note_and_other(
    w: &mut Draft<'_, Model, SetNoteAndOther>,
    param: EntityRef<Parameter>,
    note: u64,
) -> Result<EntityRef<Parameter>, Error> {
    w.set(param, Parameter::NOTE, note)?;
    let other = w.insert(Workspace { number: 2 })?;
    insert_parameter(w, other, "a", "500")
}

#[worth_query_host::action(name = "model.delete_parameter", writes(Parameter))]
pub fn delete_parameter(
    w: &mut Draft<'_, Model, DeleteParameter>,
    param: EntityRef<Parameter>,
) -> Result<(), Error> {
    w.delete(param)
}

#[worth_query_host::action(name = "model.move_workspace", writes(Workspace))]
pub fn move_workspace(
    w: &mut Draft<'_, Model, MoveWorkspace>,
    workspace: EntityRef<Workspace>,
    scope: ScopeKey,
) -> Result<(), Error> {
    w.move_scope(workspace, scope)
}

#[worth_query_host::action(name = "model.set_binding", writes(Feature))]
pub fn set_binding(
    w: &mut Draft<'_, Model, SetBinding>,
    feature: EntityRef<Feature>,
    binding: Name,
) -> Result<(), Error> {
    w.set(feature, Feature::BINDING, binding)
}

worth_program! {
    pub struct Model;
    name: "model",



    declare: [
        Workspace, Parameter, Definition, Feature, Evaluate,
        SeedWorkspaceAndFeatures, SeedSingleFeature, SeedMergeWorld, AddParameter,
        SetExpression, SetNoteAndOther, DeleteParameter, MoveWorkspace, SetBinding,
        Source
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Calls = Arc<Mutex<Vec<EntityId>>>;

fn open(disk: &RamDisk, calls: &Calls) -> Home<Model> {
    let calls = calls.clone();
    worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(disk), config())
        .bind_producer::<Evaluate>(move |reads, id| {
            calls.lock().unwrap().push(id.id());
            let mut key = reads.read_field(id, Feature::BINDING)?;
            if key.as_str().is_empty() {
                return Ok(0);
            }
            let mut divisor = 1;
            for _ in 0..4 {
                let param_key = ParamKey(key.clone());
                let Some(expr) =
                    reads.linked_keyed::<Source, _, _, _>(id, &param_key, Parameter::EXPRESSION)?
                else {
                    return Ok(0);
                };
                if let Ok(value) = expr.as_str().parse::<u64>() {
                    return Ok(value / divisor);
                }
                // A reference denotes half the named value.
                divisor *= 2;
                key = expr;
            }
            Err(Unevaluated::TooDeep.into())
        })
        .open()
        .unwrap()
        .0
}

fn act<A>(s: &Session<Model>, input: A) -> A::Output
where
    Model: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Model, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    s.act(Run::fresh(input))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn insert_parameter<A: worth_query_decl::lowering::Writes<Parameter>>(
    w: &mut Draft<'_, Model, A>,
    workspace: EntityRef<Workspace>,
    key: &str,
    expr: &str,
) -> Result<EntityRef<Parameter>, Error> {
    w.insert_child(
        workspace,
        &ParamKey(text(key)),
        Parameter {
            workspace,
            expression: text(expr),
            note: 0,
        },
    )
}

fn insert_feature<A>(
    w: &mut Draft<'_, Model, A>,
    workspace: EntityRef<Workspace>,
    key: Name,
) -> Result<EntityRef<Feature>, Error>
where
    A: worth_query_decl::lowering::Writes<Definition>
        + worth_query_decl::lowering::Writes<Feature>
        + worth_query_decl::lowering::Writes<Source>,
{
    let definition = w.in_scope(SCOPE).insert(Definition { number: 1 })?;
    let id = w.insert(Feature {
        definition,
        binding: key,
    })?;
    w.relate::<Source>(id, workspace)?;
    Ok(id)
}

fn values(s: &Session<Model>, features: [EntityRef<Feature>; 2]) -> [u64; 2] {
    let pin = s.pin().unwrap();
    features.map(|id| pin.output::<Evaluate>(id).unwrap().unwrap())
}

fn take(calls: &Calls) -> Vec<EntityId> {
    std::mem::take(&mut *calls.lock().unwrap())
}

#[test]
fn only_the_named_reader_wakes_on_birth_edit_deletion_and_rebirth() {
    let calls = Calls::default();
    let home = open(&RamDisk::new(), &calls);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let (workspace, features) = act(
        &s,
        SeedWorkspaceAndFeatures {
            ws_scope: None,
            first_key: text("a"),
            second_key: text("b"),
        },
    );
    assert_eq!(values(&s, features), [0, 0]);
    take(&calls);
    let a = act(
        &s,
        AddParameter {
            workspace,
            key: text("a"),
            expression: text("12"),
        },
    );
    assert_eq!(take(&calls), [features[0].id()]);
    act(
        &s,
        AddParameter {
            workspace,
            key: text("b"),
            expression: text("8"),
        },
    );
    assert_eq!(take(&calls), [features[1].id()]);
    assert_eq!(values(&s, features), [12, 8]);
    act(
        &s,
        SetExpression {
            param: a,
            expression: text("24"),
        },
    );
    assert_eq!(take(&calls), [features[0].id()]);
    assert_eq!(values(&s, features), [24, 8]);
    act(&s, SetNoteAndOther { param: a, note: 42 });
    assert!(take(&calls).is_empty());
    act(&s, DeleteParameter { param: a });
    assert_eq!(take(&calls), [features[0].id()]);
    assert_eq!(values(&s, features), [0, 8]);
    act(
        &s,
        AddParameter {
            workspace,
            key: text("a"),
            expression: text("90"),
        },
    );
    assert_eq!(take(&calls), [features[0].id()]);
    assert_eq!(values(&s, features), [90, 8]);
}

#[test]
fn a_hidden_name_and_a_missing_name_agree_until_their_owner_enters_scope() {
    let calls = Calls::default();
    let home = open(&RamDisk::new(), &calls);
    let who = principal(&home, "editor", OWNER);
    let hidden = EDITED_ELSEWHERE[0];
    grant(&home, ("other", who), OWNER, GrantTarget::Scope(hidden));
    let s = home.session(who).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let (ws, features) = act(
        &s,
        SeedWorkspaceAndFeatures {
            ws_scope: Some(hidden),
            first_key: text("a"),
            second_key: text("b"),
        },
    );
    assert_eq!(values(&viewer, features), [0, 0]);
    take(&calls);
    let a = act(
        &s,
        AddParameter {
            workspace: ws,
            key: text("a"),
            expression: text("51"),
        },
    );
    assert!(!viewer.pin().unwrap().exists(a).unwrap());
    act(
        &s,
        SetExpression {
            param: a,
            expression: text("52"),
        },
    );
    assert_eq!(values(&viewer, features), [0, 0]);
    assert!(take(&calls).is_empty());
    act(
        &s,
        MoveWorkspace {
            workspace: ws,
            scope: SCOPE,
        },
    );
    assert_eq!(values(&viewer, features), [52, 0]);
    take(&calls);
    act(
        &s,
        SetExpression {
            param: a,
            expression: text("53"),
        },
    );
    assert_eq!(take(&calls), [features[0].id()]);
    act(
        &s,
        MoveWorkspace {
            workspace: ws,
            scope: hidden,
        },
    );
    assert_eq!(values(&viewer, features), [0, 0]);
}

enum BranchEdit {
    Unbind,
    Retarget,
    Bind,
}

#[test]
fn merging_an_unbind_preserves_a_new_use_of_the_same_formula() {
    merge_and_revert(BranchEdit::Unbind, [0, 10], [24, 24]);
}

#[test]
fn merging_a_retarget_redirects_both_existing_and_new_users() {
    merge_and_revert(BranchEdit::Retarget, [30, 30], [18, 18]);
}

#[test]
fn concurrent_bindings_to_the_same_name_revert_independently() {
    merge_and_revert(BranchEdit::Bind, [10, 10], [0, 24]);
}

fn merge_and_revert(change: BranchEdit, merged: [u64; 2], reverted: [u64; 2]) {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, &calls);
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let initial = if matches!(change, BranchEdit::Bind) {
        ""
    } else {
        "half"
    };
    let (features, left, right, half) = act(
        &s,
        SeedMergeWorld {
            initial: text(initial),
        },
    );
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    branches.switch(fork).unwrap();
    match change {
        BranchEdit::Unbind => act(
            &s,
            SetBinding {
                feature: features[0],
                binding: text(""),
            },
        ),
        BranchEdit::Retarget => act(
            &s,
            SetExpression {
                param: half,
                expression: text("right"),
            },
        ),
        BranchEdit::Bind => act(
            &s,
            SetBinding {
                feature: features[0],
                binding: text("half"),
            },
        ),
    }
    let commit = s.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    act(
        &s,
        SetBinding {
            feature: features[1],
            binding: text("half"),
        },
    );
    let plan = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(plan.conflicts().is_empty(), "{:?}", plan.conflicts());
    branches
        .merge_branch(fork, Some(plan.digest().unwrap()), None)
        .unwrap();
    assert_eq!(values(&s, features), merged);
    drop(plan);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((s, home));
    disk.crash();
    take(&calls);
    let home = open(&disk, &calls);
    let s = home.session(who).unwrap();
    assert_eq!(values(&s, features), merged);
    assert!(take(&calls).is_empty());
    let (stale, live) = if matches!(change, BranchEdit::Retarget) {
        (left, right)
    } else {
        (right, left)
    };
    act(
        &s,
        SetExpression {
            param: stale,
            expression: text("36"),
        },
    );
    assert!(take(&calls).is_empty());
    act(
        &s,
        SetExpression {
            param: live,
            expression: text("48"),
        },
    );
    assert_eq!(
        values(&s, features),
        merged.map(|v| if v == 0 { 0 } else { 24 })
    );
    assert_eq!(
        take(&calls).len(),
        merged.iter().filter(|&&v| v != 0).count()
    );

    s.branches().revert_commit(commit).unwrap();
    assert_eq!(values(&s, features), reverted);
    take(&calls);
    act(
        &s,
        SetExpression {
            param: right,
            expression: text("88"),
        },
    );
    assert!(take(&calls).is_empty());
    act(
        &s,
        SetExpression {
            param: left,
            expression: text("20"),
        },
    );
    assert_eq!(
        values(&s, features),
        reverted.map(|v| if v == 0 { 0 } else { 10 })
    );
}

#[test]
fn a_caught_undeclared_field_read_refuses_even_when_the_name_is_missing() {
    let home =
        worth_query_open::HomeBuilder::<Model>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Evaluate>(|reads, id| {
                let param_key = ParamKey(text("missing"));
                let note = reads.scoped::<Attempt>().linked_keyed::<Source, _, _, _>(
                    id,
                    &param_key,
                    Parameter::NOTE,
                );
                Ok(note.ok().flatten().unwrap_or_default())
            })
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s.act(Run::fresh(SeedSingleFeature {
        key: text("missing"),
    }));
    assert!(matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    assert_eq!(s.pin().unwrap().commit(), before);
}
