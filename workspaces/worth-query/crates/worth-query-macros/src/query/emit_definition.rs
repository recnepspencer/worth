//! Hygienic lowering of `#[derive(WorthQuery)]` definition builders,
//! comparison predicates, related-record predicates, root paths, ordering,
//! whole-result live mode, and managed-index query intent association.
use super::defaults::{basis_expr, cardinality_expr, disclosure_expr, lanes_expr};
use super::emit_predicates::{emit_filter_block, emit_related_predicate, partition_predicates};
use super::grammar::{QueryAuthorization, QueryDeclaration};
use super::hygiene::HygienicNames;
use super::predicates::{LiveMode, OrderDirection, PredicateRhs, RootPathStep, TraversalDirection};
use crate::facade_paths::{declaration, fragment};
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::DeriveInput;

pub(super) fn managed_index_intent_impl(
    input: &DeriveInput,
    decl_spec: &QueryDeclaration,
) -> Option<TokenStream> {
    let mi = decl_spec.managed_index.as_ref()?;
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, request) = (declaration(), header.ident);
    let (schema, idx) = (&decl_spec.schema, &mi.index);
    Some(quote! {
        impl #parameters #decl::application_query::ApplicationManagedIndexQueryIntent<#schema>
            for #request #arguments #constraints
        {
            type Index = #idx;
        }
    })
}

