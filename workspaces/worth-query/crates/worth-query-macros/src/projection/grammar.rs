//! Projection keys, slots and the uniqueness their generated names require.
use super::DERIVE;
use crate::grammar::field_selector::FieldSelector;
use crate::grammar::{
    flag, member_name, option_inner, peeled, type_list, unknown_key, value, vec_inner, visit_keys,
    Once,
};
use crate::identity_member::{parse_member, DeclaredNamespace, RawMember};
use proc_macro2::TokenStream;
use syn::{DeriveInput, Field, FieldsNamed, Ident, LitStr, Path, Type};

mod slot_identity;
use slot_identity::{distinct, identity, marker};

const STRUCT_KEYS: &[&str] = &["schema", "root", "namespace", "member"];
const FIELD_KEYS: &[&str] = &[
    "field",
    "relation_field",
    "column",
    "optional_aspect",
    "relation",
    "reverse_from",
    "nested",
    "one_of",
    "cases",
    "name",
    "group_name",
    "slot",
    "selector",
];
pub(super) struct ProjectionDeclaration {
    pub(super) schema: Type,
    pub(super) root: Type,
    pub(super) namespace: Option<DeclaredNamespace>,
    pub(super) slots: Vec<Slot>,
    /// Fields that project the row's own persistent name.
    pub(super) names: Vec<NameSlot>,
    pub(super) skipped: Vec<Ident>,
}

/// A field projecting the persistent name the row's root entity carries. It
/// is not a declared result slot, so it has no selector, marker or identity.
pub(super) struct NameSlot {
    pub(super) member: Ident,
    /// The field's declared type, which the projected name must match.
    pub(super) value: Type,
    /// `Option<..>`: an entity carrying no name projects `None`.
    pub(super) optional: bool,
    /// `group_name`: the name of the group, of the field's group kind, the
    /// row's own name belongs to.
    pub(super) group: bool,
}

enum Member {
    Slot(Slot),
    Name(NameSlot),
}

pub(super) struct Slot {
    pub(super) member: Ident,
    /// The query-generic selector function: the field name unless overridden.
    pub(super) selector: Ident,
    /// The output name the query result carries.
    pub(super) output: LitStr,
    /// The slot marker type, named after the output.
    pub(super) marker: Ident,
    pub(super) identity: SlotIdentity,
    /// The row field's declared type, which the projected value must match.
    pub(super) value: Type,
    pub(super) kind: SlotKind,
}

pub(super) enum SlotKind {
    /// A root-entity field read through its record field selection.
    Field {
        selection: Type,
        column: TokenStream,
        optional: bool,
        optional_aspect: bool,
        relation_payload: bool,
    },
    /// A traversed relation whose related rows project into a derived child.
    Relation(Traversal),
    /// The active case of an exclusive group of the root entity.
    OneOf(OneOfSlot),
}

pub(super) struct OneOfSlot {
    pub(super) group: Type,
    pub(super) optional: bool,
    pub(super) cases: Option<Vec<Type>>,
}

pub(super) struct Traversal {
    pub(super) relation: Type,
    /// The declaring entity of a relation traversed in reverse, toward the root.
    pub(super) reverse_from: Option<Type>,
    /// The structured value binding that identifies the nested result shape.
    pub(super) nested: Type,
    /// The derived projection each related row reads into.
    pub(super) child: Type,
    pub(super) cardinality: Cardinality,
}

/// The related-row count the field type admits: `T`, `Option<T>` or `Vec<T>`.
#[derive(Clone, Copy)]
pub(super) enum Cardinality {
    One,
    Optional,
    Many,
}

pub(super) enum SlotIdentity {
    Derived(DeclaredNamespace),
    Explicit(LitStr),
}

