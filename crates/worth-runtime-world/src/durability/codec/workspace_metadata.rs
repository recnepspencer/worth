//! Bounded UTF-8 metadata for workspace movement records.
use super::fields::{Emit, Read};
use crate::durability::WorldDurableFrameDenial as Frame;
use crate::lifecycle::workspace_metadata::{group_label_is_valid, MAXIMUM_WORKSPACE_TEXT_BYTES};
use crate::lifecycle::ProductNavigationPrincipal;
use std::sync::Arc;

pub(super) fn write_group_label(out: &mut Emit<'_>, label: Option<&str>) -> Result<(), Frame> {
    match label {
        Some(label) if group_label_is_valid(label) => {
            out(&[1])?;
            write_text(out, label)
        }
        Some(_) => Err(Frame::Malformed),
        None => out(&[0]),
    }
}

pub(super) fn read_group_label(input: &mut Read<'_>) -> Result<Option<Arc<str>>, Frame> {
    match input.fixed::<1>()? {
        [0] => Ok(None),
        [1] => {
            let label = read_text(input)?;
            if !group_label_is_valid(label) {
                return Err(Frame::Malformed);
            }
            Ok(Some(Arc::from(label)))
        }
        _ => Err(Frame::Malformed),
    }
}

pub(super) fn write_principal(
    out: &mut Emit<'_>,
    principal: Option<&ProductNavigationPrincipal>,
) -> Result<(), Frame> {
    let Some(principal) = principal else {
        return out(&[0]);
    };
    out(&[1])?;
    write_text(out, principal.issuer())?;
    write_text(out, principal.subject())
}

pub(super) fn read_principal(
    input: &mut Read<'_>,
) -> Result<Option<ProductNavigationPrincipal>, Frame> {
    match input.fixed::<1>()? {
        [0] => Ok(None),
        [1] => ProductNavigationPrincipal::new(
            read_text(input)?.to_owned(),
            read_text(input)?.to_owned(),
        )
        .map(Some)
        .ok_or(Frame::Malformed),
        _ => Err(Frame::Malformed),
    }
}

fn write_text(out: &mut Emit<'_>, text: &str) -> Result<(), Frame> {
    out(&(text.len() as u16).to_le_bytes())?;
    out(text.as_bytes())
}

fn read_text<'a>(input: &mut Read<'a>) -> Result<&'a str, Frame> {
    let length = usize::from(u16::from_le_bytes(input.fixed()?));
    if length > MAXIMUM_WORKSPACE_TEXT_BYTES {
        return Err(Frame::SizeLimit);
    }
    std::str::from_utf8(input.take(length)?).map_err(|_| Frame::Malformed)
}
