//! Applicability and read closure lower to the installed invariant contract.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{
    meta::ParseNestedMeta, spanned::Spanned, DeriveInput, Expr, Ident, LitInt, LitStr, Token, Type,
};

const DERIVE: &str = "WorthQueryInvariant";
mod typed_reads;
const KEYS: &[&str] = &[
    "schema",
    "id",
    "point",
    "enforce",
    "groups",
    "cost",
    "provider",
    "reads",
    "reads_typed",
    "applies",
    "major",
    "minor",
    "observed_rows",
];

enum Applicability {
    Reads,
    Explicit(Vec<Expr>),
}

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut id = Once::<LitStr>::new("id");
    let mut point = Once::<Ident>::new("point");
    let mut enforce = Once::<Ident>::new("enforce");
    let mut groups = Once::<Vec<Ident>>::new("groups");
    let mut cost = Once::<Expr>::new("cost");
    let mut provider = Once::<Expr>::new("provider");
    let mut reads = Once::<Vec<TokenStream>>::new("reads");
    let mut applies = Once::<Applicability>::new("applies");
    let mut major = Once::<LitInt>::new("major");
    let mut minor = Once::<LitInt>::new("minor");
    let mut observed = Once::<ObservedRows>::new("observed_rows");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "id" => id.set(meta, value(meta)?),
        "point" => point.set(meta, value(meta)?),
        "enforce" => enforce.set(meta, value(meta)?),
        "groups" => {
            let content;
            syn::parenthesized!(content in meta.input);
            let list = content.parse_terminated(|input| input.parse(), Token![,])?;
            if list.is_empty() {
                return Err(meta.error("declare at least one invariant group"));
            }
            groups.set(meta, list.into_iter().collect())
        }
        "cost" => cost.set(meta, value(meta)?),
        "provider" => provider.set(meta, value(meta)?),
        "reads" => reads.set(
            meta,
            scopes(meta)?
                .into_iter()
                .map(|scope| quote!(#scope))
                .collect(),
        ),
        "reads_typed" => reads.set(meta, typed_reads::parse(meta)?),
        "applies" => applies.set(meta, applicability(meta)?),
        "major" => major.set(meta, value(meta)?),
        "minor" => minor.set(meta, value(meta)?),
        "observed_rows" => observed.set(meta, observed_rows(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let (name, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let applies = applies.optional().ok_or_else(|| {
        syn::Error::new(
            span,
            "declare invariant applicability with `applies(..)` or `applies = reads`",
        )
    })?;
    let schema = schema.required(span, DERIVE)?;
    let id = id.required(span, DERIVE)?;
    let point = point.required(span, DERIVE)?;
    let enforce = enforce.required(span, DERIVE)?;
    let cost = cost.required(span, DERIVE)?;
    validate_id(&id)?;
    let groups = groups
        .optional()
        .ok_or_else(|| syn::Error::new(span, "declare invariant groups with groups(...)"))?;
    let reads = reads
        .optional()
        .filter(|reads| !reads.is_empty())
        .ok_or_else(|| {
            syn::Error::new(
                span,
                "declare a nonempty invariant read closure with reads(...)",
            )
        })?;
    let applies = match applies {
        Applicability::Reads => quote!(read_closure.clone()),
        Applicability::Explicit(scopes) => quote!(::std::vec![#(#scopes),*]),
    };
    let major = major.optional().unwrap_or_else(|| syn::parse_quote!(1));
    let minor = minor.optional().unwrap_or_else(|| syn::parse_quote!(0));
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let provider_check = provider.optional().map(|provider| quote_spanned! {provider.span()=>
        const _: () = {
            ::core::assert!(
                #model::ApplicationInvariantOperationalContract::is_primary_relational_provider(#provider),
                "WorthQueryInvariant expects PRIMARY_RELATIONAL_PROVIDER (\"primary-relational-provider\")",
            );
        };
    });
    let observed = observed.optional();
    let source = observed.as_ref().map(|rows| {
        let index = &rows.index;
        quote!(.managed_index_source(
            <#index as #decl::application_query::ApplicationManagedIndexBinding<#schema>>::reference()
        ))
    });
    let observed = observed.map(|rows| observed_method(rows, &header, &schema));
    Ok(quote! {
        #provider_check
        impl #parameters #model::ApplicationInvariantMarkerIdentity<#schema>
            for #name #arguments #constraints
        {
            const IDENTIFIER: &'static str = #id;
            const MAJOR: u16 = #major;
            const MINOR: u16 = #minor;
        }
        impl #parameters #name #arguments #constraints {
            #observed
            #vis fn definition() -> #model::ApplicationInvariantDefinition<#schema, Self> {
                let read_closure = ::std::vec![#(#reads),*];
                let applies = #applies;
                #model::ApplicationInvariantDefinition::new(
                    <Self as #model::ApplicationInvariantMarkerIdentity<#schema>>::reference(),
                    #model::ApplicationInvariantExecutionPoint::#point,
                    #model::RelationalInvariantWorkBudget::new(::core::option::Option::None),
                    #model::ApplicationInvariantOperationalContract::new(
                        #model::ApplicationInvariantEnforcement::#enforce,
                        [#(#model::ApplicationInvariantGroup::#groups),*],
                        read_closure,
                        applies,
                        #model::PRIMARY_RELATIONAL_PROVIDER,
                        #cost,
                    ),
                ) #source
            }
        }
    })
}

fn validate_id(id: &LitStr) -> syn::Result<()> {
    let text = id.value();
    if worth_foundational_identities::facade::is_valid_simple_identifier(&text) {
        Ok(())
    } else {
        Err(syn::Error::new(
            id.span(),
            format!("invariant id {text:?} must be a single, nonempty identifier without dots, whitespace or control characters"),
        ))
    }
}

fn scopes(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<Expr>> {
    let content;
    syn::parenthesized!(content in meta.input);
    Ok(content
        .parse_terminated(Expr::parse_without_eager_brace, Token![,])?
        .into_iter()
        .collect())
}

fn applicability(meta: &ParseNestedMeta<'_>) -> syn::Result<Applicability> {
    if meta.input.peek(Token![=]) {
        let reads: Ident = value(meta)?;
        if reads != "reads" {
            return Err(syn::Error::new(reads.span(), "expected `applies = reads`"));
        }
        return Ok(Applicability::Reads);
    }
    let scopes = scopes(meta)?;
    if scopes.is_empty() {
        return Err(meta.error("declare at least one applicability scope"));
    }
    Ok(Applicability::Explicit(scopes))
}

struct ObservedRows {
    index: Type,
    entity: Type,
}

fn observed_rows(meta: &ParseNestedMeta<'_>) -> syn::Result<ObservedRows> {
    let mut index = Once::<Type>::new("index");
    let mut entity = Once::<Type>::new("entity");
    meta.parse_nested_meta(|entry| {
        match entry.path.get_ident().map(Ident::to_string).as_deref() {
            Some("index") => index.set(&entry, value(&entry)?),
            Some("entity") => entity.set(&entry, value(&entry)?),
            _ => Err(unknown_key(&entry, DERIVE, &["index", "entity"])),
        }
    })?;
    let span = syn::spanned::Spanned::span(&meta.path);
    Ok(ObservedRows {
        index: index.required(span, DERIVE)?,
        entity: entity.required(span, DERIVE)?,
    })
}

fn observed_method(rows: ObservedRows, header: &Header<'_>, schema: &Type) -> TokenStream {
    let ObservedRows { index, entity } = rows;
    let host = crate::facade_paths::host();
    let invariant = quote!(#host::application_invariants);
    let vis = header.visibility;
    let row = quote!(#invariant::WorthQueryApplicationInvariantEntity<#schema, #entity>);
    let used = header
        .generics
        .type_params()
        .map(|p| p.ident.to_string())
        .collect();
    let mut used = used;
    let cause = crate::hygiene::fresh_ident(
        "__WorthInvariantCause",
        proc_macro2::Span::mixed_site(),
        &mut used,
    );
    quote! {
        /// Returns the committed and proposed rows of the declared Source delta.
        #vis fn observed_source_delta<#cause>(
            planner: &#invariant::WorthQueryApplicationInvariantScopePlanner<'_, '_, #schema>,
            source: &#invariant::WorthQueryPreparedInvariantManagedIndex<#schema, #index>,
            entity: &#invariant::WorthQueryApplicationInvariantEntityBinding<#schema, #entity>,
        ) -> ::core::result::Result<
            (::std::vec::Vec<#row>, ::std::vec::Vec<#row>),
            #invariant::WorthQueryApplicationInvariantError<#cause>,
        > {
            planner.observed_source_delta(source, entity)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expand;

    #[test]
    fn invalid_invariant_clauses_fail_at_expansion() {
        for (clauses, expected) in [
            (
                "groups(), reads(Item), applies = reads",
                "at least one invariant group",
            ),
            (
                "groups(SchemaCompliance), reads(), applies = reads",
                "nonempty invariant read closure",
            ),
            (
                "groups(SchemaCompliance), reads(Item)",
                "declare invariant applicability",
            ),
            ("reads(Item), applies = reads", "declare invariant groups"),
        ] {
            let input = syn::parse_str(&format!(
                r#"#[worth_query(schema = Schema, id = "rule", point = CommitBoundary,
                    enforce = BlockCommit, cost = Touched,
                    {clauses})]
                    struct Rule;"#
            ))
            .unwrap();
            let error = expand(&input).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