impl ProjectionDeclaration {
    pub(super) fn parse(input: &DeriveInput, fields: &FieldsNamed) -> syn::Result<Self> {
        let mut schema = Once::<Type>::new("schema");
        let mut root = Once::<Type>::new("root");
        let mut namespace = Once::<Path>::new("namespace");
        let mut member_key = Once::<RawMember>::new("member");
        visit_keys(&input.attrs, |key, meta| match key {
            "schema" => schema.set(meta, value(meta)?),
            "root" => root.set(meta, value(meta)?),
            "namespace" => namespace.set(meta, value(meta)?),
            "member" => member_key.set(meta, parse_member(meta)?),
            _ => Err(unknown_key(meta, DERIVE, STRUCT_KEYS)),
        })?;
        member_key.refuse_unless(namespace.is_set(), "a row without `namespace = NAMESPACE`")?;
        let namespace = namespace
            .optional()
            .map(|path| DeclaredNamespace::new(path, member_key.optional(), &input.ident))
            .transpose()?;
        if fields.named.is_empty() {
            return Err(syn::Error::new(
                input.ident.span(),
                "a projection needs at least one field",
            ));
        }
        let (mut slots, mut names) = (Vec::new(), Vec::new());
        let mut skipped = Vec::new();
        for field in &fields.named {
            if crate::grammar::is_phantom_data(&field.ty) {
                skipped.extend(field.ident.clone());
                continue;
            }
            match member(field, namespace.as_ref())? {
                Member::Slot(slot) => slots.push(slot),
                Member::Name(name) => names.push(name),
            }
        }
        distinct(&slots)?;
        Ok(Self {
            schema: schema.required(input.ident.span(), DERIVE)?,
            root: root.required(input.ident.span(), DERIVE)?,
            namespace,
            slots,
            names,
            skipped,
        })
    }
}

/// The keys that choose what a slot reads: a field or a traversed relation.
struct KindKeys {
    selection: Once<FieldSelector>,
    relation_payload: Once<FieldSelector>,
    column: Once<LitStr>,
    relation: Once<Type>,
    reverse_from: Once<Type>,
    nested: Once<Type>,
    optional_aspect: Once<bool>,
    one_of: Once<Type>,
    cases: Once<Vec<Type>>,
}

impl KindKeys {
    /// Only `one_of`, when the slot reads one, may choose what it reads.
    fn refuse_other_sources(&self, role: &str) -> syn::Result<()> {
        self.selection.refuse_unless(false, role)?;
        self.relation_payload.refuse_unless(false, role)?;
        self.column.refuse_unless(false, role)?;
        self.relation.refuse_unless(false, role)?;
        self.reverse_from.refuse_unless(false, role)?;
        self.nested.refuse_unless(false, role)?;
        self.optional_aspect.refuse_unless(false, role)
    }
}

/// A bare `name` key projects the row's persistent name; `name = ".."` names
/// a slot's output.
fn member(field: &Field, namespace: Option<&DeclaredNamespace>) -> syn::Result<Member> {
    let member = field.ident.clone().expect("named fields carry identifiers");
    let mut named = Once::<bool>::new("name");
    let mut grouped = Once::<bool>::new("group_name");
    let mut kind = KindKeys {
        selection: Once::new("field"),
        relation_payload: Once::new("relation_field"),
        column: Once::new("column"),
        relation: Once::new("relation"),
        reverse_from: Once::new("reverse_from"),
        nested: Once::new("nested"),
        optional_aspect: Once::new("optional_aspect"),
        one_of: Once::new("one_of"),
        cases: Once::new("cases"),
    };
    let mut output = Once::<LitStr>::new("name");
    let mut explicit = Once::<LitStr>::new("slot");
    let mut selector = Once::<Ident>::new("selector");
    visit_keys(&field.attrs, |key, meta| match key {
        "field" => kind.selection.set(meta, value(meta)?),
        "relation_field" => kind.relation_payload.set(meta, value(meta)?),
        "column" => kind.column.set(meta, value(meta)?),
        "optional_aspect" => kind.optional_aspect.set(meta, flag(meta)?),
        "relation" => kind.relation.set(meta, value(meta)?),
        "reverse_from" => kind.reverse_from.set(meta, value(meta)?),
        "nested" => kind.nested.set(meta, value(meta)?),
        "one_of" => kind.one_of.set(meta, value(meta)?),
        "cases" => kind.cases.set(meta, type_list(meta)?),
        "name" if meta.input.peek(syn::Token![=]) => output.set(meta, value(meta)?),
        "name" => named.set(meta, flag(meta)?),
        "group_name" => grouped.set(meta, flag(meta)?),
        "slot" => explicit.set(meta, value(meta)?),
        "selector" => selector.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, FIELD_KEYS)),
    })?;
    if let (Some(span), true) = (grouped.span(), named.is_set()) {
        return Err(syn::Error::new(
            span,
            "a field projects either the row's `name` or its `group_name`, not both",
        ));
    }
    let group = grouped.is_set();
    if named.is_set() || group {
        let role = "a name slot, which projects the row's own persistent name";
        kind.refuse_other_sources(role)?;
        kind.one_of.refuse_unless(false, role)?;
        kind.cases.refuse_unless(false, role)?;
        output.refuse_unless(false, role)?;
        explicit.refuse_unless(false, role)?;
        selector.refuse_unless(false, role)?;
        return Ok(Member::Name(NameSlot {
            optional: option_inner(&field.ty).is_some(),
            value: field.ty.clone(),
            member,
            group,
        }));
    }
    let kind = slot_kind(kind, &member, &field.ty)?;
    let output = output
        .optional()
        .unwrap_or_else(|| LitStr::new(&member_name(&member), member.span()));
    let identity = identity(explicit.optional(), namespace, &member, &output)?;
    Ok(Member::Slot(Slot {
        selector: selector.optional().unwrap_or_else(|| member.clone()),
        value: field.ty.clone(),
        marker: marker(&output)?,
        member,
        output,
        identity,
        kind,
    }))
}

