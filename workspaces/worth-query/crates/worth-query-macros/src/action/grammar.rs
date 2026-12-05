//! Action keys, capability lists and the one scope every action declares.
use super::serde_names::{container_rename_rule, field_wire_name};
use super::DERIVE;
use crate::facade_paths::{declaration, fragment, host};
use crate::grammar::{
    flag, option_inner, token_group, type_list, unknown_key, value, visit_keys, Once,
};
use crate::identity_member::{parse_member, DeclaredNamespace, RawMember};
use proc_macro2::TokenStream;
use std::collections::BTreeSet;
use syn::meta::ParseNestedMeta;
use syn::{DeriveInput, Expr, FieldsNamed, Ident, LitStr, Path, Type, Visibility};

use crate::grammar::access_writes;
mod identity;
mod scope;
pub(super) use scope::Scope;
use scope::StructScopeKeys;

/// Inline capability families `worth_query_operation!` accepts.
const CAPABILITIES: &[&str] = &[
    "reads",
    "writes",
    "creates",
    "deletes",
    "links",
    "unlinks",
    "emits",
    "expects_version",
    "expects_fact",
];
const STRUCT_KEYS: &[&str] = &[
    "schema",
    "context",
    "namespace",
    "member",
    "input",
    "operation",
    "rename",
    "legacy_ids",
    "binding",
    "delivery",
    "delivery_mode",
    "composition",
    "result",
    "decision",
    "outputs",
    "coupled_outputs",
    "require_from_query",
    "inspection_disclosure",
    "body",
    "program",
    "workflow_requirements",
    "access",
    "authorize",
    "principal_only",
    "principal_scope",
    "scope",
    "scope_value",
    "scope_const",
    "scope_column",
    "validate",
    "reads, writes, creates, deletes, links, unlinks, emits, expects_version, expects_fact",
];

pub(super) struct ActionDeclaration {
    pub(super) schema: Type,
    pub(super) context: Type,
    pub(super) namespace: DeclaredNamespace,
    pub(super) input: Ident,
    pub(super) operation: Ident,
    pub(super) identities: identity::ActionIdentities,
    pub(super) binding: Ident,
    pub(super) delivery: Option<Ident>,
    pub(super) delivery_mode: Option<Type>,
    pub(super) composition: Option<(Type, Type)>,
    pub(super) result: Type,
    pub(super) decision: Type,
    pub(super) outputs: Option<Type>,
    pub(super) coupled_outputs: Option<TokenStream>,
    pub(super) require_from_query: Option<Type>,
    /// The source disclosure binding naming the query that explains what
    /// this action wrote, forwarded as `inspection_disclosure`.
    pub(super) inspection_disclosure: Option<Type>,
    /// The input validator, forwarded as the input binding's `validate:`.
    pub(super) validate: Option<Path>,
    pub(super) body: bool,
    pub(super) program: bool,
    /// The requirements a workflow's authority must meet before this action
    /// runs, forwarded as `workflow_authority required, workflow_requirements`.
    pub(super) workflow_requirements: Option<Expr>,
    pub(super) access: Option<TokenStream>,
    pub(super) abilities: Vec<Type>,
    pub(super) principal_only: bool,
    pub(super) capabilities: Vec<(Ident, Vec<Type>)>,
    pub(super) scope: Scope,
    /// Named fields of the input struct, each receiving a typed `<field>_input()`.
    pub(super) input_fields: Vec<InputField>,
}

pub(super) struct InputField {
    pub(super) vis: Visibility,
    pub(super) member: Ident,
    pub(super) wire_name: LitStr,
    /// The scalar value type (`T` for both `T` and `Option<T>`).
    pub(super) value_ty: Type,
    pub(super) optional: bool,
}

/// Every struct-level key, each written at most once.
struct Keys {
    schema: Once<Type>,
    context: Once<Type>,
    namespace: Once<Path>,
    member: Once<RawMember>,
    input: Once<Ident>,
    operation: Once<Ident>,
    identities: identity::ActionIdentityKeys,
    binding: Once<Ident>,
    delivery: Once<Ident>,
    delivery_mode: Once<Type>,
    composition: Once<(Type, Type)>,
    result: Once<Type>,
    decision: Once<Type>,
    outputs: Once<Type>,
    coupled_outputs: Once<TokenStream>,
    require_from_query: Once<Type>,
    inspection_disclosure: Once<Type>,
    access: Once<TokenStream>,
    abilities: Once<Vec<Type>>,
    principal_only: Once<bool>,
    scope: StructScopeKeys,
    validate: Once<Path>,
    workflow_requirements: Once<Expr>,
    body: bool,
    program: bool,
    capabilities: Vec<(Ident, Vec<Type>)>,
}

