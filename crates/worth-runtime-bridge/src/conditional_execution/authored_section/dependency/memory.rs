//! Quotes come from the concrete semantic owner's fields and portable roster.
use super::{BridgeSemanticDependencyCandidate, BridgeSemanticLocality, FundedMeaning, D};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use worth_foundational::allocation_layout::{
    arc_bytes, arc_str_bytes, copied_str_bytes, vec_bytes,
};
use worth_foundational::facade::{AuthoritativeAspectChangeKind, PortableAspectContract};

fn add(total: &mut usize, bytes: usize) -> Result<(), D> {
    *total = total.checked_add(bytes).ok_or(D::SizeLimit)?;
    Ok(())
}
fn array<T>(count: usize) -> Result<usize, D> {
    vec_bytes::<T>(count).ok_or(D::SizeLimit)
}
fn fixed() -> Result<usize, D> {
    arc_bytes::<FundedMeaning>().ok_or(D::SizeLimit)
}
pub(super) fn capture(candidate: &BridgeSemanticDependencyCandidate) -> Result<u64, D> {
    let mut total = fixed()?;
    for text in [
        candidate.source_node_identity(),
        candidate.declared_graph_role(),
        candidate.source_stage_identity().unwrap_or(""),
    ] {
        add(&mut total, text.len())?;
    }
    add(
        &mut total,
        PortableAspectContract::capture_retained_bytes(candidate.contract()).ok_or(D::SizeLimit)?,
    )?;
    let paths = candidate.projection_mask().paths();
    add(&mut total, array::<Vec<String>>(paths.len())?)?;
    for path in paths {
        add(&mut total, array::<String>(path.fields().len())?)?;
        for field in path.fields() {
            add(&mut total, copied_str_bytes(field.as_str()))?;
        }
    }
    add(&mut total, candidate.binding().owned_retained_bytes())?;
    match candidate.locality() {
        BridgeSemanticLocality::SourcePartition(role) => {
            add(&mut total, copied_str_bytes(role.as_str()))?
        }
        BridgeSemanticLocality::SourceRecord
        | BridgeSemanticLocality::ManagedSourceRecord
        | BridgeSemanticLocality::WholeLogicalGraph => {}
    }
    add(
        &mut total,
        array::<AuthoritativeAspectChangeKind>(candidate.relevant_changes().len())?,
    )?;
    total.try_into().map_err(|_| D::SizeLimit)
}

#[derive(Default)]
struct ShapeQuote {
    sequence_elements: usize,
    nonempty_sequences: usize,
    string_bytes: usize,
}
struct Count<'a>(&'a mut ShapeQuote);
impl<'de> DeserializeSeed<'de> for Count<'_> {
    type Value = ();
    fn deserialize<T: serde::Deserializer<'de>>(self, input: T) -> Result<(), T::Error> {
        input.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Count<'_> {
    type Value = ();
    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Bridge authored semantic fields")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<(), E> {
        self.0.string_bytes = self
            .0
            .string_bytes
            .checked_add(
                arc_str_bytes(text.len())
                    .ok_or_else(|| E::custom("semantic text layout overflow"))?,
            )
            .ok_or_else(|| E::custom("semantic string storage overflow"))?;
        Ok(())
    }
    fn visit_seq<T: SeqAccess<'de>>(self, mut sequence: T) -> Result<(), T::Error> {
        let mut nonempty = false;
        while sequence.next_element_seed(Count(&mut *self.0))?.is_some() {
            nonempty = true;
            self.0.sequence_elements = self
                .0
                .sequence_elements
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("semantic roster storage overflow"))?;
        }
        if nonempty {
            self.0.nonempty_sequences = self
                .0
                .nonempty_sequences
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("semantic sequence count overflow"))?;
        }
        Ok(())
    }
    fn visit_map<T: MapAccess<'de>>(self, mut map: T) -> Result<(), T::Error> {
        while map.next_key_seed(Count(&mut *self.0))?.is_some() {
            map.next_value_seed(Count(&mut *self.0))?;
        }
        Ok(())
    }
}
pub(super) fn decode(bytes: &[u8]) -> Result<u64, D> {
    let mut quote = ShapeQuote::default();
    let mut input = serde_json::Deserializer::from_slice(bytes);
    Count(&mut quote)
        .deserialize(&mut input)
        .map_err(|_| D::Malformed)?;
    input.end().map_err(|_| D::Malformed)?;
    // The actual largest schema slot bounds each sequence element. Growth and
    // the non-zero minimum capacity are separate bounds, including short Vecs.
    let largest = PortableAspectContract::decode_field_roster_storage_bytes(1)
        .ok_or(D::SizeLimit)?
        .max(std::mem::size_of::<Vec<String>>())
        .max(std::mem::size_of::<String>())
        .max(std::mem::size_of::<AuthoritativeAspectChangeKind>());
    let mut total = fixed()?;
    let slots = quote
        .sequence_elements
        .checked_mul(2)
        .and_then(|n| {
            quote
                .nonempty_sequences
                .checked_mul(8)
                .and_then(|minimum| n.checked_add(minimum))
        })
        .ok_or(D::SizeLimit)?;
    add(&mut total, slots.checked_mul(largest).ok_or(D::SizeLimit)?)?;
    add(&mut total, quote.string_bytes)?;
    total.try_into().map_err(|_| D::SizeLimit)
}

pub(super) fn retained(data: &super::Meaning) -> Result<u64, D> {
    let mut total = fixed()?;
    add(&mut total, data.contract.owned_retained_bytes())?;
    add(&mut total, data.binding.owned_retained_bytes())?;
    for text in data.stage.iter().chain([&data.node, &data.graph_role]) {
        add(&mut total, array::<u8>(text.capacity())?)?;
    }
    if let BridgeSemanticLocality::SourcePartition(role) = &data.locality {
        add(&mut total, role.owned_retained_bytes())?;
    }
    add(
        &mut total,
        array::<Vec<String>>(data.projection_paths.capacity())?,
    )?;
    for path in &data.projection_paths {
        add(&mut total, array::<String>(path.capacity())?)?;
        for field in path {
            add(&mut total, array::<u8>(field.capacity())?)?;
        }
    }
    add(
        &mut total,
        array::<AuthoritativeAspectChangeKind>(data.changes.capacity())?,
    )?;
    total.try_into().map_err(|_| D::SizeLimit)
}
