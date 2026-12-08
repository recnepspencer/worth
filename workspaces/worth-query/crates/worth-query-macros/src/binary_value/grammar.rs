//! Attribute and variant and field-shape validation for `#[derive(WorthBinaryValue)]`.
use super::DERIVE;
use crate::grammar::{peeled, unknown_key, value, visit_keys_for, Once};
use crate::identifier_token::validate_identifier_token;
use quote::format_ident;
use std::collections::BTreeSet;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Ident, LitInt, LitStr, Path, Type};

const STRUCT_KEYS: &[&str] = &[
    "identity",
    "namespace",
    "version",
    "binding",
    "unit",
    "frame",
    "validate",
    "max_bytes",
    "tag_repr",
];

pub(super) struct BinaryValueDeclaration {
    pub(super) identity: LitStr,
    pub(super) binding: Ident,
    pub(super) unit: Option<LitStr>,
    pub(super) frame: Option<LitStr>,
    pub(super) validate: Option<Path>,
    pub(super) max_bytes: Option<usize>,
    pub(super) tag_repr: Option<Ident>,
    pub(super) cases: Vec<BinaryCase>,
}

pub(super) struct BinaryCase {
    pub(super) variant: Option<Ident>,
    pub(super) tag: Option<u16>,
    pub(super) fields: Fields,
}

struct StructKeys {
    identity: Once<LitStr>,
    namespace: Once<LitStr>,
    version: Once<u8>,
    binding: Once<Ident>,
    unit: Once<LitStr>,
    frame: Once<LitStr>,
    validate: Once<Path>,
    max_bytes: Once<usize>,
    tag_repr: Once<Ident>,
}

impl BinaryValueDeclaration {
    pub(super) fn parse(input: &DeriveInput) -> syn::Result<Self> {
        let mut keys = StructKeys {
            identity: Once::new("identity"),
            namespace: Once::new("namespace"),
            version: Once::new("version"),
            binding: Once::new("binding"),
            unit: Once::new("unit"),
            frame: Once::new("frame"),
            validate: Once::new("validate"),
            max_bytes: Once::new("max_bytes"),
            tag_repr: Once::new("tag_repr"),
        };
        visit_keys_for(
            &input.attrs,
            &["worth_binary", "worth_query"],
            |key, meta| keys.read(key, meta),
        )?;
        let missing = input.ident.span();
        let version = keys.version.optional();
        let identity = match (keys.identity.span(), keys.namespace.span()) {
            (Some(_), Some(dup_span)) => {
                return Err(syn::Error::new(
                    dup_span,
                    "specify either `identity = \"..\"` or `namespace = \"..\"`, not both",
                ));
            }
            (Some(_), None) => {
                let id = keys.identity.required(missing, DERIVE)?;
                validate_identifier_token(&id, "identity")?;
                if let Some(version) = version
                    && !id.value().ends_with(&format!(".v{version}"))
                {
                    return Err(syn::Error::new(
                        id.span(),
                        "version must match the .vN suffix of the binary binding identity",
                    ));
                }
                id
            }
            (None, Some(_)) => {
                let ns = keys.namespace.required(missing, DERIVE)?;
                validate_identifier_token(&ns, "namespace")?;
                LitStr::new(
                    &format!("{}.v{}", ns.value(), version.unwrap_or(1)),
                    ns.span(),
                )
            }
            (None, None) => {
                return Err(syn::Error::new(
                    missing,
                    "#[derive(WorthBinaryValue)] requires `#[worth_binary(namespace = \"..\", version = 1)]` or `#[worth_query(identity = \"..\")]`",
                ));
            }
        };
        let unit = keys.unit.optional();
        if let Some(ref u) = unit {
            validate_identifier_token(u, "unit")?;
        }
        let frame = keys.frame.optional();
        if let Some(ref f) = frame {
            validate_identifier_token(f, "frame")?;
        }
        let binding = keys
            .binding
            .optional()
            .unwrap_or_else(|| format_ident!("{}Binding", input.ident, span = input.ident.span()));
        let (tag_repr, cases) = parse_cases(input, keys.tag_repr.optional())?;
        Ok(Self {
            identity,
            binding,
            unit,
            frame,
            validate: keys.validate.optional(),
            max_bytes: keys.max_bytes.optional(),
            tag_repr,
            cases,
        })
    }

    pub(super) fn field_types(&self) -> impl Iterator<Item = &Type> {
        self.cases
            .iter()
            .flat_map(|case| case.fields.iter().map(|field| &field.ty))
    }
}

impl StructKeys {
    fn read(&mut self, key: &str, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        match key {
            "identity" => self.identity.set(meta, value(meta)?),
            "namespace" => self.namespace.set(meta, value(meta)?),
            "version" => {
                let lit: LitInt = value(meta)?;
                let parsed: u8 = lit.base10_parse().map_err(|_| {
                    syn::Error::new(
                        lit.span(),
                        "`version` must be an integer in 1..=255 for the binding identity",
                    )
                })?;
                if parsed == 0 {
                    return Err(syn::Error::new(
                        lit.span(),
                        "`version` must be at least 1 (versions are 1..=255)",
                    ));
                }
                self.version.set(meta, parsed)
            }
            "binding" => self.binding.set(meta, value(meta)?),
            "unit" => self.unit.set(meta, value(meta)?),
            "frame" => self.frame.set(meta, value(meta)?),
            "validate" => self.validate.set(meta, validator(meta)?),
            "max_bytes" => self
                .max_bytes
                .set(meta, value::<LitInt>(meta)?.base10_parse()?),
            "tag_repr" => self.tag_repr.set(meta, value(meta)?),
            _ => Err(unknown_key(meta, DERIVE, STRUCT_KEYS)),
        }
    }
}

