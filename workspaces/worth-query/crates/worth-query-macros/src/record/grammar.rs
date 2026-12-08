//! Record keys, columns and the checks their generated names require.
use super::DERIVE;
use crate::case::pascal_case;
use crate::grammar::{flag, member_name, option_inner, unknown_key, value, visit_keys, Once};
use std::collections::BTreeSet;
use syn::spanned::Spanned;
use syn::{DeriveInput, Field, FieldsNamed, Ident, LitStr, Type};

const STRUCT_KEYS: &[&str] = &["bindings", "aspect", "name", "fragment", "entity"];
const FIELD_KEYS: &[&str] = &[
    "column",
    "equality",
    "read_only",
    "unique",
    "optional_record",
    "secret",
    "kms_scope",
    "read_secret_ability",
];

pub(super) struct RecordDeclaration {
    pub(super) bindings: Type,
    pub(super) aspect: Ident,
    pub(super) aspect_name: LitStr,
    /// `(fragment, entity)` when column selectors are declared.
    pub(super) selections: Option<(Type, Type)>,
    pub(super) columns: Vec<Column>,
    pub(super) skipped: Vec<Ident>,
}

pub(super) struct Column {
    pub(super) member: Ident,
    pub(super) column: LitStr,
    /// The selection's value type: the field type, without `Option`.
    pub(super) stored: Type,
    pub(super) equality: bool,
    pub(super) read_only: bool,
    pub(super) unique: bool,
    pub(super) optional_record: bool,
    pub(super) secret: Option<SecretDeclaration>,
}

pub(super) struct SecretDeclaration {
    pub(super) scope: LitStr,
    pub(super) ability: Type,
}

impl RecordDeclaration {
    pub(super) fn parse(input: &DeriveInput, fields: Option<&FieldsNamed>) -> syn::Result<Self> {
        let mut bindings = Once::<Type>::new("bindings");
        let mut aspect = Once::<Ident>::new("aspect");
        let mut aspect_name = Once::<LitStr>::new("name");
        let mut fragment = Once::<Type>::new("fragment");
        let mut entity = Once::<Type>::new("entity");
        visit_keys(&input.attrs, |key, meta| match key {
            "bindings" => bindings.set(meta, value(meta)?),
            "aspect" => aspect.set(meta, value(meta)?),
            "name" => aspect_name.set(meta, value(meta)?),
            "fragment" => fragment.set(meta, value(meta)?),
            "entity" => entity.set(meta, value(meta)?),
            _ => Err(unknown_key(meta, DERIVE, STRUCT_KEYS)),
        })?;
        let selection_span = fragment.span().or(entity.span());
        let selections = match (fragment.optional(), entity.optional()) {
            (Some(fragment), Some(entity)) => Some((fragment, entity)),
            (None, None) => None,
            _ => {
                return Err(syn::Error::new(
                    selection_span.unwrap_or(input.ident.span()),
                    "`fragment` and `entity` declare the column selections together",
                ));
            }
        };
        let aspect = aspect.required(input.ident.span(), DERIVE)?;
        let aspect_name = aspect_name
            .optional()
            .unwrap_or_else(|| LitStr::new(&aspect.to_string(), aspect.span()));
        let (skipped, fields): (Vec<_>, Vec<_>) = fields
            .into_iter()
            .flat_map(|fields| &fields.named)
            .partition(|field| crate::grammar::is_phantom_data(&field.ty));
        let columns = columns(fields)?;
        if let Some(secret) = columns.iter().find(|column| column.secret.is_some())
            && selections.is_none()
        {
            return Err(syn::Error::new(
                secret.member.span(),
                "secret columns require the record's `fragment` and `entity`",
            ));
        }
        let skipped = skipped
            .into_iter()
            .map(|field| field.ident.clone().expect("named field"))
            .collect();
        Ok(Self {
            bindings: bindings.required(input.ident.span(), DERIVE)?,
            aspect,
            aspect_name,
            columns,
            selections,
            skipped,
        })
    }
}

fn columns(fields: Vec<&Field>) -> syn::Result<Vec<Column>> {
    let mut written = BTreeSet::new();
    fields
        .into_iter()
        .map(|field| {
            let column = column(field)?;
            if !written.insert(column.column.value()) {
                return Err(syn::Error::new(
                    column.column.span(),
                    format!("duplicate column `{}`", column.column.value()),
                ));
            }
            Ok(column)
        })
        .collect()
}

fn column(field: &Field) -> syn::Result<Column> {
    let member = field.ident.clone().expect("named fields carry identifiers");
    let mut column = Once::<LitStr>::new("column");
    let (mut equality, mut read_only, mut unique) = (false, false, false);
    let mut optional_record = Once::<bool>::new("optional_record");
    let mut secret = Once::<bool>::new("secret");
    let mut kms_scope = Once::<LitStr>::new("kms_scope");
    let mut read_secret_ability = Once::<Type>::new("read_secret_ability");
    visit_keys(&field.attrs, |key, meta| {
        match key {
            "column" => column.set(meta, value(meta)?)?,
            "equality" => equality = flag(meta)?,
            "read_only" => read_only = flag(meta)?,
            "unique" => unique = flag(meta)?,
            "optional_record" => optional_record.set(meta, flag(meta)?)?,
            "secret" => secret.set(meta, flag(meta)?)?,
            "kms_scope" => kms_scope.set(meta, value(meta)?)?,
            "read_secret_ability" => read_secret_ability.set(meta, value(meta)?)?,
            _ => return Err(unknown_key(meta, DERIVE, FIELD_KEYS)),
        }
        Ok(())
    })?;
    let column = column
        .optional()
        .unwrap_or_else(|| LitStr::new(&pascal_case(&member_name(&member)), member.span()));
    let optional = option_inner(&field.ty);
    if optional_record.is_set() && (optional.is_none() || equality || unique) {
        return Err(syn::Error::new(
            member.span(),
            "an optional record needs an Option field without scalar indexing",
        ));
    }
    let secret = if secret.is_set() {
        if equality || unique || optional_record.is_set() {
            return Err(syn::Error::new(
                field.span(),
                "secret columns forbid `equality`, `unique` and `optional_record`",
            ));
        }
        let scope = kms_scope.required(member.span(), DERIVE)?;
        let name = scope.value();
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains('\0') {
            return Err(syn::Error::new(
                scope.span(),
                "invalid secret key scope name",
            ));
        }
        Some(SecretDeclaration {
            scope,
            ability: read_secret_ability.required(member.span(), DERIVE)?,
        })
    } else {
        if let Some(span) = kms_scope.span().or(read_secret_ability.span()) {
            return Err(syn::Error::new(span, "secret custody requires `secret`"));
        }
        None
    };
    Ok(Column {
        optional_record: optional_record.is_set(),
        stored: option_inner(&field.ty).unwrap_or(&field.ty).clone(),
        member,
        column,
        equality,
        read_only,
        unique,
        secret,
    })
}
