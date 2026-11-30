//! Lowers `#[derive(WorthManagedIndex)]` into `ApplicationManagedIndexBinding<Schema>`
//! (and optional `WorthQueryApplicationManagedIndexRegistration<Schema>` when `kind = ..`
//! is declared) with two-layer `const _: ()` hygiene.
mod child_key;

use super::grammar::{
    bare_ident, IndexProviderKind, ManagedIndexDeclaration, ProbeSpec, RefinementSource,
};
use super::hygiene::HygienicNames;
use crate::facade_paths::{declaration, host};
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Expr};

pub(super) fn managed_index(input: &DeriveInput, spec: &ManagedIndexDeclaration) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, ident) = (declaration(), header.ident);
    let aq = quote!(#decl::application_query);
    let aschema = quote!(#decl::application_schema);
    let names = HygienicNames::new(input, spec);
    let (schema, entity, source) = (&spec.schema, &spec.entity, &spec.source);
    let probe_type = match &spec.probe {
        ProbeSpec::ValueType(ty) => quote_spanned! {ty.span()=>
            <#ty as #aschema::WorthQueryDefaultValueBinding>::Binding
        },
        ProbeSpec::BindingType(ty) => quote_spanned!(ty.span()=> #ty),
    };
    let (name, provider_name, version) = (&spec.name, &spec.provider, spec.provider_version);
    let (source_scope_val, ordered_relation) = if let Some(relation) = &spec.ordered_predecessor {
        (
            quote!(#aq::ApplicationManagedIndexSourceScope::OrderedPredecessor),
            quote!(const ORDERED_PREDECESSOR_RELATION: ::core::option::Option<&'static str> =
                ::core::option::Option::Some(<#relation as #aschema::fragment::Relation>::NAME);),
        )
    } else {
        (
            source_scope_expr(&aq, spec.source_scope.as_ref()),
            TokenStream::new(),
        )
    };
    let structure_val = structure_expr(&aq, spec.structure.as_ref());
    let membership_val = membership_expr(&aq, spec.membership.as_ref());
    let maintenance_val = maintenance_expr(&aq, spec.maintenance.as_ref());
    let refinement_val = refinement_expr(&aq, spec);
    let fold = spec.summary.as_ref().map(|summary| {
        let oi = host();
        quote! {
            impl #parameters #oi::ordered_index::WorthQueryManagedIndexFold<#schema>
                for #ident #arguments #constraints
            {
                type Summary = #summary;
            }
        }
    });
    let provider = spec
        .kind
        .as_ref()
        .map(|kind| emit_provider_registration(&header, spec, kind, &names));
    quote! {
        impl #parameters #aq::ApplicationManagedIndexBinding<#schema>
            for #ident #arguments #constraints
        {
            type SourceBinding = #source;
            type ProbeBinding = #probe_type;
            type Entity = #entity;
            const NAME: &'static str = #name;
            const PROVIDER: &'static str = #provider_name;
            const PROVIDER_VERSION: u32 = #version;
            const SOURCE_SCOPE: #aq::ApplicationManagedIndexSourceScope = #source_scope_val;
            #ordered_relation
            const STRUCTURE: #aq::ApplicationManagedIndexSourceStructure = #structure_val;
            const MEMBERSHIP: #aq::ApplicationManagedIndexMembership = #membership_val;
            const MAINTENANCE: #aq::ApplicationManagedIndexMaintenance = #maintenance_val;
            const REFINEMENT: ::core::option::Option<#aq::ApplicationManagedIndexRefinement> =
                #refinement_val;
        }

        #fold

        #provider
    }
}

fn emit_provider_registration(
    header: &Header<'_>,
    spec: &ManagedIndexDeclaration,
    kind: &IndexProviderKind,
    names: &HygienicNames,
) -> TokenStream {
    let host_facade = host();
    let contrib = quote!(#host_facade::application_contribution);
    let pg = quote!(#host_facade::primary_graph);
    let oi = quote!(#host_facade::ordered_index);
    let (parameters, arguments, constraints) = header.split();
    let (index, schema, setup_param) = (header.ident, &spec.schema, &names.setup_param);
    let key = |expression: &Expr| child_key::key(expression, &oi);
    let (provider_expr, with_watches) = match kind {
        IndexProviderKind::TextPrefix { field, exact } => {
            let ctor = if *exact {
                quote!(exact_utf8)
            } else {
                quote!(ascii_case_insensitive)
            };
            let field = key(field);
            (quote!(#oi::WorthQueryTextPrefixIndex::#ctor(#field)), true)
        }
        IndexProviderKind::Interval1D { start, end, closed } => {
            let (start, end) = (key(start), key(end));
            let ctor = if *closed {
                quote!(closed)
            } else {
                quote!(half_open)
            };
            (
                quote!(#oi::WorthQueryInterval1DIndex::#ctor(#start, #end)),
                true,
            )
        }
        IndexProviderKind::Box2D {
            min_x,
            min_y,
            max_x,
            max_y,
            closed,
        } => {
            let (min_x, min_y, max_x, max_y) = (key(min_x), key(min_y), key(max_x), key(max_y));
            let ctor = if *closed {
                quote!(closed)
            } else {
                quote!(half_open)
            };
            (
                quote!(#oi::WorthQueryBox2DIndex::#ctor(#min_x, #min_y, #max_x, #max_y)),
                true,
            )
        }
        IndexProviderKind::Box3D { min, max, closed } => {
            let (min, max) = (key(min), key(max));
            let ctor = if *closed {
                quote!(closed)
            } else {
                quote!(half_open)
            };
            (quote!(#oi::WorthQueryBox3DIndex::#ctor(#min, #max)), true)
        }
        IndexProviderKind::Custom { provider, watches } => (quote!(#provider), *watches),
    };
    let routing = with_watches.then(|| quote!(.with_predicate_routing()));
    let refinement = spec
        .register_refinement
        .as_ref()
        .map(|refinement| match refinement {
            RefinementSource::Provider => quote!(.with_refinement()),
            RefinementSource::Row(function) => quote!(.with_row_refinement(#function)),
        });
    let fold = spec.summary.as_ref().map(|_| quote!(.with_fold()));
    quote! {
        const _: () = {
            #[allow(dead_code, non_snake_case)]
            fn #setup_param() {}

            impl #parameters #contrib::WorthQueryApplicationManagedIndexRegistration<#schema>
                for #index #arguments #constraints
            {
                fn install_managed_index(
                    #setup_param: &mut #contrib::WorthQueryApplicationContributionSetup<'_, #schema>,
                ) -> ::core::result::Result<(), #pg::WorthQueryPrimaryGraphInstallationDenial> {
                    #setup_param
                        .managed_index_provider::<Self, _>(#provider_expr)
                        #routing
                        #refinement
                        #fold
                        .install()
                }
            }
        };
    }
}

/// A row function's meaning is named after its provider and shares its
/// version, so changing the function means raising `version`.
fn refinement_expr(aq: &TokenStream, spec: &ManagedIndexDeclaration) -> TokenStream {
    let (name, version) = (&spec.provider, spec.provider_version);
    match (&spec.register_refinement, &spec.refinement) {
        (Some(RefinementSource::Row(_)), _) => {
            let identity = format!("{}.refinement", name.value());
            quote!(::core::option::Option::Some(
                #aq::ApplicationManagedIndexRefinement::row_local(#identity, #version)
            ))
        }
        (_, Some(expr)) => quote!(#expr),
        (_, None) => quote!(::core::option::Option::None),
    }
}

fn source_scope_expr(aq: &TokenStream, expr: Option<&Expr>) -> TokenStream {
    match expr {
        None => quote!(#aq::ApplicationManagedIndexSourceScope::SameAdmittedScope),
        Some(expr) => match bare_ident(expr) {
            Some(ident) if ident == "SameAdmittedScope" => {
                quote!(#aq::ApplicationManagedIndexSourceScope::SameAdmittedScope)
            }
            _ => quote!(#expr),
        },
    }
}

fn structure_expr(aq: &TokenStream, expr: Option<&Expr>) -> TokenStream {
    match expr {
        None => quote!(#aq::ApplicationManagedIndexSourceStructure::BinarySourceTree),
        Some(expr) => match bare_ident(expr) {
            Some(ident) if matches!(ident.to_string().as_str(), "BinarySourceTree" | "Opaque") => {
                quote!(#aq::ApplicationManagedIndexSourceStructure::#ident)
            }
            _ => quote!(#expr),
        },
    }
}

fn membership_expr(aq: &TokenStream, expr: Option<&Expr>) -> TokenStream {
    match expr {
        None => quote!(#aq::ApplicationManagedIndexMembership::CheckedSummarySourceTree),
        Some(expr) => match bare_ident(expr) {
            Some(ident)
                if matches!(
                    ident.to_string().as_str(),
                    "CheckedSummarySourceTree" | "Candidates"
                ) =>
            {
                quote!(#aq::ApplicationManagedIndexMembership::#ident)
            }
            _ => quote!(#expr),
        },
    }
}

fn maintenance_expr(aq: &TokenStream, expr: Option<&Expr>) -> TokenStream {
    match expr {
        None => quote!(#aq::ApplicationManagedIndexMaintenance::Native {
            cold: #aq::ApplicationManagedIndexColdSource::AdmitRebuild,
        }),
        Some(expr) => match bare_ident(expr) {
            Some(ident) if ident == "WhenRequired" => {
                quote!(#aq::ApplicationManagedIndexMaintenance::WhenRequired)
            }
            Some(ident) if ident == "NativeAdmitRebuild" => {
                quote!(#aq::ApplicationManagedIndexMaintenance::Native {
                    cold: #aq::ApplicationManagedIndexColdSource::AdmitRebuild,
                })
            }
            Some(ident) if ident == "NativeRefuseCold" => {
                quote!(#aq::ApplicationManagedIndexMaintenance::Native {
                    cold: #aq::ApplicationManagedIndexColdSource::Refuse,
                })
            }
            _ => quote!(#expr),
        },
    }
}