/// Exactly one of `field`, `relation` and `one_of`, with only the keys that one uses.
fn slot_kind(keys: KindKeys, member: &Ident, ty: &Type) -> syn::Result<SlotKind> {
    if keys.one_of.is_set() {
        keys.refuse_other_sources("a one-of slot")?;
    } else {
        keys.cases
            .refuse_unless(false, "a slot without `one_of = Group`")?;
    }
    if let Some(one_of) = super::one_of::parse(keys.one_of, keys.cases, ty)? {
        return Ok(SlotKind::OneOf(one_of));
    }
    let KindKeys {
        selection,
        relation_payload,
        column,
        relation,
        reverse_from,
        nested,
        optional_aspect,
        one_of: _,
        cases: _,
    } = keys;
    if let (Some(span), true) = (relation.span(), selection.is_set()) {
        return Err(syn::Error::new(
            span,
            "a slot projects either a `field` or a `relation`, not both",
        ));
    }
    if let Some(span) = relation.span() {
        relation_payload.refuse_unless(false, "a relation traversal slot")?;
        column.refuse_unless(false, "a relation slot")?;
        optional_aspect.refuse_unless(false, "a relation slot")?;
        let nested = nested.optional().ok_or_else(|| {
            syn::Error::new(
                span,
                "a relation slot names the binding of its nested result shape: \
                 add `nested = Binding`",
            )
        })?;
        let relation = relation.optional().expect("the relation key was written");
        return Ok(SlotKind::Relation(traversal(
            relation,
            reverse_from.optional(),
            nested,
            ty,
        )));
    }
    reverse_from.refuse_unless(false, "a field slot")?;
    nested.refuse_unless(false, "a field slot")?;
    let is_payload = relation_payload.is_set();
    selection.refuse_unless(!is_payload, "a relation payload slot")?;
    if let Some(span) = relation_payload.span() {
        optional_aspect.refuse_unless(false, "a relation payload slot")?;
        if option_inner(ty).is_some() {
            return Err(syn::Error::new(
                span,
                "relation payload slots require a present value",
            ));
        }
    }
    let selection = relation_payload
        .optional()
        .or_else(|| selection.optional())
        .ok_or_else(|| {
            syn::Error::new(
                member.span(),
                "missing `#[worth_query(field = Selection)]`: name the record field selection \
             this slot projects, or `relation = Relation` for a traversed relation",
            )
        })?;
    let (selection, column) = selection.resolve(column.optional(), member.span())?;
    optional_aspect.refuse_unless(option_inner(ty).is_some(), "a field without an Option type")?;
    Ok(SlotKind::Field {
        relation_payload: is_payload,
        optional_aspect: optional_aspect.is_set(),
        optional: option_inner(ty).is_some(),
        selection,
        column,
    })
}

/// `Vec<T>` traverses many related rows, `Option<T>` at most one, else one.
fn traversal(relation: Type, reverse_from: Option<Type>, nested: Type, ty: &Type) -> Traversal {
    let (cardinality, child) = match (vec_inner(ty), option_inner(ty)) {
        (Some(child), _) => (Cardinality::Many, child),
        (None, Some(child)) => (Cardinality::Optional, child),
        (None, None) => (Cardinality::One, ty),
    };
    Traversal {
        relation,
        reverse_from,
        nested,
        child: peeled(child).clone(),
        cardinality,
    }
}
