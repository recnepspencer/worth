//! Domain code names its own declarations even when another part calls it.
use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::time::Duration;
use worth_query_decl::{
    worth_part, worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthProducer, WorthSchema,
};
use worth_query_host::{
    Acted, Disclosed, Error, Home, PartBuilder, PurposeId, RamDisk, RamMedia, Reading, Run,
    Session, SnapshotRead, MAIN,
};

use super::fixture::{config, principal, EDITOR, VIEWER};

#[derive(WorthSchema)]
#[worth(entity = "model.body")]
pub struct Body {
    pub length: i64,
    pub height: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthAction)]
#[worth(action = "model.edit", writes(Body))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(producer = "model.width", subject = Body, output = i64, reads(Body::LENGTH))]
pub struct Width;

#[derive(WorthProducer)]
#[worth(producer = "model.measure", evaluation = fresh, output = i64, reads(Body::{COST, HEIGHT, LENGTH}))]
pub struct Measure;

worth_part! {
    pub struct Model;
    entities: [Body], actions: [Edit], producers: [Width, Measure],
}

fn model(builder: PartBuilder<Model>) -> PartBuilder<Model> {
    builder.produce::<Width>(|reads, id| Ok(reads.field(id, Body::LENGTH)? * 2))
}

#[derive(WorthProducer)]
#[worth(producer = "assembly.height", subject = Body, output = i64, reads(Body::HEIGHT))]
pub struct Height;

#[derive(WorthProducer)]
#[worth(producer = "assembly.total", evaluation = fresh, output = i64, reads(Body::{COST, HEIGHT, LENGTH}))]
pub struct Total;

#[derive(WorthProducer)]
#[worth(producer = "assembly.offer", evaluation = fresh, output = Vec<u8>, reads(Body::{COST, HEIGHT, LENGTH}))]
pub struct Offer;

worth_part! {
    pub struct Assembly;
    uses: [Model], producers: [Height, Total, Offer],
}

fn assembly(builder: PartBuilder<Assembly>) -> PartBuilder<Assembly> {
    builder.produce::<Height>(|reads, id| Ok(reads.field(id, Body::HEIGHT)?))
}

worth_program! {
    pub struct App;
    name: "composed.app",
    parts: [Model, Assembly],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<App> {
    Home::<App>::builder(RamMedia::new(disk), config())
        .part::<Model>(model)
        .part::<Assembly>(assembly)
        .open()
        .unwrap()
        .0
}

#[test]
fn duplicate_schedule_handlers_across_parts_refuse_open_in_either_order() {
    fn bind_model(part: PartBuilder<Model>) -> PartBuilder<Model> {
        model(part).on_schedule::<Edit>(|_, _| Ok(()))
    }

    fn bind_assembly(part: PartBuilder<Assembly>) -> PartBuilder<Assembly> {
        assembly(part).on_schedule::<Edit>(|_, _| Ok(()))
    }

    for model_first in [true, false] {
        let builder = Home::<App>::builder(RamMedia::new(&RamDisk::new()), config());
        let builder = if model_first {
            builder
                .part::<Model>(bind_model)
                .part::<Assembly>(bind_assembly)
        } else {
            builder
                .part::<Assembly>(bind_assembly)
                .part::<Model>(bind_model)
        };
        let error = builder
            .open()
            .err()
            .expect("duplicate schedule handlers opened");
        assert!(matches!(
            error,
            Error::Unsupported {
                item: "model.edit",
                why: "schedule handler already registered",
            }
        ));
    }
}

fn insert(editor: &Session<App>, cost: i64) -> EntityRef<Body> {
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |draft| {
            let mut assembly = draft.part::<Assembly>();
            let mut model = assembly.part::<Model>();
            let now = model.now()?;
            model.require_before(now.checked_add_elapsed(Duration::from_secs(1))?)?;
            let id = model.insert(Body {
                length: 4,
                height: 6,
                cost,
            })?;
            draft.set(id, Body::LENGTH, 5)?;
            Ok(id)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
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
    assert_eq!(model.branch().unwrap(), branch);
    assert_eq!(model.principal(), editor.principal());
    assert_eq!(model.pin().unwrap().view(id).unwrap().length, 5);
    let preview = editor
        .preview_act::<Edit, _, _>(
            id.id(),
            None,
            |draft| draft.part::<Model>().set(id, Body::LENGTH, 11),
            |(), preview| Ok(preview.part::<Assembly>().part::<Model>().view(id)?.length),
        )
        .unwrap();
    assert_eq!(preview, 11);
    assert_eq!(model.pin().unwrap().view(id).unwrap().length, 5);
    model
        .act::<Edit, _>(Run::Fresh, id.id(), None, |draft| {
            draft.set(id, Body::LENGTH, 7)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().view(id).unwrap().length, 7);
    editor.branches().switch(MAIN).unwrap();
    assert_eq!(model.branch().unwrap(), branch);
    assert_eq!(editor.pin().unwrap().view(id).unwrap().length, 5);
}

#[test]
fn nested_part_memos_survive_reopen_and_track_their_settled_inputs() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let id = insert(&home.session(actor).unwrap(), 17);
    let rows = [id.id()];
    let leaf = Reading::for_rows(b"width", &rows);
    let total = Reading::for_rows(b"total", &rows);
    let read = |home: &Home<App>, expected, runs| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        let mut parent_runs = 0;
        let mut child_runs = 0;
        let answer = home
            .memo_writer()
            .part::<Assembly>()
            .save::<Total>(&pin.program_part::<Assembly>(), total, |assembly, _| {
                parent_runs += 1;
                let width = assembly
                    .part::<Model>()
                    .produce::<Measure>(leaf, |model, _| {
                        child_runs += 1;
                        Ok(model.produced::<Width, _>(id)?.unwrap())
                    })?;
                Ok(width + assembly.produced::<Height, _>(id)?.unwrap())
            })
            .unwrap();
        assert_eq!((answer, parent_runs, child_runs), (expected, runs, runs));
        // Demand both entries from other scopes, including the child alone.
        assert_eq!(
            pin.ask_once::<Total>(total, |_, _| panic!("lost parent"))
                .unwrap(),
            expected
        );
        let width = home
            .part::<Model>()
            .save::<Measure>(&pin.program_part::<Model>(), leaf, |_, _| {
                panic!("lost child")
            })
            .unwrap();
        assert_eq!(width, pin.produced::<Width>(id).unwrap().unwrap());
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
        .act::<Edit, _>(Run::Fresh, id.id(), None, |draft| {
            draft.set(id, Body::LENGTH, 7)
        })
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
            let offer =
                |length: i64, cost: Disclosed<i64>| format!("{length}:{cost:?}").into_bytes();
            let direct = offer(body.length, body.cost);
            let confined =
                pin.ask_once::<Offer>(Reading::for_rows(b"quote", &[id.id()]), |reads, _| {
                    let body = reads.view(id)?;
                    assert_eq!(reads.part::<Model>().field(id, Body::COST)?, allowed);
                    Ok(offer(body.length, body.cost))
                })?;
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
