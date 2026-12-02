//! `#[derive(WorthQueryRecurringRule)]`: one desktop recurring rule, bound to
//! its schema, from a unit marker.
//!
//! ```text
//! #[derive(WorthQueryRecurringRule)]
//! #[worth_query(
//!     schema = Schema, identity = "daymark.recurrence.v1", operation = FireRecurrence,
//!     context = Desktop, entity = Rule, record = RuleRecord, row = RuleView,
//!     query = ReadRulesBinding, link = HubRules, hub = "hub", principal_only,
//! )]
//! pub struct Recurrence;
//! ```
//!
//! The rule record (`record`, a `WorthQueryRecord` of `entity`) declares
//! `rule_id: String`, `revision`, `due_ns`, `interval_ns`, `max_fires`,
//! `fired_count: u64`, `lifecycle: WorthQueryRecurringLifecycle` and
//! `gate: WorthQueryRecurringGate`, each selected by `Row::COL`. An optional
//! `bindings = Codecs` gives that record's binding set both typed scalars.
//! `row` is the `WorthQueryRow` result of `query` and carries the same fields
//! but `gate`; `query` reads every rule `link`ed from the hub row whose
//! `rule_id` is `hub`, scoped by `RuleRecord::COL.rule_id`.
//!
//! The marker becomes a contribution member and a conditional binding, so a
//! program installs it with `conditionals: Configuration { field: Rule }` and
//! configures it with `WorthQueryRecurringConfig::new(owner, clock)`. It
//! declares the fire `operation` with its read and write access, its write
//! markers and its authorization (`principal_only`, or `authorize(Ability, ..)`).
//! Each fire advances `fired_count` and WORTH reschedules `due_ns` and
//! `revision` on the installed interval until `max_fires`, then marks the rule
//! `Completed`. `Rule::seed_hub` and `Rule::seed_rule` create the hub and
//! initial rules from a Home's initial state; a session pumps missed
//! occurrences with `session.schedule().catch_up_until::<Rule>(now, policy)`.
//! Every installed part's identity derives from `identity`.
use crate::grammar::{flag, type_list, unit_struct, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::{Span, TokenStream};
use syn::{DeriveInput, Ident, LitStr, Path, Type, Visibility};

mod binding;
mod emit;

const DERIVE: &str = "WorthQueryRecurringRule";
const KEYS: &[&str] = &[
    "schema",
    "identity",
    "operation",
    "context",
    "entity",
    "record",
    "row",
    "query",
    "link",
    "hub",
    "principal_only",
    "authorize",
    "bindings",
];

/// How the fire operation is authorized: by its mapped principal alone or by
/// the installed abilities the principal holds.
pub(crate) enum FireAuthorization {
    PrincipalOnly,
    Abilities(Vec<Type>),
}

pub(crate) struct RecurringRule {
    pub(crate) rule: Ident,
    pub(crate) visibility: Visibility,
    pub(crate) schema: Type,
    pub(crate) identity: LitStr,
    pub(crate) operation: Ident,
    pub(crate) context: Type,
    pub(crate) entity: Type,
    pub(crate) record: Path,
    pub(crate) row: Type,
    pub(crate) query: Type,
    pub(crate) link: Type,
    pub(crate) hub: LitStr,
    pub(crate) authorization: FireAuthorization,
    pub(crate) bindings: Option<Type>,
}

impl RecurringRule {
    /// One stable installed identity: `<identity>.<part>`.
    pub(crate) fn part(&self, part: &str) -> LitStr {
        LitStr::new(
            &format!("{}.{part}", self.identity.value()),
            self.identity.span(),
        )
    }

    /// The selector of one rule-record column, `Record::COL.field`.
    pub(crate) fn column(&self, field: &str) -> TokenStream {
        let (record, field) = (&self.record, Ident::new(field, Span::call_site()));
        quote::quote!(#record::COL.#field)
    }

    /// The nominal key the record derive generated for one column, which an
    /// operation's write marker names.
    pub(crate) fn column_key(&self, field: &str) -> syn::Result<Path> {
        let mut key = self.record.clone();
        let last = key
            .segments
            .last_mut()
            .ok_or_else(|| syn::Error::new_spanned(&self.record, "expected a record type"))?;
        if !last.arguments.is_empty() {
            return Err(syn::Error::new_spanned(
                &self.record,
                "a recurring rule's record is not generic",
            ));
        }
        let field = Ident::new(field, Span::call_site());
        last.ident = crate::grammar::field_selector::column_key(&last.ident, &field);
        Ok(key)
    }
}

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let rule = parse(input)?;
    let declaration = emit::schema_items(&rule)?;
    let invoker = binding::invoker(&rule);
    let conditional = binding::conditional(&rule);
    Ok(quote::quote! {
        #declaration
        #invoker
        #conditional
    })
}

fn parse(input: &DeriveInput) -> syn::Result<RecurringRule> {
    unit_struct(input, DERIVE)?;
    let header = Header::new(input);
    if !header.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            header.generics,
            "a recurring rule marker is not generic",
        ));
    }
    let mut schema = Once::<Type>::new("schema");
    let mut identity = Once::<LitStr>::new("identity");
    let mut operation = Once::<Ident>::new("operation");
    let mut context = Once::<Type>::new("context");
    let mut entity = Once::<Type>::new("entity");
    let mut record = Once::<Path>::new("record");
    let mut row = Once::<Type>::new("row");
    let mut query = Once::<Type>::new("query");
    let mut link = Once::<Type>::new("link");
    let mut hub = Once::<LitStr>::new("hub");
    let mut principal_only = Once::<bool>::new("principal_only");
    let mut abilities = Once::<Vec<Type>>::new("authorize");
    let mut bindings = Once::<Type>::new("bindings");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "identity" => identity.set(meta, value(meta)?),
        "operation" => operation.set(meta, value(meta)?),
        "context" => context.set(meta, value(meta)?),
        "entity" => entity.set(meta, value(meta)?),
        "record" => record.set(meta, value(meta)?),
        "row" => row.set(meta, value(meta)?),
        "query" => query.set(meta, value(meta)?),
        "link" => link.set(meta, value(meta)?),
        "hub" => hub.set(meta, value(meta)?),
        "principal_only" => principal_only.set(meta, flag(meta)?),
        "authorize" => {
            let list = type_list(meta)?;
            if list.is_empty() {
                return Err(meta.error("authorize requires at least one ability type"));
            }
            abilities.set(meta, list)
        }
        "bindings" => bindings.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let missing = header.ident.span();
    let authorization = match (principal_only.span(), abilities.optional()) {
        (Some(span), Some(_)) => {
            return Err(syn::Error::new(
                span,
                "authorize the fire operation once, with `principal_only` or `authorize(..)`",
            ));
        }
        (Some(_), None) => FireAuthorization::PrincipalOnly,
        (None, Some(list)) => FireAuthorization::Abilities(list),
        (None, None) => {
            return Err(syn::Error::new(
                missing,
                "a recurring rule authorizes its fire operation with `principal_only` or \
                 `authorize(Ability, ..)`",
            ));
        }
    };
    let identity = identity.required(missing, DERIVE)?;
    let hub = hub.required(missing, DERIVE)?;
    for (text, what) in [(&identity, "identity"), (&hub, "hub")] {
        if !worth_foundational::facade::is_valid_identifier_text(&text.value()) {
            return Err(syn::Error::new_spanned(
                text,
                format!("a recurring rule's {what} is non-empty, without whitespace or controls"),
            ));
        }
    }
    Ok(RecurringRule {
        rule: header.ident.clone(),
        visibility: header.visibility.clone(),
        schema: schema.required(missing, DERIVE)?,
        identity,
        operation: operation.required(missing, DERIVE)?,
        context: context.required(missing, DERIVE)?,
        entity: entity.required(missing, DERIVE)?,
        record: record.required(missing, DERIVE)?,
        row: row.required(missing, DERIVE)?,
        query: query.required(missing, DERIVE)?,
        link: link.required(missing, DERIVE)?,
        hub,
        authorization,
        bindings: bindings.optional(),
    })
}

#[cfg(test)]
mod tests;
