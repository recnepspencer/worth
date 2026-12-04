//! One handler per verb, reading children only through the owned reader.
use std::cell::{Cell, RefCell};

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget as Target,
    WorthQueryOperationBodyDenial as Denial,
};

use super::schema::*;

type Reader<'a, 'b, 'c> = DecisionReader<'a, 'b, 'c, SketchSchema, EditSketchBinding>;
type Writer<'a> = CandidateWriter<'a, SketchSchema, EditSketchBinding>;
type Failure = HandlerFailure<Denial>;

/// What the last decision on this thread read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Observed {
    pub present: Option<bool>,
    pub keys: Vec<String>,
    pub elements: usize,
    pub marks: usize,
    pub labels: usize,
}

type Race = Option<Box<dyn FnOnce()>>;

thread_local! {
    static OBSERVED: RefCell<Observed> = RefCell::default();
    static RACE: RefCell<Race> = const { RefCell::new(None) };
    static STAMP: Cell<u64> = const { Cell::new(1) };
}

pub fn observed() -> Observed {
    OBSERVED.with(|observed| observed.borrow().clone())
}

/// Runs `competitor` between this thread's next decision and its commit.
pub fn race_next_edit_on_this_thread(competitor: impl FnOnce() + 'static) {
    RACE.with(|race| *race.borrow_mut() = Some(Box::new(competitor)));
}

pub struct Edit {
    sketch: Target<SketchSchema, Sketch>,
    element: Option<Target<SketchSchema, Element>>,
    other: Option<Target<SketchSchema, Sketch>>,
    label: Option<Target<SketchSchema, Label>>,
    extrude: Option<Target<SketchSchema, Extrude>>,
}

pub struct SketchEditor;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

fn entity_key<E>(name: String) -> WorthQueryApplicationEntityKey<SketchSchema, E> {
    WorthQueryApplicationEntityKey::new(name).expect("court keys are valid")
}

impl OperationHandler<SketchSchema, EditSketchBinding> for SketchEditor {
    fn decide(&self, input: &EditSketch, reader: &mut Reader<'_, '_, '_>) -> Result<Edit, Failure> {
        let (edit, seen) = decide(input, reader).map_err(HandlerFailure::Execution)?;
        OBSERVED.with(|observed| *observed.borrow_mut() = seen);
        Ok(edit)
    }

    fn build_candidate(
        &self,
        input: &EditSketch,
        edit: Edit,
        writer: &mut Writer<'_>,
    ) -> Result<(), Failure> {
        if let Some(competitor) = RACE.with(|race| race.borrow_mut().take()) {
            competitor();
        }
        build(input, &edit, writer).map_err(execution)
    }
}

fn decide(
    input: &EditSketch,
    reader: &mut Reader<'_, '_, '_>,
) -> Result<(Edit, Observed), HandlerExecutionDenial> {
    let sketch = reader.resolve_entity(SketchRow::COL.sketch_id, input.sketch)?;
    let mut seen = Observed::default();
    let mut edit = Edit {
        sketch: reader.mutation_target(&sketch)?,
        element: None,
        other: None,
        label: None,
        extrude: None,
    };
    match &input.verb {
        Verb::Add { .. } | Verb::Stamp => {}
        Verb::Rename { from: key, .. }
        | Verb::Move { key, .. }
        | Verb::Annotate { key }
        | Verb::Label { key, .. }
        | Verb::Unlabel { key, .. }
        | Verb::DeleteElement { key }
        | Verb::Use { key } => {
            let element = reader
                .owned_child_by_key(ElementOf, &sketch, key)?
                .expect("the court edits a present element");
            reader.entity(&element, Element::reference())?;
            reader.field(&element, ElementRow::COL.element_key)?;
            reader.field(&element, ElementRow::COL.note)?;
            edit.element = Some(reader.mutation_target(&element)?);
            if matches!(input.verb, Verb::Move { .. } | Verb::DeleteElement { .. }) {
                reader
                    .relations_from(ElementOf::reference(), &element)
                    .map_err(HandlerExecutionDenial::new)?;
            }
            if let Verb::Unlabel { label, .. } = &input.verb {
                let label = reader
                    .owned_child_by_key(LabelOf, &element, label)?
                    .expect("the court removes a present label");
                reader.entity(&label, Label::reference())?;
                reader
                    .relations_from(LabelOf::reference(), &label)
                    .map_err(HandlerExecutionDenial::new)?;
                edit.label = Some(reader.mutation_target(&label)?);
            }
            if let Verb::Move { sketch: other, .. } = &input.verb {
                let other = reader.resolve_entity(SketchRow::COL.sketch_id, *other)?;
                edit.other = Some(reader.mutation_target(&other)?);
            }
            if matches!(input.verb, Verb::Use { .. }) {
                let extrude = reader.resolve_entity(ExtrudeRow::COL.extrude_id, 1)?;
                edit.extrude = Some(reader.mutation_target(&extrude)?);
            }
        }
        Verb::Lookup { key } => {
            let child = reader.owned_child_by_key(ElementOf, &sketch, key)?;
            seen.present = Some(child.is_some());
        }
        Verb::List => {
            let children = reader
                .owned_children(ElementOf, &sketch)
                .map_err(HandlerExecutionDenial::new)?;
            for child in children {
                let key = reader.field(&child, ElementRow::COL.element_key)?;
                seen.keys.push(key.expect("the key is required"));
            }
        }
        Verb::Census { keys } => {
            for key in keys {
                let held = reader.select_entities(ElementRow::COL.element_key, key.clone(), 64)?;
                seen.elements += held.len();
                let held = reader.select_entities(LabelRow::COL.label_key, key.clone(), 64)?;
                seen.labels += held.len();
            }
            seen.marks = reader.select_entities(MarkRow::COL.mark_key, 1, 64)?.len();
        }
        Verb::DeleteSketch => reader.entity(&sketch, Sketch::reference())?,
    }
    if matches!(
        input.verb,
        Verb::Lookup { .. } | Verb::List | Verb::Census { .. } | Verb::Stamp
    ) {
        reader.field(&sketch, SketchRow::COL.stamp)?;
    }
    Ok((edit, seen))
}

