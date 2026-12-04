//! Registered upward trait implementations, and the static direction of their signatures.
use std::collections::BTreeMap;

use syn::{visit::Visit, Item, TypeParamBound};

use super::{
    item_index::{path_names, provided_item, resolve, Kind, Module, Scopes},
    mechanisms::forwarded_call,
};

#[derive(Clone, Debug)]
pub(super) struct Contract {
    pub owner: String,
    pub implementation: String,
    pub reason: String,
}

pub(super) type Registry = BTreeMap<String, Contract>;

pub(super) fn parse(text: &str) -> Result<Registry, String> {
    let manifest: toml::Value =
        toml::from_str(text).map_err(|e| format!("execution-contracts.toml: {e}"))?;
    let rows = manifest
        .get("contracts")
        .and_then(toml::Value::as_array)
        .ok_or("execution-contracts.toml requires contracts")?;
    let mut result = Registry::new();
    for row in rows {
        let required = |key| {
            row.get(key)
                .and_then(toml::Value::as_str)
                .filter(|field| !field.trim().is_empty())
                .ok_or_else(|| format!("execution contract requires {key}"))
        };
        let name = required("trait_path")?.to_owned();
        let owner = required("owner")?.replace('-', "_");
        let implementation = required("implementation")?.replace('-', "_");
        if owner == implementation || !name.starts_with(&format!("{owner}::")) {
            return Err(format!(
                "{name}: contract must point from its owner to a different implementing crate"
            ));
        }
        let entry = Contract {
            owner,
            implementation,
            reason: required("reason")?.to_owned(),
        };
        if result.insert(name.clone(), entry).is_some() {
            return Err(format!("{name}: duplicate execution contract"));
        }
    }
    Ok(result)
}

pub(super) struct ContractChecks<'a> {
    scopes: &'a Scopes,
    registry: &'a Registry,
    implementations: BTreeMap<String, usize>,
    registered_errors: Vec<String>,
}

impl<'a> ContractChecks<'a> {
    pub(super) fn new(scopes: &'a Scopes, registry: &'a Registry) -> Self {
        Self {
            scopes,
            registry,
            implementations: BTreeMap::new(),
            registered_errors: Vec::new(),
        }
    }

    pub(super) fn inspect(
        &mut self,
        items: &[Item],
        module: &Module,
        unregistered: &mut Vec<String>,
    ) {
        for item in items {
            match item {
                Item::Mod(item) => {
                    if let Some((_, children)) = &item.content {
                        let mut child = module.clone();
                        child.push(item.ident.to_string());
                        self.inspect(children, &child, unregistered);
                    }
                }
                Item::Trait(item) => self.check_signature(item, module),
                Item::Impl(item) => self.check_implementation(item, module, unregistered),
                _ => {}
            }
        }
    }

    fn check_signature(&mut self, item: &syn::ItemTrait, module: &Module) {
        let name = format!("{}::{}", module.join("::"), item.ident);
        let Some(contract) = self.registry.get(&name) else {
            return;
        };
        let mut signature = ContractSignature {
            scopes: self.scopes,
            module,
            implementation: &contract.implementation,
            violations: Vec::new(),
        };
        signature.visit_item_trait(item);
        if item.ident.to_string().ends_with("InternalPort") {
            signature
                .violations
                .push("internal ports cannot be contracts".into());
        }
        self.registered_errors.extend(
            signature
                .violations
                .into_iter()
                .map(|detail| format!("{name}: {detail} ({})", contract.reason)),
        );
    }

    fn check_implementation(
        &mut self,
        item: &syn::ItemImpl,
        module: &Module,
        unregistered: &mut Vec<String>,
    ) {
        let Some((_, path, _)) = &item.trait_ else {
            return;
        };
        let Some(provided) = resolve(self.scopes, module, &path_names(path)) else {
            return;
        };
        if provided.module.is_empty()
            || provided.module[0] == module[0]
            || provided_item(self.scopes, &provided).is_none_or(|item| item.kind != Kind::Trait)
        {
            return;
        }
        let name = provided.qualified();
        let Some(contract) = self
            .registry
            .get(&name)
            .filter(|entry| entry.owner == provided.module[0] && entry.implementation == module[0])
        else {
            unregistered.push(format!(
                "{} implements {name} across the crate boundary",
                module.join("::")
            ));
            return;
        };
        *self.implementations.entry(name.clone()).or_default() += 1;
        let mut methods = item
            .items
            .iter()
            .filter_map(|item| match item {
                syn::ImplItem::Fn(method) => Some(method),
                _ => None,
            })
            .peekable();
        if methods.peek().is_some()
            && methods.all(|method| {
                forwarded_call(&method.block, &method.sig.ident.to_string()).is_some()
            })
        {
            self.registered_errors.push(format!(
                "{name} is implemented as a forwarding contract ({})",
                contract.reason
            ));
        }
    }

    pub(super) fn verify(self) -> Result<(), String> {
        let mut errors = self.registered_errors;
        for name in self.registry.keys() {
            let count = self.implementations.get(name).copied().unwrap_or(0);
            if count != 1 {
                errors.push(format!("registered execution contract {name} has {count} implementations; expected one"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }
}

struct ContractSignature<'a> {
    scopes: &'a Scopes,
    module: &'a Module,
    implementation: &'a str,
    violations: Vec<String>,
}

impl<'ast> Visit<'ast> for ContractSignature<'_> {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let names = path_names(path);
        if names
            .last()
            .is_some_and(|name| name == "Any" || name.ends_with("InternalPort"))
        {
            self.violations.push(format!(
                "erased or internal signature type {}",
                names.join("::")
            ));
        }
        if names
            .first()
            .is_some_and(|crate_name| crate_name == self.implementation)
            || resolve(self.scopes, self.module, &names).is_some_and(|item| {
                item.module
                    .first()
                    .is_some_and(|owner| owner == self.implementation)
            })
        {
            self.violations.push(format!(
                "signature names the implementing crate through {}",
                names.join("::")
            ));
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_type_trait_object(&mut self, ty: &'ast syn::TypeTraitObject) {
        if ty
            .bounds
            .iter()
            .any(|bound| matches!(bound, TypeParamBound::Trait(_)))
        {
            self.violations
                .push("contract contains a trait-object type".into());
        }
        syn::visit::visit_type_trait_object(self, ty);
    }

    fn visit_block(&mut self, _block: &'ast syn::Block) {
        // Default method bodies are not part of the contract signature.
    }
}