fn parse_cases(
    input: &DeriveInput,
    tag_repr: Option<Ident>,
) -> syn::Result<(Option<Ident>, Vec<BinaryCase>)> {
    match &input.data {
        Data::Struct(data) => {
            if let Some(tag_repr) = tag_repr {
                return Err(syn::Error::new(
                    tag_repr.span(),
                    "tag_repr belongs on a binary enum",
                ));
            }
            validate_fields(&data.fields)?;
            Ok((
                None,
                vec![BinaryCase {
                    variant: None,
                    tag: None,
                    fields: data.fields.clone(),
                }],
            ))
        }
        Data::Enum(data) => {
            let repr = tag_repr.unwrap_or_else(|| format_ident!("u8"));
            let maximum = match repr.to_string().as_str() {
                "u8" => u16::from(u8::MAX),
                "u16" => u16::MAX,
                _ => return Err(syn::Error::new(repr.span(), "tag_repr must be u8 or u16")),
            };
            if data.variants.is_empty() {
                return Err(syn::Error::new(
                    input.ident.span(),
                    "WorthBinaryValue requires at least one variant",
                ));
            }
            let mut used = BTreeSet::new();
            let cases = data
                .variants
                .iter()
                .map(|variant| {
                    let mut tag = Once::<LitInt>::new("tag");
                    visit_keys_for(&variant.attrs, &["worth_binary"], |key, meta| match key {
                        "tag" => tag.set(meta, value(meta)?),
                        _ => Err(unknown_key(meta, DERIVE, &["tag"])),
                    })?;
                    let tag = tag.optional().ok_or_else(|| {
                        syn::Error::new(variant.ident.span(),
                    "each WorthBinaryValue enum variant needs an explicit #[worth_binary(tag = N)]")
                    })?;
                    let parsed: u32 = tag.base10_parse()?;
                    if parsed > u32::from(maximum) {
                        return Err(syn::Error::new(
                            tag.span(),
                            format!("binary enum tag must fit tag_repr = {repr}"),
                        ));
                    }
                    if !used.insert(parsed) {
                        return Err(syn::Error::new(
                            tag.span(),
                            "duplicate WorthBinaryValue enum tag",
                        ));
                    }
                    validate_fields(&variant.fields)?;
                    Ok(BinaryCase {
                        variant: Some(variant.ident.clone()),
                        tag: Some(parsed as u16),
                        fields: variant.fields.clone(),
                    })
                })
                .collect::<syn::Result<_>>()?;
            Ok((Some(repr), cases))
        }
        Data::Union(data) => Err(syn::Error::new(
            data.union_token.span,
            "#[derive(WorthBinaryValue)] unions are not supported",
        )),
    }
}

fn validate_fields(fields: &Fields) -> syn::Result<()> {
    for field in fields {
        reject_field_attrs(field)?;
        reject_raw_float(&field.ty)?;
    }
    Ok(())
}

fn reject_field_attrs(field: &syn::Field) -> syn::Result<()> {
    if let Some(attr) = field
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("worth_query") || attr.path().is_ident("worth_binary"))
    {
        return Err(syn::Error::new(
            attr.span(),
            "#[derive(WorthBinaryValue)] does not accept field-level attributes",
        ));
    }
    Ok(())
}

fn reject_raw_float(ty: &Type) -> syn::Result<()> {
    let path = match peeled(ty) {
        Type::Array(array) => return reject_raw_float(&array.elem),
        Type::Path(path) => path,
        _ => return Ok(()),
    };
    for segment in &path.path.segments {
        if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
            for argument in &arguments.args {
                if let syn::GenericArgument::Type(ty) = argument {
                    reject_raw_float(ty)?;
                }
            }
        }
    }
    if path.qself.is_none()
        && let Some(last) = path.path.segments.last()
        && last.arguments.is_empty()
        && (last.ident == "f32" || last.ident == "f64")
    {
        let canonical = if last.ident == "f32" {
            "CanonicalF32"
        } else {
            "CanonicalF64"
        };
        return Err(syn::Error::new(
            ty.span(),
            format!(
                "#[derive(WorthBinaryValue)] refuses raw `{}` because raw IEEE floats are non-canonical; use `{canonical}`",
                last.ident
            ),
        ));
    }
    Ok(())
}

fn validator(meta: &ParseNestedMeta<'_>) -> syn::Result<Path> {
    value::<Path>(meta).map_err(|error| {
        syn::Error::new(
            error.span(),
            "`validate` takes a function path, such as `validate = rules::check_value`",
        )
    })
}