fn build(
    input: &EditSketch,
    edit: &Edit,
    writer: &mut Writer<'_>,
) -> Result<(), worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenial> {
    let sketch = writer.projected_entity(&edit.sketch)?;
    let element = edit
        .element
        .as_ref()
        .map(|target| writer.projected_entity(target))
        .transpose()?;
    match &input.verb {
        Verb::Add { keys, marked } => {
            for (ordinal, key) in keys.iter().enumerate() {
                let name = format!("{}-{key}-{ordinal}", input.sketch);
                let element = writer.create_entity_in_context(
                    &sketch,
                    Element::reference(),
                    entity_key(format!("element-{name}")),
                )?;
                writer.initialize_field(&element, ElementRow::COL.element_key, key.clone())?;
                writer.initialize_field(&element, ElementRow::COL.note, 0)?;
                let link = format!("element-of-{name}");
                writer.link(ElementOf::reference(), link, &element, &sketch)?;
                if *marked {
                    let mark = writer.create_entity_in_context(
                        &sketch,
                        Mark::reference(),
                        entity_key(format!("mark-{name}")),
                    )?;
                    writer.initialize_field(&mark, MarkRow::COL.mark_key, 1)?;
                    let link = format!("mark-of-{name}");
                    writer.link(MarkOf::reference(), link, &mark, &element)?;
                    let link = format!("pins-{name}");
                    writer.link(Pins::reference(), link, &mark, &element)?;
                }
            }
            Ok(())
        }
        Verb::Rename { to, .. } => {
            let element = element.expect("rename observed its element");
            writer.write_field(&element, ElementRow::COL.element_key, to.clone())
        }
        Verb::Move { key, sketch: to } => {
            let element = element.expect("move observed its element");
            let other = edit.other.as_ref().expect("move observed its destination");
            let other = writer.projected_entity(other)?;
            writer.unlink(ElementOf::reference(), &element, &sketch)?;
            let link = format!("element-of-{to}-{key}-moved");
            writer.link(ElementOf::reference(), link, &element, &other)
        }
        Verb::Annotate { .. } => {
            let element = element.expect("annotate observed its element");
            writer.write_field(&element, ElementRow::COL.note, next_stamp())
        }
        Verb::Label { key, label } => {
            let element = element.expect("label observed its element");
            let name = format!("{}-{key}-{label}-{}", input.sketch, next_stamp());
            let label_entity = writer.create_entity_in_context(
                &sketch,
                Label::reference(),
                entity_key(format!("label-{name}")),
            )?;
            writer.initialize_field(&label_entity, LabelRow::COL.label_key, label.clone())?;
            let link = format!("label-of-{name}");
            writer.link(LabelOf::reference(), link, &label_entity, &element)
        }
        Verb::Unlabel { .. } => {
            let element = element.expect("unlabel observed its element");
            let label = edit.label.as_ref().expect("unlabel observed its label");
            let label = writer.projected_entity(label)?;
            writer.unlink(LabelOf::reference(), &label, &element)?;
            writer.delete_entity(Label::reference(), &label)
        }
        Verb::DeleteElement { .. } => {
            let element = element.expect("the deletion observed its element");
            writer.unlink(ElementOf::reference(), &element, &sketch)?;
            writer.delete_entity(Element::reference(), &element)
        }
        Verb::Use { key } => {
            let element = element.expect("use observed its element");
            let extrude = edit.extrude.as_ref().expect("use observed the extrude");
            let extrude = writer.projected_entity(extrude)?;
            let link = format!("uses-{}-{key}", input.sketch);
            writer.link(Uses::reference(), link, &extrude, &element)
        }
        Verb::Lookup { .. } | Verb::List | Verb::Census { .. } | Verb::Stamp => {
            writer.write_field(&sketch, SketchRow::COL.stamp, next_stamp())
        }
        Verb::DeleteSketch => writer.delete_entity(Sketch::reference(), &sketch),
    }
}

fn next_stamp() -> u64 {
    STAMP.with(|stamp| {
        stamp.set(stamp.get() + 1);
        stamp.get()
    })
}
