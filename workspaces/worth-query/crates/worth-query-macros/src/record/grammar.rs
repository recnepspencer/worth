//! Record keys, columns and the checks their generated names require.
use super::DERIVE;
use crate::case::{pascal_case, screaming_snake_case};
use crate::grammar::{flag, member_name, option_inner, unknown_key, value, visit_keys, Once};
use quote::format_ident;
use std::collections::BTreeSet;
use syn::ext::IdentExt;
use syn::{DeriveInput, Field, FieldsNamed, Ident, LitStr, Type};

const STRUCT_KEYS: &[&str] = &[
    "bindings",
    "aspect",
    "name",
    "fragment",
    "entity",
    "columns_only",
    "legacy_aliases",
];
const FIELD_KEYS: &[&str] = &[
    "column",
    "equality",
    "read_only",
    "unique",
    "selector_const",
    "optional_record",
];

pub(super) struct RecordDeclaration {
    pub(super) bindings: Type,
    pub(super) aspect: Ident,
    pub(super) aspect_name: LitStr,
    /// `(fragment, entity)` when column selectors are declared.
    pub(super) selections: Option<(Type, Type)>,
    pub(super) columns: Vec<Column>,
    pub(super) legacy_aliases: bool,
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
    /// Explicit `selector_const = IDENT` override, if stated.
    explicit_const: Option<Ident>,
    /// Derived selection names when `fragment` and `entity` are declared.
    pub(super) selection: Option<ColumnSelection>,
}

pub(super) struct ColumnSelection {
    pub(super) alias: Ident,
    pub(super) select_fn: Ident,
    pub(super) const_name: Ident,
    /// False when the default derived constant name collides with an aspect
    /// field method name (for example an uppercase field `pub X: u64`).
    pub(super) emit_aspect_const: bool,
}

impl Column {
    fn alias_name(&self) -> syn::Result<Ident> {
        syn::parse_str::<Ident>(&self.column.value()).map_err(|_| {
            syn::Error::new(
                self.column.span(),
                format!(
                    "column `{}` is not a Rust type name, so its selection alias cannot be \
                     declared; omit `legacy_aliases` and select it with `Row::COL`",
                    self.column.value()
                ),
            )
        })
    }

    fn const_name(&self) -> syn::Result<Ident> {
        if let Some(explicit) = &self.explicit_const {
            return Ok(explicit.clone());
        }
        let raw = screaming_snake_case(&member_name(&self.member));
        syn::parse_str::<Ident>(&raw)
            .map(|ident| Ident::new(&ident.to_string(), self.member.span()))
            .map_err(|_| {
                syn::Error::new(
                    self.member.span(),
                    format!(
                        "field `{}` cannot name its selector constant `{raw}`; \
                         rename it with `selector_const = ..`",
                        member_name(&self.member)
                    ),
                )
            })
    }
}

