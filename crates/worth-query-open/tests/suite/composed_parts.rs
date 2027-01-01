//! Domain code names its own declarations even when another part calls it.
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::time::Duration;
use worth_query_decl::lowering::{Declares, Disclosed, Entity, ProgramScope};
use worth_query_decl::{
    worth_part, worth_program, BranchAuthorization, EntityRef, PurposeId, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity, WorthProducer,
};
use worth_query_host::{
    Acted, Draft, Error, Home, InstalledAction, Occurrence, Run, ScheduledAction, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{PartBuilder, RamDisk, RamMedia};

use super::fixture::{answered, config, principal, EDITOR, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "model.body")]
pub struct Body {
    pub length: i64,
    pub height: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "model.body_op")]
#[repr(u8)]
pub enum BodyOp {
    InsertAndResize { cost: i64 } = 1,
    SetLength { id: EntityRef<Body>, length: i64 } = 2,
}

#[derive(WorthAction)]
#[worth(name = "model.edit", writes(Body))]
pub struct Edit {
    pub op: BodyOp,
}

impl<P> InstalledAction<P> for Edit
where
    P: ProgramScope + Declares<Entity, Body>,
{
    type Output = Option<EntityRef<Body>>;
    type Refusal = Error;

    fn apply(
        draft: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        match input.op {
            BodyOp::InsertAndResize { cost } => {
                let now = draft.now()?;
                draft.require(worth_query_host::Precondition::Before(
                    now.checked_add_elapsed(Duration::from_secs(1))?,
                ))?;
                let id = draft.insert(Body {
                    length: 4,
                    height: 6,
                    cost,
                })?;
                draft.set(id, Body::LENGTH, 5)?;
                Ok(Some(id))
            }
            BodyOp::SetLength { id, length } => {
                draft.set(id, Body::LENGTH, length)?;
                Ok(None)
            }
        }
    }
}

#[derive(WorthAction)]
#[worth(name = "model.tick", writes(Body))]
pub struct Tick {}

impl<P> ScheduledAction<P> for Tick
where
    P: ProgramScope + Declares<Entity, Body>,
{
    fn apply_scheduled(
        _: &mut Draft<'_, P, Self>,
        _: &Occurrence,
        _: &P::Resources,
    ) -> Result<(), Error> {
        Ok(())
    }
}

#[derive(WorthProducer)]
#[worth(name = "model.width", subject = Body, output = i64, reads(Body::LENGTH))]
pub struct Width;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "model.measure", question = EntityRef<Body>, output = i64, reads(Body::{COST, HEIGHT, LENGTH}))]
pub struct Measure;

worth_part! {
    pub struct Model;
    declare: [Body, Width, Edit, Tick, Measure],
}

fn model(builder: PartBuilder<Model>) -> PartBuilder<Model> {
    builder
        .bind_producer::<Width>(|reads, id| Ok(reads.read_field(id, Body::LENGTH)? * 2))
        .bind_recipe::<Measure>(|model, id| Ok(model.output::<Width>(*id)?.unwrap()))
}

#[derive(WorthProducer)]
#[worth(name = "assembly.height", subject = Body, output = i64, reads(Body::HEIGHT))]
pub struct Height;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "assembly.total", question = EntityRef<Body>, output = i64, reads(Body::{COST, HEIGHT, LENGTH}), uses(Measure))]
pub struct Total;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "assembly.offer", question = EntityRef<Body>, output = Vec<u8>, reads(Body::{COST, HEIGHT, LENGTH}), memo = none)]
pub struct Offer;

worth_part! {
    pub struct Assembly;
    uses: [Model],
    declare: [Height, Total, Offer],
}

fn assembly(builder: PartBuilder<Assembly>) -> PartBuilder<Assembly> {
    builder
        .bind_producer::<Height>(|reads, id| Ok(reads.read_field(id, Body::HEIGHT)?))
        .bind_recipe::<Total>(|assembly, id| {
            let width = answered(assembly.part::<Model>().ask::<Measure>(id)?);
            Ok(width + assembly.output::<Height>(*id)?.unwrap())
        })
        .bind_recipe::<Offer>(|reads, id| {
            let body = reads.view(*id)?;
            assert_eq!(reads.part::<Model>().field(*id, Body::COST)?, body.cost);
            Ok(offer(body.length, body.cost))
        })
}

fn offer(length: i64, cost: Disclosed<i64>) -> Vec<u8> {
    format!("{length}:{cost:?}").into_bytes()
}

