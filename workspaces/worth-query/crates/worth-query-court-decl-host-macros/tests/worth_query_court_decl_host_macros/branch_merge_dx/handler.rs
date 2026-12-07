//! One handler per edit of the stockroom.
mod graph_relations;
use graph_relations::GraphDecision;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationEntityKey,
    WorthQueryInvariantMutationTarget as Target, WorthQueryInvariantRelation,
    WorthQueryOperationBodyDenial as Denial,
};

use super::schema::*;
use worth_query_decl::facade::application_schema::ApplicationEncodedScalarValue;

type Reader<'a, 'b, 'c> = DecisionReader<'a, 'b, 'c, StockSchema, EditStockBinding>;
type Writer<'a> = CandidateWriter<'a, StockSchema, EditStockBinding>;
type Failure = HandlerFailure<Denial>;

/// The item and label an edit acts on, and what the item has on hand.
pub struct Decision {
    item: Option<Target<StockSchema, Item>>,
    label: Option<Target<StockSchema, Label>>,
    pin: Option<WorthQueryInvariantRelation<StockSchema, Pinned, Item, Label>>,
    movement: Option<Target<StockSchema, Movement>>,
    graph: Option<GraphDecision>,
    on_hand: i64,
    balance: i64,
}

/// Titles a retitle refuses, naming them in its message.
pub const CLASSIFIED: &str = "EXEC-";

pub struct StockEditor;

