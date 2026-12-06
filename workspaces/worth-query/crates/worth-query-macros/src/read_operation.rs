//! The read-only operation a derive declares beside the type it lowers.
use crate::facade_paths::declaration;
use crate::grammar::Header;
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::Type;

/// Declares operation `name`, authorized by the principal alone, observing
/// exactly what `access` names.
pub(crate) fn emit(
    header: &Header<'_>,
    name: &Ident,
    schema: &Type,
    access: &TokenStream,
) -> TokenStream {
    emit_authorized(header, name, schema, access, &[], TokenStream::new())
}

/// Declares the read operation with its typed ability requirements, if any.
pub(crate) fn emit_authorized(
    header: &Header<'_>,
    name: &Ident,
    schema: &Type,
    access: &TokenStream,
    abilities: &[Type],
    scope_registration: TokenStream,
) -> TokenStream {
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let marker = header.companion(name);
    let (parameters, arguments, constraints) = header.split();
    let (mode, authorization) = if abilities.is_empty() {
        (quote!(#model::PrincipalOnly), quote!(principal_only: [];))
    } else {
        (
            quote!(#model::RequiresAbilities<(#(#abilities,)*)>),
            quote!(requires_abilities: [#(#abilities),*];),
        )
    };
    quote! {
        #marker
        impl #parameters #model::ApplicationOperationMarkerIdentity<#schema>
            for #name #arguments #constraints
        {
            type InputBinding = #model::UnitApplicationValueBinding;
            const IDENTIFIER: &'static str = stringify!(#name);
        }
        impl #parameters #model::ApplicationOperationAuthorization<#schema>
            for #name #arguments #constraints
        {
            type Mode = #mode;
        }
        impl #parameters #name #arguments #constraints {
            pub const fn reference() -> #model::ApplicationOperationRef<#schema, Self, ()> {
                #model::ApplicationOperationRef::from_declaration()
            }
        }
        #decl::worth_query_operation!(@generic_action []
            ([#parameters] [#constraints] [#name #arguments]) [#schema];
            access { #access #authorization }
        );
        impl #parameters #model::fragment::Registration<#schema>
            for #name #arguments #constraints
        {
            fn register(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> ::core::result::Result<
                #model::ApplicationSchemaDeclarationBuilder<#schema>,
                #model::ApplicationSchemaDeclarationDenial,
            > {
                #scope_registration
                Ok(schema.declared_operation(
                    Self::reference().definition().no_external_effect().no_aftermath().finish(),
                ))
            }
        }
    }
}
