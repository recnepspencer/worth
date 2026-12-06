//! Each role lowers to the public schema traits a hand-written marker implements.
use super::grammar::{Reference, RelationLaws, RelationSource, Role, SchemaMarker};
use crate::facade_paths::{declaration, fragment};
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

pub(super) fn marker(input: &DeriveInput, marker: &SchemaMarker) -> TokenStream {
    let name = marker
        .name
        .clone()
        .unwrap_or_else(|| LitStr::new(&input.ident.to_string(), input.ident.span()));
    match &marker.role {
        Role::Root {
            owner,
            bindings,
            members,
            global_fragments,
        } => root(input, &name, owner.as_ref(), bindings.as_ref(), members, global_fragments),
        Role::Fragment { bindings, members, truth } => {
            fragment_impl(input, &name, bindings.as_ref(), members, truth.as_ref())
        }
        Role::Entity {
            aspects,
            relations,
            reference,
        } => entity(input, &name, aspects, relations, reference.as_ref()),
        Role::Relation { to, source, laws } => relation(input, &name, to, source.as_ref(), laws),
    }
}

fn root(
    input: &DeriveInput,
    name: &LitStr,
    owner: Option<&LitStr>,
    bindings: Option<&Type>,
    members: &[Type],
    global_fragments: &[Type],
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, frag, ident) = (declaration(), fragment(), header.ident);
    let schema = quote!(#decl::application_schema);
    let fragment = fragment_impl(input, name, bindings, members, None);
    let owner = owner.map(|owner| quote!(const OWNER: &'static str = #owner;));
    let global_declaration = (!global_fragments.is_empty()).then(|| quote! {
        fn global_declaration() -> ::core::result::Result<
            ::core::option::Option<#schema::ApplicationSchemaDeclaration<Self>>,
            #schema::ApplicationSchemaDeclarationDenial,
        > {
            #frag::declare_global_fragments::<Self, (#(#global_fragments,)*), _>().map(Some)
        }
    });
    quote! {
        #fragment
        impl #parameters #schema::ApplicationSchema for #ident #arguments #constraints {
            #owner
            #global_declaration
            const NAME: &'static str = <Self as #frag::Fragment>::NAME;
            fn declaration() -> ::core::result::Result<
                #schema::ApplicationSchemaDeclaration<Self>,
                #schema::ApplicationSchemaDeclarationDenial,
            > {
                #schema::ApplicationSchemaDeclarationBuilder::from_fragment_type::<Self, _>()?.build()
            }
            fn visit_compensating_action<
                Visitor: #decl::application_aftermath::ApplicationCorrectionVisitor<Self>,
            >(
                source_binding: ::core::any::TypeId,
                visitor: Visitor,
            ) -> Visitor::Output {
                #frag::visit_compensating_action_type::<Self, _, _>(source_binding, visitor)
            }
        }
        impl #parameters #schema::ApplicationSchemaComposition for #ident #arguments #constraints {
            type Contributions = <Self as #frag::Fragment>::Members;
        }
    }
}