impl RecordDeclaration {
    pub(super) fn parse(input: &DeriveInput, fields: Option<&FieldsNamed>) -> syn::Result<Self> {
        let mut bindings = Once::<Type>::new("bindings");
        let mut aspect = Once::<Ident>::new("aspect");
        let mut aspect_name = Once::<LitStr>::new("name");
        let mut fragment = Once::<Type>::new("fragment");
        let mut entity = Once::<Type>::new("entity");
        let mut columns_only = Once::<bool>::new("columns_only");
        let mut legacy_aliases = Once::<bool>::new("legacy_aliases");
        visit_keys(&input.attrs, |key, meta| match key {
            "bindings" => bindings.set(meta, value(meta)?),
            "aspect" => aspect.set(meta, value(meta)?),
            "name" => aspect_name.set(meta, value(meta)?),
            "fragment" => fragment.set(meta, value(meta)?),
            "entity" => entity.set(meta, value(meta)?),
            "columns_only" => columns_only.set(meta, flag(meta)?),
            "legacy_aliases" => legacy_aliases.set(meta, flag(meta)?),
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
        columns_only.refuse_unless(selections.is_some(), "a record without column selections")?;
        legacy_aliases.refuse_unless(selections.is_some(), "a record without column selections")?;
        legacy_aliases.refuse_unless(!columns_only.is_set(), "a `columns_only` record")?;
        legacy_aliases.refuse_unless(input.generics.params.is_empty(), "a generic record")?;
        let legacy_aliases = legacy_aliases.is_set();
        let (skipped, fields): (Vec<_>, Vec<_>) = fields
            .into_iter()
            .flat_map(|fields| &fields.named)
            .partition(|field| crate::grammar::is_phantom_data(&field.ty));
        let mut columns = columns(fields)?;
        let skipped = skipped
            .into_iter()
            .map(|field| field.ident.clone().expect("named field"))
            .collect();
        if legacy_aliases {
            assign_selections(&mut columns)?;
        } else {
            for column in &columns {
                if let Some(explicit) = &column.explicit_const {
                    return Err(syn::Error::new(
                        explicit.span(),
                        "`selector_const` requires struct-level `legacy_aliases`",
                    ));
                }
            }
        }
        Ok(Self {
            bindings: bindings.required(input.ident.span(), DERIVE)?,
            aspect,
            aspect_name,
            columns,
            selections,
            legacy_aliases,
            skipped,
        })
    }
}

fn assign_selections(columns: &mut [Column]) -> syn::Result<()> {
    let member_names: BTreeSet<String> = columns.iter().map(|c| member_name(&c.member)).collect();
    let select_fns: BTreeSet<String> = columns
        .iter()
        .map(|c| format!("select_{}", c.member.unraw()))
        .collect();
    let mut const_names = BTreeSet::new();
    for column in columns.iter_mut().filter(|column| !column.optional_record) {
        let alias = column.alias_name()?;
        let select_fn = format_ident!("select_{}", column.member.unraw());
        let const_name = column.const_name()?;
        let const_str = member_name(&const_name);
        if !const_names.insert(const_str.clone()) {
            return Err(syn::Error::new(
                const_name.span(),
                format!(
                    "duplicate selector constant `{const_str}`; \
                     disambiguate with `selector_const = ..`"
                ),
            ));
        }
        if select_fns.contains(&const_str) {
            return Err(syn::Error::new(
                const_name.span(),
                format!(
                    "selector constant `{const_str}` collides with a generated `select_*` \
                     method; rename it with `selector_const = ..`"
                ),
            ));
        }
        let collides_aspect_fn = member_names.contains(&const_str);
        if collides_aspect_fn && column.explicit_const.is_some() {
            return Err(syn::Error::new(
                const_name.span(),
                format!(
                    "`selector_const = {const_str}` collides with aspect selector method \
                     `{const_str}()`"
                ),
            ));
        }
        column.selection = Some(ColumnSelection {
            alias,
            select_fn,
            const_name,
            emit_aspect_const: !collides_aspect_fn,
        });
    }
    Ok(())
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
    let mut selector_const = Once::<Ident>::new("selector_const");
    let (mut equality, mut read_only, mut unique) = (false, false, false);
    let mut optional_record = Once::<bool>::new("optional_record");
    visit_keys(&field.attrs, |key, meta| {
        match key {
            "column" => column.set(meta, value(meta)?)?,
            "selector_const" => selector_const.set(meta, value(meta)?)?,
            "equality" => equality = flag(meta)?,
            "read_only" => read_only = flag(meta)?,
            "unique" => unique = flag(meta)?,
            "optional_record" => optional_record.set(meta, flag(meta)?)?,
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
    selector_const.refuse_unless(!optional_record.is_set(), "an optional record")?;
    Ok(Column {
        optional_record: optional_record.is_set(),
        stored: option_inner(&field.ty).unwrap_or(&field.ty).clone(),
        member,
        column,
        equality,
        read_only,
        unique,
        explicit_const: selector_const.optional(),
        selection: None,
    })
}
