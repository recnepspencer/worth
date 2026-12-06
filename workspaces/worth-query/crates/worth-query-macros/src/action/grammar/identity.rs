//! Explicit operation names and legacy role identities preserve wire meaning.
use crate::grammar::{value, wire_name, Once};
use quote::format_ident;
use std::collections::BTreeMap;
use syn::ext::IdentExt;
use syn::{meta::ParseNestedMeta, Ident, LitStr};

pub(in crate::action) struct ActionIdentities {
    pub(in crate::action) rename: Option<LitStr>,
    pub(in crate::action) legacy: BTreeMap<String, LitStr>,
}

pub(super) fn companion_name(intent: &Ident, explicit: Option<Ident>, suffix: &str) -> Ident {
    explicit.unwrap_or_else(|| format_ident!("{}{suffix}", intent.unraw()))
}

pub(super) fn require_distinct_names(intent: &Ident, names: &[&Ident]) -> syn::Result<()> {
    let mut seen = std::collections::BTreeSet::from([intent.unraw()]);
    for name in names {
        if !seen.insert(name.unraw()) {
            return Err(syn::Error::new(
                name.span(),
                format!("action companion name `{name}` is already used by this declaration"),
            ));
        }
    }
    Ok(())
}

pub(super) struct ActionIdentityKeys {
    rename: Once<LitStr>,
    legacy: Once<BTreeMap<String, LitStr>>,
}

impl ActionIdentityKeys {
    pub(super) fn new() -> Self {
        Self {
            rename: Once::new("rename"),
            legacy: Once::new("legacy_ids"),
        }
    }

    pub(super) fn rename(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        let name: LitStr = value(meta)?;
        let key = meta.path.get_ident().expect("rename key");
        self.rename
            .set(meta, wire_name(Some(name), key, "operation")?)
    }

    pub(super) fn legacy_ids(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        let mut legacy = BTreeMap::new();
        meta.parse_nested_meta(|entry| {
            let key: &Ident = entry
                .path
                .get_ident()
                .ok_or_else(|| entry.error("expected an action identity role"))?;
            let role = key.to_string();
            if !matches!(
                role.as_str(),
                "input" | "binding" | "handler" | "body" | "completion"
            ) {
                return Err(entry.error("expected input, binding, handler, body or completion"));
            }
            let identity = wire_name(Some(value(&entry)?), key, "legacy action identity")?;
            if legacy.insert(role, identity).is_some() {
                return Err(entry.error("duplicate legacy action identity role"));
            }
            Ok(())
        })?;
        self.legacy.set(meta, legacy)
    }

    pub(super) fn finish(self) -> ActionIdentities {
        ActionIdentities {
            rename: self.rename.optional(),
            legacy: self.legacy.optional().unwrap_or_default(),
        }
    }
}