fn fragment_impl(
    input: &DeriveInput,
    name: &LitStr,
    bindings: Option<&Type>,
    members: &[Type],
    truth: Option<&Type>,
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (frag, ident) = (fragment(), header.ident);
    let bindings = bindings.map_or_else(|| quote!(#frag::NoBindings), |ty| quote!(#ty));
    let truth = truth.map_or_else(|| quote!(#frag::Branched), |ty| quote!(#ty));
    quote! {
        impl #parameters #frag::Fragment for #ident #arguments #constraints {
            const NAME: &'static str = #name;
            type Truth = #truth;
            type Bindings = #bindings;
            type Members = (#(#members,)*);
        }
    }
}

fn entity(
    input: &DeriveInput,
    name: &LitStr,
    aspects: &[Type],
    relations: &[Type],
    reference: Option<&Reference>,
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, frag, ident, vis) = (declaration(), fragment(), header.ident, header.visibility);
    let placement = reference.map_or_else(
        || quote!(#frag::Inherited),
        |reference| {
            let fragment = &reference.fragment;
            quote!(#frag::DeclaredIn<#fragment>)
        },
    );
    let reference = reference.map(|Reference { schema, fragment }| {
        quote! {
            impl #parameters #ident #arguments #constraints {
                #vis fn reference() -> #decl::application_schema::ApplicationEntityRef<#schema, Self> {
                    #frag::entity_type::<#schema, #fragment, Self, _>()
                }
            }
        }
    });
    quote! {
        impl #parameters #frag::Entity for #ident #arguments #constraints {
            const NAME: &'static str = #name;
            type Placement = #placement;
            type Aspects = (#(#aspects,)*);
            type Relations = (#(#relations,)*);
        }
        #reference
    }
}

pub(crate) fn relation(
    input: &DeriveInput,
    name: &LitStr,
    to: &Type,
    source: Option<&RelationSource>,
    laws: &RelationLaws,
) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, frag, ident, vis) = (declaration(), fragment(), header.ident, header.visibility);
    let schema = quote!(#decl::application_schema);
    let cardinality = laws
        .cardinality
        .as_ref()
        .map(|value| quote!(const CARDINALITY: #schema::ApplicationRelationCardinality = #value;));
    let acyclic = laws.acyclic.then(|| {
        quote!(
            const ACYCLIC: bool = true;
        )
    });
    let self_edges = laws
        .self_edges
        .as_ref()
        .map(|value| quote!(const SELF_EDGES: bool = #value;));
    let unique = laws.unique.as_ref().map(|value| {
        quote!(const UNIQUE: ::core::option::Option<#schema::ApplicationRelationUniquenessScope> = ::core::option::Option::Some(#value);)
    });
    let owned = owned(&schema, laws);
    let deletion = laws
        .deletion
        .as_ref()
        .map(|value| quote!(const DELETION: #schema::ApplicationRelationDeletionPolicy = #value;));
    let cross_context = laws.cross_context.as_ref().map(|value| {
        quote!(const CROSS_CONTEXT: #schema::ApplicationRelationCrossContextPolicy = #value;)
    });
    let symmetric = laws.symmetric.then(|| {
        quote!(
            const SYMMETRIC: bool = true;
        )
    });
    let orbit = laws.orbit.then(|| {
        quote!(
            const ORBIT: bool = true;
        )
    });
    let same_partition = laws.same_partition_endpoints.then(|| {
        quote!(
            const SAME_PARTITION_ENDPOINTS: bool = true;
        )
    });
    let reaches_at_least = laws.reaches_at_least.as_ref().map(|value| {
        quote!(const REACHES_AT_LEAST: ::core::option::Option<#schema::ApplicationRelationMinimumReachability> = ::core::option::Option::Some(#value);)
    });
    let recursive = laws.recursive.as_ref().map(|recursive| {
        let (index, max_depth, max_pairs) =
            (&recursive.index, &recursive.max_depth, &recursive.max_pairs);
        quote!(const RECURSIVE: ::core::option::Option<#schema::ApplicationRelationRecursion> =
            ::core::option::Option::Some(#schema::ApplicationRelationRecursion {
                index: #index,
                max_depth: #max_depth,
                max_pairs: #max_pairs,
            });)
    });
    let relation_from = source.map(|RelationSource { from, .. }| {
        quote! {
            impl #parameters #frag::RelationFrom for #ident #arguments #constraints {
                type From = #from;
            }
        }
    });
    let reference = source.and_then(|source| Some((&source.from, source.reference.as_ref()?)));
    let owned_relation = laws
        .owned
        .as_ref()
        .and(reference)
        .map(|(from, reference)| owned_relation(&header, from, to, reference));
    let reference = reference.map(|(from, Reference { schema, fragment })| {
        quote! {
            impl #parameters #ident #arguments #constraints {
                #vis fn reference(
                ) -> #decl::application_schema::ApplicationRelationRef<#schema, Self, #from, #to> {
                    #frag::relation_type::<#schema, #fragment, #from, Self, _, _>()
                }
            }
        }
    });
    quote! {
        impl #parameters #frag::Relation for #ident #arguments #constraints {
            const NAME: &'static str = #name;
            type To = #to;
            #cardinality
            #acyclic
            #self_edges
            #unique
            #deletion
            #cross_context
            #symmetric
            #orbit
            #same_partition
            #reaches_at_least
            #owned
            #recursive
        }
        #relation_from
        #owned_relation
        #reference
    }
}

/// The typed keyed-child contract of an owned relation with a reference.
fn owned_relation(
    header: &Header<'_>,
    from: &syn::Path,
    to: &Type,
    Reference { schema, fragment }: &Reference,
) -> TokenStream {
    let (parameters, arguments, constraints) = header.split();
    let (decl, frag, ident) = (declaration(), self::fragment(), header.ident);
    quote! {
        impl #parameters #frag::OwnedRelation<#schema> for #ident #arguments #constraints {
            type Fragment = #fragment;

            fn owned_reference(
            ) -> #decl::application_schema::ApplicationRelationRef<#schema, Self, #from, #to> {
                #frag::relation_type::<#schema, #fragment, #from, Self, _, _>()
            }
        }
    }
}

/// The owned-key constant, refused at compile time without a single owner,
/// and the deletion law `cascade_delete` decides.
fn owned(schema: &TokenStream, laws: &RelationLaws) -> Option<TokenStream> {
    let owned = laws.owned.as_ref()?;
    let frag = fragment();
    let (key, cascade_delete) = (&owned.key, &owned.cascade_delete);
    let policy = if cascade_delete.value {
        quote!(CascadeDeleteEntities)
    } else {
        quote!(RejectDeleteWithLiveRelations)
    };
    Some(quote! {
        const OWNED: ::core::option::Option<#schema::ApplicationRelationOwnership> =
            ::core::option::Option::Some(#schema::ApplicationRelationOwnership::new(
                (#key).owned_child_key(),
                #cascade_delete,
                <Self as #frag::Relation>::CARDINALITY,
            ));
        const DELETION: #schema::ApplicationRelationDeletionPolicy =
            #schema::ApplicationRelationDeletionPolicy::#policy;
    })
}
