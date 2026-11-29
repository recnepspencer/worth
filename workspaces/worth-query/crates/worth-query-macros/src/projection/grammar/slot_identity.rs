//! Durable output slots and their generated selector and marker names.
use super::{Slot, SlotIdentity};
use crate::case::pascal_case;
use crate::grammar::member_name;
use crate::identity_member::DeclaredNamespace;
use std::collections::BTreeSet;
use syn::{Ident, LitStr};

/// Inherent items every derived projection declares beside its selectors.
const GENERATED: &[&str] = &[
    "result_shape",
    "result_shape_builder",
    "project_row",
    "PROJECTS_PERSISTENT_NAMES",
];

/// An explicit `slot = ".."`, else the namespace's `slot.<name>`.
pub(super) fn identity(
    explicit: Option<LitStr>,
    namespace: Option<&DeclaredNamespace>,
    member: &Ident,
    output: &LitStr,
) -> syn::Result<SlotIdentity> {
    match (explicit, namespace) {
        (Some(identity), _) => Ok(SlotIdentity::Explicit(identity)),
        (None, Some(namespace)) => Ok(SlotIdentity::Derived(namespace.clone())),
        (None, None) => Err(syn::Error::new(
            member.span(),
            format!(
                "slot `{}` has no identity: add `namespace = NAMESPACE` to the struct \
                 or `slot = \"wire.identity\"` to this field",
                output.value()
            ),
        )),
    }
}

/// The slot marker type, named after the output in PascalCase.
pub(super) fn marker(output: &LitStr) -> syn::Result<Ident> {
    syn::parse_str::<Ident>(&pascal_case(&output.value()))
        .map(|marker| Ident::new(&marker.to_string(), output.span()))
        .map_err(|_| {
            syn::Error::new(
                output.span(),
                format!(
                    "slot `{}` cannot name its slot marker; use letters, digits and `_`",
                    output.value()
                ),
            )
        })
}

/// Output names, their markers, selectors and explicit identities are each
/// unique, and no selector takes a generated function's name.
pub(super) fn distinct(slots: &[Slot]) -> syn::Result<()> {
    let (mut outputs, mut markers, mut identities, mut selectors) = (
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
    );
    for slot in slots {
        if !outputs.insert(slot.output.value()) {
            return Err(duplicate(&slot.output, "slot"));
        }
        if !markers.insert(slot.marker.to_string()) {
            return Err(duplicate(&slot.output, "slot marker for"));
        }
        let selector = member_name(&slot.selector);
        if GENERATED.contains(&selector.as_str()) || !selectors.insert(selector.clone()) {
            return Err(syn::Error::new(
                slot.selector.span(),
                format!(
                    "selector `{selector}` is already declared for this projection; \
                     rename it with `selector = ..`"
                ),
            ));
        }
        if let SlotIdentity::Explicit(identity) = &slot.identity
            && !identities.insert(identity.value())
        {
            return Err(duplicate(identity, "slot identity"));
        }
    }
    Ok(())
}

fn duplicate(at: &LitStr, what: &str) -> syn::Error {
    syn::Error::new(at.span(), format!("duplicate {what} `{}`", at.value()))
}
