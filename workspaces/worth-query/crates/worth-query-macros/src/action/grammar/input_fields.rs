//! Typed input members follow the action struct's serialized field names.
use crate::action::serde_names::{container_rename_rule, field_wire_name};
use crate::grammar::{is_phantom_data, option_inner};
use std::collections::BTreeSet;
use syn::{Attribute, FieldsNamed, Ident, LitStr, Type, Visibility};

pub(in crate::action) struct InputField {
    pub(in crate::action) vis: Visibility,
    pub(in crate::action) member: Ident,
    pub(in crate::action) wire_name: LitStr,
    /// The scalar value type (`T` for both `T` and `Option<T>`).
    pub(in crate::action) value_ty: Type,
    pub(in crate::action) optional: bool,
}

pub(super) fn parse(
    attrs: &[Attribute],
    fields: Option<&FieldsNamed>,
) -> syn::Result<Vec<InputField>> {
    let rename_rule = container_rename_rule(attrs)?;
    let mut input_fields = Vec::new();
    let mut seen_wires = BTreeSet::new();
    for field in fields.into_iter().flat_map(|fields| &fields.named) {
        if is_phantom_data(&field.ty) {
            continue;
        }
        let Some(wire_name) = field_wire_name(field, rename_rule)? else {
            continue;
        };
        if !seen_wires.insert(wire_name.value()) {
            return Err(syn::Error::new(
                wire_name.span(),
                format!(
                    "duplicate serialized input member name `{}`",
                    wire_name.value()
                ),
            ));
        }
        let Some(member) = field.ident.clone() else {
            continue;
        };
        let (optional, value_ty) = match option_inner(&field.ty) {
            Some(inner) => (true, inner.clone()),
            None => (false, field.ty.clone()),
        };
        input_fields.push(InputField {
            vis: field.vis.clone(),
            member,
            wire_name,
            value_ty,
            optional,
        });
    }
    Ok(input_fields)
}