impl ActionDeclaration {
    pub(super) fn parse(input: &DeriveInput, fields: Option<&FieldsNamed>) -> syn::Result<Self> {
        let mut keys = Keys::new();
        visit_keys(&input.attrs, |key, meta| keys.read(key, meta))?;
        keys.delivery_mode.refuse_unless(
            keys.delivery.is_set(),
            "an action without a delivery marker",
        )?;
        keys.composition.refuse_unless(
            keys.delivery.is_set(),
            "an action without a delivery marker",
        )?;
        keys.workflow_requirements.refuse_unless(
            !keys.program,
            "an action marked `program`, which workflow requirements already imply",
        )?;
        let (access, relation_markers) =
            access_writes::lower_relation_writes(keys.access.optional())?;
        let generic = !input.generics.params.is_empty();
        let capabilities = access_writes::with_declared_writes(
            keys.capabilities,
            access.as_ref(),
            generic,
            relation_markers,
        );
        let principal_only = keys.principal_only.is_set();
        keys.principal_only.refuse_unless(
            !keys.abilities.is_set() && !access.as_ref().is_some_and(has_ability_clause),
            "an action that requires abilities",
        )?;
        if keys.abilities.is_set() && access.as_ref().is_some_and(has_ability_clause) {
            return Err(syn::Error::new(
                input.ident.span(),
                "declare authorization once with authorize(...) or requires_abilities",
            ));
        }
        let missing = input.ident.span();
        let scope = scope::scope(input, fields, keys.scope.resolve()?)?;
        let schema = keys.schema.required(missing, DERIVE)?;
        let (result, decision) = if keys.body {
            let (selection, _) = scope.selected_column();
            let (decl, host, frag) = (declaration(), host(), fragment());
            (
                keys.result.optional().unwrap_or_else(
                    || syn::parse_quote!(#decl::application_schema::UnitApplicationValueBinding),
                ),
                keys.decision.optional().unwrap_or_else(|| {
                    syn::parse_quote!(#host::primary_graph::WorthQueryOperationBodyDecision<
                        #schema, <#selection as #frag::RecordSelection>::Entity
                    >)
                }),
            )
        } else {
            (
                keys.result.required(missing, DERIVE)?,
                keys.decision.required(missing, DERIVE)?,
            )
        };
        let rename_rule = container_rename_rule(&input.attrs)?;
        let mut input_fields = Vec::new();
        let mut seen_wires = BTreeSet::new();
        if let Some(named) = fields {
            for field in &named.named {
                if crate::grammar::is_phantom_data(&field.ty) {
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
        }
        Ok(Self {
            scope,
            schema,
            context: keys.context.required(missing, DERIVE)?,
            namespace: DeclaredNamespace::new(
                keys.namespace.required(missing, DERIVE)?,
                keys.member.optional(),
                &input.ident,
            )?,
            input: keys.input.required(missing, DERIVE)?,
            operation: keys.operation.required(missing, DERIVE)?,
            identities: keys.identities.finish(),
            binding: keys.binding.required(missing, DERIVE)?,
            delivery: keys.delivery.optional(),
            delivery_mode: keys.delivery_mode.optional(),
            composition: keys.composition.optional(),
            result,
            decision,
            outputs: keys.outputs.optional(),
            coupled_outputs: keys.coupled_outputs.optional(),
            require_from_query: keys.require_from_query.optional(),
            inspection_disclosure: keys.inspection_disclosure.optional(),
            validate: keys.validate.optional(),
            body: keys.body,
            program: keys.program,
            workflow_requirements: keys.workflow_requirements.optional(),
            access,
            abilities: keys.abilities.optional().unwrap_or_default(),
            principal_only,
            capabilities,
            input_fields,
        })
    }
}

impl Keys {
    fn new() -> Self {
        Self {
            schema: Once::new("schema"),
            context: Once::new("context"),
            namespace: Once::new("namespace"),
            member: Once::new("member"),
            input: Once::new("input"),
            operation: Once::new("operation"),
            identities: identity::ActionIdentityKeys::new(),
            binding: Once::new("binding"),
            delivery: Once::new("delivery"),
            delivery_mode: Once::new("delivery_mode"),
            composition: Once::new("composition"),
            result: Once::new("result"),
            decision: Once::new("decision"),
            outputs: Once::new("outputs"),
            coupled_outputs: Once::new("coupled_outputs"),
            require_from_query: Once::new("require_from_query"),
            inspection_disclosure: Once::new("inspection_disclosure"),
            access: Once::new("access"),
            abilities: Once::new("authorize"),
            principal_only: Once::new("principal_only"),
            scope: StructScopeKeys::new(),
            validate: Once::new("validate"),
            workflow_requirements: Once::new("workflow_requirements"),
            body: false,
            program: false,
            capabilities: Vec::new(),
        }
    }

    fn read(&mut self, key: &str, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        match key {
            "schema" => self.schema.set(meta, value(meta)?),
            "context" => self.context.set(meta, value(meta)?),
            "namespace" => self.namespace.set(meta, value(meta)?),
            "member" => self.member.set(meta, parse_member(meta)?),
            "input" => self.input.set(meta, value(meta)?),
            "operation" => self.operation.set(meta, value(meta)?),
            "rename" => self.identities.rename(meta),
            "legacy_ids" => self.identities.legacy_ids(meta),
            "binding" => self.binding.set(meta, value(meta)?),
            "delivery" => self.delivery.set(meta, value(meta)?),
            "delivery_mode" => self.delivery_mode.set(meta, value(meta)?),
            "composition" => self.composition.set(meta, composition(meta)?),
            "result" => self.result.set(meta, value(meta)?),
            "decision" => self.decision.set(meta, value(meta)?),
            "outputs" => self.outputs.set(meta, value(meta)?),
            "coupled_outputs" => self.coupled_outputs.set(meta, token_group(meta)?),
            "require_from_query" => self.require_from_query.set(meta, value(meta)?),
            "inspection_disclosure" => self.inspection_disclosure.set(meta, value(meta)?),
            "access" => self.access.set(meta, token_group(meta)?),
            "principal_only" => self.principal_only.set(meta, flag(meta)?),
            "authorize" => {
                let abilities = type_list(meta)?;
                if abilities.is_empty() {
                    return Err(meta.error("authorize requires at least one ability type"));
                }
                self.abilities.set(meta, abilities)
            }
            "principal_scope" => self.scope.principal.set(meta, value(meta)?),
            "scope" => self.scope.selection.set(meta, value(meta)?),
            "scope_value" => self.scope.function.set(meta, value(meta)?),
            "scope_const" => self.scope.constant.set(meta, value(meta)?),
            "scope_column" => self.scope.column.set(meta, value(meta)?),
            "validate" => self.validate.set(meta, validator(meta)?),
            "body" => flag(meta).map(|body| self.body = body),
            "program" => flag(meta).map(|program| self.program = program),
            "workflow_requirements" => self.workflow_requirements.set(meta, value(meta)?),
            _ if CAPABILITIES.contains(&key) => self.capability(meta, key),
            _ => Err(unknown_key(meta, DERIVE, STRUCT_KEYS)),
        }
    }

    /// `reads(Task, ..)` and the other inline capability lists, once each.
    fn capability(&mut self, meta: &ParseNestedMeta<'_>, key: &str) -> syn::Result<()> {
        if self.capabilities.iter().any(|(kind, _)| kind == key) {
            return Err(meta.error(format!("duplicate `{key}` key")));
        }
        let kind = meta.path.get_ident().cloned().ok_or_else(|| {
            meta.error(format!("`{key}` takes a type list, such as `{key}(Task)`"))
        })?;
        self.capabilities.push((kind, type_list(meta)?));
        Ok(())
    }
}

/// `validate = path::to::check`: a function path, refused at the value otherwise.
fn validator(meta: &ParseNestedMeta<'_>) -> syn::Result<Path> {
    value::<Path>(meta).map_err(|error| {
        syn::Error::new(
            error.span(),
            "`validate` takes a function path, such as `validate = rules::check_title`",
        )
    })
}

fn has_ability_clause(access: &TokenStream) -> bool {
    access.clone().into_iter().any(
        |token| matches!(token, proc_macro2::TokenTree::Ident(key) if key == "requires_abilities"),
    )
}

fn composition(meta: &ParseNestedMeta<'_>) -> syn::Result<(Type, Type)> {
    let content;
    syn::parenthesized!(content in meta.input);
    let instance = content.parse()?;
    content.parse::<syn::Token![,]>()?;
    let feature = content.parse()?;
    if content.peek(syn::Token![,]) {
        content.parse::<syn::Token![,]>()?;
    }
    if !content.is_empty() {
        return Err(content.error("composition expects the instance type and owning feature type"));
    }
    Ok((instance, feature))
}