impl OperationHandler<StockSchema, EditStockBinding> for StockEditor {
    fn decide(
        &self,
        input: &EditStock,
        reader: &mut Reader<'_, '_, '_>,
    ) -> Result<Decision, Failure> {
        super::obligation_court::interrupted_original::cut_before_stock_decision(input);
        match &input.edit {
            Edit::Retitle(title) if title.is_empty() => {
                return Err(HandlerFailure::domain_refusal(
                    "stockroom.title.empty",
                    "An item title must contain text.",
                ));
            }
            // A refusal whose message repeats the sensitive input.
            Edit::Retitle(title) if title.starts_with(CLASSIFIED) => {
                return Err(HandlerFailure::domain_refusal(
                    "stockroom.title.classified",
                    &format!("Secret task {title} denied"),
                ));
            }
            _ => {}
        }
        decide(input, reader).map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &EditStock,
        decision: Decision,
        writer: &mut Writer<'_>,
    ) -> Result<(), Failure> {
        build(input, &decision, writer)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn decide(
    input: &EditStock,
    reader: &mut Reader<'_, '_, '_>,
) -> Result<Decision, HandlerExecutionDenial> {
    let mut decision = Decision {
        item: None,
        label: None,
        pin: None,
        movement: None,
        graph: None,
        on_hand: 0,
        balance: 0,
    };
    if input.edit.stocked().is_some() || input.edit == Edit::StockViaWrite {
        return Ok(decision);
    }
    let item = reader.resolve_entity(ItemRow::COL.sku, input.sku.clone())?;
    if input.edit == Edit::DiscardWithoutObservation {
        decision.item = Some(reader.mutation_target(&item)?);
        return Ok(decision);
    }
    reader.entity(&item, Item::reference())?;
    reader.field(&item, ItemRow::COL.title)?;
    reader.field(&item, ItemRow::COL.shelf)?;
    reader.field(&item, ItemRow::COL.notes)?;
    decision.on_hand = reader
        .field(&item, ItemRow::COL.on_hand)?
        .unwrap_or_default();
    decision.balance = reader
        .field(&item, ItemRow::COL.balance)?
        .unwrap_or_default();
    match &input.edit {
        Edit::Unlabel(_) => {
            reader
                .relations_from(Labelled::reference(), &item)
                .map_err(HandlerExecutionDenial::new)?;
        }
        Edit::Unrestrict(_) => {
            reader
                .relations_from(Restricted::reference(), &item)
                .map_err(HandlerExecutionDenial::new)?;
        }
        Edit::Unpin(_) => {
            reader
                .relations_from(Pinned::reference(), &item)
                .map_err(HandlerExecutionDenial::new)?;
        }
        _ => {}
    }
    if let Some(label) = input.edit.label() {
        let label = reader.resolve_entity(LabelRow::COL.label_text, label.to_owned())?;
        decision.pin = match &input.edit {
            Edit::PinWeight(..) | Edit::PinTally(..) | Edit::PinCaption(..) => {
                let edge = reader
                    .relations_from(Pinned::reference(), &item)
                    .map_err(HandlerExecutionDenial::new)?
                    .into_iter()
                    .find(|edge| edge.to() == &label)
                    .expect("the edit names a pin on the item");
                match &input.edit {
                    Edit::PinWeight(..) => {
                        reader.relation_field(&edge, pin_weight())?;
                    }
                    Edit::PinTally(..) => {
                        reader.relation_field(&edge, pin_tally())?;
                    }
                    Edit::PinCaption(..) => {
                        reader.relation_field(&edge, pin_caption())?;
                    }
                    _ => unreachable!(),
                }
                Some(edge)
            }
            _ => None,
        };
        decision.label = Some(reader.mutation_target(&label)?);
    }
    match &input.edit {
        Edit::UpdateMovement(id, _)
        | Edit::DeleteMovement(id)
        | Edit::UnlinkMovement(id)
        | Edit::RelinkMovement(id) => {
            let movement = reader.resolve_entity(MovementRow::COL.movement_id, id.clone())?;
            match &input.edit {
                Edit::UpdateMovement(..) => {
                    reader.field(&movement, MovementRow::COL.quantity)?;
                }
                Edit::DeleteMovement(_) => {
                    reader.entity(&movement, Movement::reference())?;
                }
                Edit::UnlinkMovement(_) => {
                    reader
                        .relations_from(Moves::reference(), &movement)
                        .map_err(HandlerExecutionDenial::new)?;
                }
                _ => {}
            }
            decision.movement = Some(reader.mutation_target(&movement)?);
        }
        _ => {}
    }
    decision.graph = GraphDecision::read(&input.edit, &item, reader)?;
    decision.item = Some(reader.mutation_target(&item)?);
    Ok(decision)
}

fn build(
    input: &EditStock,
    decision: &Decision,
    writer: &mut Writer<'_>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if input.edit == Edit::StockViaWrite {
        let key = WorthQueryApplicationEntityKey::new(input.sku.clone()).expect("an item key");
        let item = writer.create_entity(Item::reference(), key)?;
        return writer.write_field(&item, ItemRow::COL.title, input.sku.clone());
    }
    if let Some((barcode, title, on_hand)) = input.edit.stocked() {
        let barcode = barcode.unwrap_or(&input.sku).to_owned();
        let key = WorthQueryApplicationEntityKey::new(input.sku.clone())
            .expect("the court names its items");
        let item = writer.create_entity(Item::reference(), key)?;
        writer.initialize_field(&item, ItemRow::COL.sku, input.sku.clone())?;
        writer.initialize_field(&item, ItemRow::COL.barcode, barcode)?;
        writer.initialize_field(&item, ItemRow::COL.title, title.to_owned())?;
        writer.initialize_field(&item, ItemRow::COL.shelf, String::new())?;
        writer.initialize_field(&item, ItemRow::COL.on_hand, on_hand)?;
        writer.initialize_field(&item, ItemRow::COL.balance, 0)?;
        return writer.initialize_field(&item, ItemRow::COL.notes, String::new());
    }
    let item = decision
        .item
        .as_ref()
        .expect("every other edit has an item");
    let item = writer.projected_entity(item)?;
    let label = decision
        .label
        .as_ref()
        .map(|label| writer.projected_entity(label))
        .transpose()?;
    let label = label.as_ref();
    let movement = decision
        .movement
        .as_ref()
        .map(|target| writer.projected_entity(target))
        .transpose()?;
    let movement = movement.as_ref();
    let edge = || format!("{}-{:?}-{}", input.sku, input.edit, input.by);
    match &input.edit {
        Edit::Stock { .. } | Edit::StockUnder { .. } => Ok(()),
        Edit::Receive(amount) => {
            writer.write_field(&item, ItemRow::COL.on_hand, decision.on_hand + amount)
        }
        Edit::Adjust(amount) => {
            writer.write_field(&item, ItemRow::COL.balance, decision.balance + amount)
        }
        Edit::Retitle(title) => writer.write_field(&item, ItemRow::COL.title, title.clone()),
        Edit::Reshelve(shelf) => writer.write_field(&item, ItemRow::COL.shelf, shelf.clone()),
        Edit::Note(notes) => writer.write_field(&item, ItemRow::COL.notes, notes.clone()),
        Edit::DependOn(..)
        | Edit::ChangeDependency(..)
        | Edit::RemoveDependency(..)
        | Edit::AddComponent(..)
        | Edit::RetitleComponent(..)
        | Edit::DiscardComponent(..) => {
            decision.graph.as_ref().unwrap().write(input, writer, &item)
        }
        Edit::Discard | Edit::DiscardWithoutObservation => {
            writer.delete_entity(Item::reference(), &item)
        }
        Edit::Rekey(key) => writer.write_field(&item, ItemRow::COL.sku, key.clone()),
        Edit::StockViaWrite => unreachable!("handled at creation"),
        Edit::Label(_) => writer.link(Labelled::reference(), edge(), &item, label.unwrap()),
        Edit::Unlabel(_) => writer.unlink(Labelled::reference(), &item, label.unwrap()),
        Edit::Restrict(_) => writer.link(Restricted::reference(), edge(), &item, label.unwrap()),
        Edit::Unrestrict(_) => writer.unlink(Restricted::reference(), &item, label.unwrap()),
        Edit::Pin(_, weight) => {
            let (pinned, label) = (Pinned::reference(), label.unwrap());
            let pin = writer.link_for_initialization(pinned, edge(), &item, label)?;
            let weight = ApplicationEncodedScalarValue::try_new(*weight).expect("a weight encodes");
            writer.initialize_relation_field(&pin, pin_weight(), weight)?;
            let caption =
                ApplicationEncodedScalarValue::try_new(String::new()).expect("a caption encodes");
            writer.initialize_relation_field(&pin, pin_caption(), caption)
        }
        Edit::PinWeight(_, weight) => {
            let value = ApplicationEncodedScalarValue::try_new(*weight).unwrap();
            writer.write_relation_field(decision.pin.as_ref().unwrap(), pin_weight(), value)
        }
        Edit::PinTally(_, tally) => {
            let value = ApplicationEncodedScalarValue::try_new(*tally).unwrap();
            writer.write_relation_field(decision.pin.as_ref().unwrap(), pin_tally(), value)
        }
        Edit::PinCaption(_, caption) => {
            let value = ApplicationEncodedScalarValue::try_new(caption.clone()).unwrap();
            let pin = super::relation_payload_court::edge_to_write(input, decision.pin.as_ref());
            writer.write_relation_field(&pin, pin_caption(), value)
        }
        Edit::Unpin(_) => writer.unlink(Pinned::reference(), &item, label.unwrap()),
        Edit::UpdateMovement(_, quantity) => {
            writer.write_field(movement.unwrap(), MovementRow::COL.quantity, *quantity)
        }
        Edit::DeleteMovement(_) => writer.delete_entity(Movement::reference(), movement.unwrap()),
        Edit::UnlinkMovement(_) => writer.unlink(Moves::reference(), movement.unwrap(), &item),
        Edit::RelinkMovement(_) => {
            writer.link(Moves::reference(), edge(), movement.unwrap(), &item)
        }
        Edit::SeedMovements(count) => {
            for ordinal in 0..*count {
                let id = format!("{}-{}-{ordinal}", input.sku, input.by);
                let key = WorthQueryApplicationEntityKey::new(id.clone()).expect("a movement key");
                let movement = writer.create_entity(Movement::reference(), key)?;
                writer.initialize_field(&movement, MovementRow::COL.movement_id, id.clone())?;
                writer.initialize_field(&movement, MovementRow::COL.quantity, 1)?;
                writer.link(Moves::reference(), id, &movement, &item)?;
            }
            Ok(())
        }
        Edit::Move(quantity) => {
            let id = format!("{}-{}", input.sku, input.by);
            let key = WorthQueryApplicationEntityKey::new(id.clone()).expect("a movement key");
            let movement = writer.create_entity(Movement::reference(), key)?;
            writer.initialize_field(&movement, MovementRow::COL.movement_id, id)?;
            writer.initialize_field(&movement, MovementRow::COL.quantity, *quantity)?;
            writer.link(Moves::reference(), edge(), &movement, &item)
        }
    }
}

impl Edit {
    /// The barcode, title and count a newly stocked item has.
    fn stocked(&self) -> Option<(Option<&str>, &str, i64)> {
        match self {
            Self::Stock { title, on_hand } => Some((None, title, *on_hand)),
            Self::StockUnder { barcode } => Some((Some(barcode), "", 0)),
            _ => None,
        }
    }

    fn label(&self) -> Option<&str> {
        match self {
            Self::Label(label)
            | Self::Unlabel(label)
            | Self::Restrict(label)
            | Self::Unrestrict(label)
            | Self::Pin(label, _)
            | Self::PinWeight(label, _)
            | Self::PinTally(label, _)
            | Self::PinCaption(label, _)
            | Self::Unpin(label) => Some(label),
            _ => None,
        }
    }
}
