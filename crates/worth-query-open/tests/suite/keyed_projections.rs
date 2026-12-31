//! Features in separate definitions follow named expressions in a shared workspace.
//! Only the binding and expression text are authored. Evaluating a reference
//! records the next lookup on the same subject, including a missing name.

use super::fixture::{config, grant, principal, text, EDITED_ELSEWHERE, OWNER, SCOPE, VIEWER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, ProducerRefusal,
    RebacPolicy, WorthAction, WorthEntity, WorthProducer,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

type Name = BoundedString<24>;

#[derive(WorthEntity)]
#[worth(name = "model.workspace")]
pub struct Workspace {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "model.parameter", disclosed_with = Workspace)]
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

#[derive(WorthAction)]
#[worth(
    name = "model.edit",
    writes(Workspace, Parameter, Definition, Feature, Source)
)]
pub struct Edit {}

worth_program! {
    pub struct Model;
    name: "model",
    entities: [Workspace, Parameter, Definition, Feature],
    relations: [Source],
    producers: [Evaluate],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Writer<'a> = Draft<'a, Model, Edit>;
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
                let Some(expr) = reads.linked_keyed::<Source, _, _, _>(
                    id,
                    key.as_str().as_bytes(),
                    Parameter::EXPRESSION,
                )?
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

fn edit<R>(s: &Session<Model>, mut write: impl FnMut(&mut Writer<'_>) -> Result<R, Error>) -> R {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| write(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn parameter(
    w: &mut Writer<'_>,
    workspace: EntityRef<Workspace>,
    key: &str,
    expr: &str,
) -> Result<EntityRef<Parameter>, Error> {
    w.insert_child(
        workspace,
        key.as_bytes(),
        Parameter {
            workspace,
            expression: text(expr),
            note: 0,
        },
    )
}

fn feature(
    w: &mut Writer<'_>,
    workspace: EntityRef<Workspace>,
    key: &str,
) -> Result<EntityRef<Feature>, Error> {
    let definition = w.in_scope(SCOPE).insert(Definition { number: 1 })?;
    let id = w.insert(Feature {
        definition,
        binding: text(key),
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
    let (workspace, features) = edit(&s, |w| {
        let ws = w.insert(Workspace { number: 1 })?;
        Ok((ws, [feature(w, ws, "a")?, feature(w, ws, "b")?]))
    });
    assert_eq!(values(&s, features), [0, 0]);
    take(&calls);
    let a = edit(&s, |w| parameter(w, workspace, "a", "12"));
    assert_eq!(take(&calls), [features[0].id()]);
    edit(&s, |w| parameter(w, workspace, "b", "8"));
    assert_eq!(take(&calls), [features[1].id()]);
    assert_eq!(values(&s, features), [12, 8]);
    edit(&s, |w| w.set(a, Parameter::EXPRESSION, text("24")));
    assert_eq!(take(&calls), [features[0].id()]);
    assert_eq!(values(&s, features), [24, 8]);
    edit(&s, |w| {
        w.set(a, Parameter::NOTE, 42)?;
        let other = w.insert(Workspace { number: 2 })?;
        parameter(w, other, "a", "500")
    });
    assert!(take(&calls).is_empty());
    edit(&s, |w| w.delete(a));
    assert_eq!(take(&calls), [features[0].id()]);
    assert_eq!(values(&s, features), [0, 8]);
    edit(&s, |w| parameter(w, workspace, "a", "90"));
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
    let (ws, features) = edit(&s, |w| {
        let ws = w.in_scope(hidden).insert(Workspace { number: 1 })?;
        Ok((ws, [feature(w, ws, "a")?, feature(w, ws, "b")?]))
    });
    assert_eq!(values(&viewer, features), [0, 0]);
    take(&calls);
    let a = edit(&s, |w| parameter(w, ws, "a", "51"));
    assert!(!viewer.pin().unwrap().exists(a).unwrap());
    edit(&s, |w| w.set(a, Parameter::EXPRESSION, text("52")));
    assert_eq!(values(&viewer, features), [0, 0]);
    assert!(take(&calls).is_empty());
    edit(&s, |w| w.move_scope(ws, SCOPE));
    assert_eq!(values(&viewer, features), [52, 0]);
    take(&calls);
    edit(&s, |w| w.set(a, Parameter::EXPRESSION, text("53")));
    assert_eq!(take(&calls), [features[0].id()]);
    edit(&s, |w| w.move_scope(ws, hidden));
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
    let (features, left, right, half) = edit(&s, |w| {
        let ws = w.insert(Workspace { number: 1 })?;
        let left = parameter(w, ws, "left", "20")?;
        let right = parameter(w, ws, "right", "60")?;
        let half = parameter(w, ws, "half", "left")?;
        Ok((
            [feature(w, ws, initial)?, feature(w, ws, "")?],
            left,
            right,
            half,
        ))
    });
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    branches.switch(fork).unwrap();
    edit(&s, |w| match change {
        BranchEdit::Unbind => w.set(features[0], Feature::BINDING, text("")),
        BranchEdit::Retarget => w.set(half, Parameter::EXPRESSION, text("right")),
        BranchEdit::Bind => w.set(features[0], Feature::BINDING, text("half")),
    });
    let commit = s.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    edit(&s, |w| w.set(features[1], Feature::BINDING, text("half")));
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
    edit(&s, |w| w.set(stale, Parameter::EXPRESSION, text("36")));
    assert!(take(&calls).is_empty());
    edit(&s, |w| w.set(live, Parameter::EXPRESSION, text("48")));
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
    edit(&s, |w| w.set(right, Parameter::EXPRESSION, text("88")));
    assert!(take(&calls).is_empty());
    edit(&s, |w| w.set(left, Parameter::EXPRESSION, text("20")));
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
                let note = reads.scoped::<Attempt>().linked_keyed::<Source, _, _, _>(
                    id,
                    b"missing",
                    Parameter::NOTE,
                );
                Ok(note.ok().flatten().unwrap_or_default())
            })
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let before = s.pin().unwrap().commit();
    let result = s.act(Run::fresh(s.principal(), Edit {}), |w, _| {
        let ws = w.insert(Workspace { number: 1 })?;
        feature(w, ws, "missing")
    });
    assert!(matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    assert_eq!(s.pin().unwrap().commit(), before);
}
