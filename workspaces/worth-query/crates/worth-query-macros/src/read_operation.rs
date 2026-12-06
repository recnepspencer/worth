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
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let marker = header.companion(name);
    let (parameters, arguments, constraints) = header.split();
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
            type Mode = #model::PrincipalOnly;
        }
        impl #parameters #name #arguments #constraints {
            pub const fn reference() -> #model::ApplicationOperationRef<#schema, Self, ()> {
                #model::ApplicationOperationRef::from_declaration()
            }
        }
        #decl::worth_query_operation!(@generic_action []
            ([#parameters] [#constraints] [#name #arguments]) [#schema];
            access { #access principal_only: []; }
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
                Ok(schema.declared_operation(
                    Self::reference().definition().no_external_effect().no_aftermath().finish(),
                ))
            }
        }
    }
}