worth_program! {
    pub struct App;
    name: "composed.app",
    parts: [Model, Assembly],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<App> {
    worth_query_open::HomeBuilder::<App>::new(RamMedia::new(disk), config())
        .bind_part::<Model>(model)
        .bind_part::<Assembly>(assembly)
        .open()
        .unwrap()
        .0
}

#[test]
fn duplicate_schedule_handlers_across_parts_refuse_open_in_either_order() {
    fn bind_model(part: PartBuilder<Model>) -> PartBuilder<Model> {
        model(part).bind_schedule::<Tick>()
    }

    fn bind_assembly(part: PartBuilder<Assembly>) -> PartBuilder<Assembly> {
        assembly(part).bind_schedule::<Tick>()
    }

    for model_first in [true, false] {
        let builder =
            worth_query_open::HomeBuilder::<App>::new(RamMedia::new(&RamDisk::new()), config());
        let builder = if model_first {
            builder
                .bind_part::<Model>(bind_model)
                .bind_part::<Assembly>(bind_assembly)
        } else {
            builder
                .bind_part::<Assembly>(bind_assembly)
                .bind_part::<Model>(bind_model)
        };
        let error = builder
            .open()
            .err()
            .expect("duplicate schedule handlers opened");
        assert!(matches!(
            worth_query_runtime::error_inner(&error),
            worth_query_runtime::ErrorInner::Unsupported {
                item: "model.tick",
                why: "schedule handler already registered",
            }
        ));
    }
}

fn insert(editor: &Session<App>, cost: i64) -> EntityRef<Body> {
    editor
        .act(Run::fresh(Edit {
            op: BodyOp::InsertAndResize { cost },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .unwrap()
}

#[test]
fn narrowed_actions_reborrow_one_draft_and_previews_stay_unpublished() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = insert(&editor, 17);
    let editor = editor.with_purpose(Some(PurposeId::new(9)));
    let branch = editor.branches().create("trial").unwrap();
    editor.branches().switch(branch).unwrap();
    let model = editor.part::<Assembly>().part::<Model>();
    assert_eq!(model.purpose(), editor.purpose());
    assert_eq!(model.current_branch().unwrap(), branch);
    assert_eq!(model.principal(), editor.principal());
    assert_eq!(model.pin().unwrap().view(id).unwrap().length, 5);
    let preview = editor
        .preview(
            worth_query_host::Run::fresh(Edit {
                op: BodyOp::SetLength { id, length: 11 },
            }),
            |_, preview| Ok(preview.part::<Assembly>().part::<Model>().view(id)?.length),
        )
        .unwrap();
    assert_eq!(preview, 11);
    assert_eq!(model.pin().unwrap().view(id).unwrap().length, 5);
    model
        .act(Run::fresh(Edit {
            op: BodyOp::SetLength { id, length: 7 },
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().view(id).unwrap().length, 7);
    editor.branches().switch(MAIN).unwrap();
    assert_eq!(model.current_branch().unwrap(), branch);
    assert_eq!(editor.pin().unwrap().view(id).unwrap().length, 5);
}

#[test]
fn nested_part_memos_survive_reopen_and_track_their_settled_inputs() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let id = insert(&home.session(actor).unwrap(), 17);
    let read = |home: &Home<App>, expected, ran| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        let writer = worth_query_ops::OpsHome::new(home).memo_writer();
        let total = || {
            let pin = pin.program_part::<Assembly>();
            writer.part::<Assembly>().save::<Total>(&pin, id).unwrap()
        };
        let total = || runs::<_, Total, _>(home, &pin, total);
        assert_eq!(
            runs::<_, Measure, _>(home, &pin, total),
            ((expected, ran), ran)
        );
        // Ask both again from other scopes, the child alone among them.
        let again = || {
            assert_eq!(pin.once::<Total>(id).unwrap(), expected);
            let pin = pin.program_part::<Model>();
            writer.part::<Model>().save::<Measure>(&pin, id).unwrap()
        };
        let again = || runs::<_, Total, _>(home, &pin, again);
        let width = pin.output::<Width>(id).unwrap().unwrap();
        assert_eq!(runs::<_, Measure, _>(home, &pin, again), ((width, 0), 0));
    };
    read(&home, 16, 1);
    read(&home, 16, 0);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    read(&home, 16, 0);
    // Only Width changes. The parent must inherit the nested dependency.
    home.session(actor)
        .unwrap()
        .act(Run::fresh(Edit {
            op: BodyOp::SetLength { id, length: 7 },
        }))
        .and_then(Acted::executed)
        .unwrap();
    read(&home, 20, 1);
}

#[test]
fn supplier_bytes_hide_cost_on_the_pin_and_inside_the_part_footprint() {
    let world = |cost| {
        let home = open(&RamDisk::new());
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let id = insert(&editor, cost);
        let supplier = home.session(principal(&home, "supplier", VIEWER)).unwrap();
        let observe = |session: &Session<App>, allowed| -> Result<_, Error> {
            let pin = session.pin()?.program_part::<Assembly>();
            let body = pin.view(id)?;
            assert_eq!(body.cost, allowed);
            let direct = offer(body.length, body.cost);
            let confined = pin.once::<Offer>(id)?;
            assert_eq!(direct, confined);
            Ok(direct)
        };
        let privileged = observe(&editor, Disclosed::Present(cost)).unwrap();
        let restricted = observe(&supplier, Disclosed::Withheld).unwrap();
        (privileged, restricted)
    };
    let (cheap, first) = world(3);
    let (expensive, second) = world(99_999);
    assert_ne!(cheap, expensive);
    assert_eq!(first, second);
}