pub(super) fn definition_builder(
    input: &DeriveInput,
    decl_spec: &QueryDeclaration,
    names: &HygienicNames,
) -> Option<TokenStream> {
    let def = decl_spec.definition.as_ref()?;
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, frag, vis) = (declaration(), fragment(), header.visibility);
    let (schema, query, result) = (&decl_spec.schema, &decl_spec.query, &decl_spec.result);
    let root = &def.root;
    let aq = quote!(#decl::application_query);
    let aschema = quote!(#decl::application_schema);
    let root_type = quote!(#root);
    let (shape_local, builder_local, clauses_local, related_local, encode_lit_fn, lit_bind_local) = (
        &names.shape_local,
        &names.builder_local,
        &names.clauses_local,
        &names.related_local,
        &names.encode_lit_fn,
        &names.lit_bind_local,
    );

    let param_val = quote!(
        <<Self as #aq::ApplicationQueryMarkerIdentity<#schema>>::ParameterBinding
            as #aschema::ApplicationStructuredValueBinding>::Value
    );
    let result_val = quote!(<#result as #aschema::ApplicationStructuredValueBinding>::Value);
    let scope_entity = quote!(<Self as #aq::ApplicationQueryMarkerIdentity<#schema>>::Scope);

    let cardinality = cardinality_expr(def.cardinality.as_ref());
    let disclosure = disclosure_expr(def.disclosure.as_ref());
    let basis = basis_expr(def.basis_support.as_ref());
    let lanes = match (def.lanes.as_ref(), def.live.as_ref()) {
        (None, Some(_)) => quote!(#aq::ApplicationQueryLaneEligibility::one_shot().with_live()),
        (explicit, _) => lanes_expr(explicit),
    };
    let live_step = def.live.as_ref().map(|live| match live {
        LiveMode::WholeResult => quote!(.live_whole_result()),
        LiveMode::Effect(effect) => super::live_effect::live_step(input, effect),
    });
    let governed_steps = governed_disclosure_steps(decl_spec, def.disclose_by.as_ref());
    let auth = match &def.authorization {
        QueryAuthorization::Public => quote!(.public()),
        QueryAuthorization::Ability(ability) => quote!(.requires_ability(#ability)),
    };
    let params = decl_spec
        .params
        .iter()
        .filter(|param| !param.is_probe)
        .map(|param| {
            let selector = &param.selector;
            quote!(.parameter(Self::#selector()))
        });
    let managed_index_step = decl_spec.managed_index.as_ref().and_then(|mi| {
        let probe = decl_spec.params.iter().find(|param| param.is_probe)?;
        let selector = &probe.selector;
        let idx = &mi.index;
        let method = if mi.refined {
            quote!(managed_index_refined)
        } else {
            quote!(managed_index)
        };
        Some(quote! {
            .#method(
                <#idx as #aq::ApplicationManagedIndexBinding<#schema>>::reference(),
                Self::#selector(),
            )
        })
    });

    let root_path_steps: Vec<TokenStream> = def
        .root_paths
        .iter()
        .map(|path| {
            let hops = path.hops.iter().map(|hop| {
                let rel = &hop.relation;
                let method = match hop.step {
                    RootPathStep::OneHop(TraversalDirection::Forward) => quote!(forward),
                    RootPathStep::OneHop(TraversalDirection::Reverse) => quote!(reverse),
                    RootPathStep::Closure(TraversalDirection::Forward) => quote!(forward_closure),
                    RootPathStep::Closure(TraversalDirection::Reverse) => quote!(reverse_closure),
                    RootPathStep::Derived => quote!(forward_derived),
                };
                quote!(.#method(<#rel>::reference()))
            });
            quote_spanned! {path.span=>
                .root_path(
                    #aq::ApplicationQueryRootPath::from(
                        #aschema::ApplicationEntityRef::<#schema, #scope_entity>::from_schema_identifier(
                            <#scope_entity as #frag::Entity>::NAME,
                        ),
                    )
                    #(#hops)*
                )
            }
        })
        .collect();

    let mut structured_eq_steps = Vec::new();
    let mut filter_predicates = Vec::new();
    partition_predicates(
        &def.predicates,
        encode_lit_fn,
        lit_bind_local,
        &mut structured_eq_steps,
        &mut filter_predicates,
    );
    let root_filter_block = emit_filter_block(
        &filter_predicates,
        builder_local,
        clauses_local,
        encode_lit_fn,
        lit_bind_local,
        &root_type,
        &aq,
    );
    let related_blocks: Vec<TokenStream> = def
        .related_predicates
        .iter()
        .map(|rel| {
            emit_related_predicate(
                rel,
                builder_local,
                related_local,
                clauses_local,
                encode_lit_fn,
                lit_bind_local,
                &aq,
            )
        })
        .collect();

    let order_steps: Vec<TokenStream> = def
        .order_by
        .iter()
        .map(|ord| {
            let slot = &ord.slot;
            let dir = match ord.direction {
                OrderDirection::Ascending => {
                    quote!(#aq::ApplicationQueryOrderingDirection::Ascending)
                }
                OrderDirection::Descending => {
                    quote!(#aq::ApplicationQueryOrderingDirection::Descending)
                }
            };
            quote_spanned!(ord.span=> .order_by(#slot, #dir))
        })
        .collect();

    let default_definition = (!def.explicit_shape).then(|| {
        quote! {
            /// Builds the query definition using the projection row's derived
            /// `result_shape()` and the query's declared defaults and predicates.
            #[allow(dead_code)]
            #vis fn definition() -> #aq::ApplicationQueryDefinitionBuilder<
                #schema,
                Self,
                #param_val,
                #result_val,
                #scope_entity,
            > {
                Self::definition_with(<#result_val>::result_shape::<Self>())
            }
        }
    });

    let binding = &decl_spec.binding;
    let registration = (!def.explicit_shape).then(|| {
        quote! {
            impl #parameters #aq::ApplicationQueryRegistration<#schema> for #query #arguments #constraints {
                type Binding = #binding #arguments;
                fn definition() -> #aq::RegisteredQueryDefinition<#schema, Self::Binding> {
                    <#query #arguments>::definition()
                }
            }
        }
    });

    let has_literal = def
        .predicates
        .iter()
        .chain(
            def.related_predicates
                .iter()
                .flat_map(|r| &r.target_predicates),
        )
        .any(|p| matches!(p.rhs, PredicateRhs::Literal(_)));
    let (same_ty_trait, lit_field_ty, lit_val_ty, lit_val_local) = (
        &names.same_ty_trait,
        &names.lit_field_ty,
        &names.lit_val_ty,
        &names.lit_val_local,
    );
    let encode_lit_def = has_literal.then(|| {
        quote! {
            #[allow(dead_code, non_snake_case)]
            fn #lit_val_local() {}

            #[allow(dead_code)]
            trait #same_ty_trait<__WorthOther> {
                fn __worth_exact(self) -> __WorthOther;
            }

            impl<__WorthT> #same_ty_trait<__WorthT> for __WorthT {
                fn __worth_exact(self) -> __WorthT {
                    self
                }
            }

            #[allow(dead_code)]
            fn #encode_lit_fn<#lit_field_ty, #lit_val_ty>(
                _: &#lit_field_ty,
                #lit_val_local: #lit_val_ty,
            ) -> ::core::result::Result<
                #aschema::ApplicationEncodedScalarValue<<#lit_field_ty as #frag::RecordSelection>::Binding>,
                #aschema::ApplicationValueEncodeDenial,
            >
            where
                #lit_field_ty: #frag::RecordSelection,
                #lit_field_ty::Binding: #aschema::ApplicationReadableScalarValueBinding,
                #lit_val_ty: #same_ty_trait<<<#lit_field_ty as #frag::RecordSelection>::Binding as #aschema::ApplicationScalarValueBinding>::Value>,
            {
                #aschema::ApplicationEncodedScalarValue::<<#lit_field_ty as #frag::RecordSelection>::Binding>::try_new(
                    <#lit_val_ty as #same_ty_trait<_>>::__worth_exact(#lit_val_local),
                )
            }
        }
    });

    Some(quote! {
        const _: () = {
            #encode_lit_def

            const _: () = {
                #[allow(dead_code, non_snake_case)]
                fn #shape_local() {}
                #[allow(dead_code, non_snake_case)]
                fn #builder_local() {}
                #[allow(dead_code, non_snake_case)]
                fn #clauses_local() {}
                #[allow(dead_code, non_snake_case)]
                fn #related_local() {}
                #[allow(dead_code, non_snake_case)]
                fn #lit_bind_local() {}

                #registration
                impl #parameters #query #arguments #constraints {
                    #default_definition

                    /// Builds the query definition with an explicit result shape and
                    /// the query's declared defaults, parameters, and predicates.
                    #[allow(dead_code)]
                    #vis fn definition_with(
                        #shape_local: #aq::TypedApplicationQueryResultShape<
                            #schema,
                            Self,
                            #root,
                            #result_val,
                            #result,
                        >,
                    ) -> #aq::ApplicationQueryDefinitionBuilder<
                        #schema,
                        Self,
                        #param_val,
                        #result_val,
                        #scope_entity,
                    > {
                        #[allow(unused_mut)]
                        let mut #builder_local = #aq::ApplicationQueryDefinitionBuilder::declare(Self::reference())
                            .root(#aschema::ApplicationEntityRef::from_schema_identifier(
                                <#root as #frag::Entity>::NAME,
                            ))
                            .scope(#aschema::ApplicationEntityRef::from_schema_identifier(
                                <#scope_entity as #frag::Entity>::NAME,
                            ))
                            .result_shape(#shape_local)
                            .cardinality(#cardinality)
                            .disclosure(#disclosure)
                            .basis_support(#basis)
                            .lanes(#lanes)
                            #auth
                            #live_step
                            #governed_steps
                            #(#params)*
                            #managed_index_step
                            #(#root_path_steps)*
                            #(#structured_eq_steps)*;
                        #root_filter_block
                        #(#related_blocks)*
                        #builder_local #(#order_steps)*
                    }
                }
            };
        };
    })
}

/// With `disclose_by = value`: govern the scope key's internal use and every
/// result field and relation slot by `value` (evaluated once per step).
fn governed_disclosure_steps(
    decl_spec: &QueryDeclaration,
    disclose_by: Option<&syn::Expr>,
) -> Option<TokenStream> {
    let value = disclose_by?;
    let any = quote!(::worth_query_decl::facade::application_query::ApplicationQueryInfluenceContract::permit_all());
    let (_, column) = decl_spec.scope.selected_column();
    Some(quote! {
        .use_field_by(#column, #value, #any)
        .disclose_result_by(#value, #any)
    })
}
