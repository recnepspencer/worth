//! Inline entity field laws:
//! - `#[worth(fk(on_delete = block | cascade | unlink, target_ability = ..., cross_context, name = "...", handle = ...))]`
//! - `#[worth(rank(group = Membership, along(Precedes, ...)))]`

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Error, GenericArgument, Ident, PathArguments, Result, Type, Visibility};

use crate::ability_expr::ability;
use crate::attr::{Attrs, Value};
use crate::fields::{constant, persisted, Field};

pub(crate) struct InlineFks {
    pub(crate) items: TokenStream,
    pub(crate) relations: Vec<TokenStream>,
    pub(crate) writes: Vec<TokenStream>,
}

impl InlineFks {
    pub(crate) fn entity_builder(&self) -> TokenStream {
        if self.relations.is_empty() {
            return TokenStream::new();
        }
        let rels = &self.relations;
        quote!(.inline_relations(&[#(#rels),*]))
    }
}

/// Extract `Target` from `EntityRef<Target>` or `Option<EntityRef<Target>>`.
fn entity_ref_target(ty: &Type) -> Option<Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let last = path.path.segments.last()?;
    if last.ident == "Option" {
        let PathArguments::AngleBracketed(args) = &last.arguments else {
            return None;
        };
        let Some(GenericArgument::Type(inner)) = args.args.first() else {
            return None;
        };
        return entity_ref_target(inner);
    }
    if last.ident != "EntityRef" && last.ident != "Ref" {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    let Some(GenericArgument::Type(target)) = args.args.first() else {
        return None;
    };
    Some(target.clone())
}

pub(crate) fn take_fks(
    entity: &Ident,
    vis: &Visibility,
    row_name: &str,
    fields: &mut [Field],
) -> Result<InlineFks> {
    let mut out = InlineFks {
        items: TokenStream::new(),
        relations: Vec::new(),
        writes: Vec::new(),
    };
    for field in fields.iter_mut() {
        let Some(entry) = field.attrs.take("fk")? else {
            continue;
        };
        if field.attrs.has("link") {
            return Err(Error::new(
                entry.span(),
                "a field uses either `fk(...)` or `link = Relation`, not both",
            ));
        }
        let target = entity_ref_target(&field.ty).ok_or_else(|| {
            Error::new(
                field.ty.span(),
                "`fk(...)` requires an `EntityRef<Target>` or `Option<EntityRef<Target>>` field",
            )
        })?;
        let span = entry.span();
        let mut fk_attrs = if matches!(entry.value, Value::Flag) {
            Attrs::empty(span)
        } else if let Value::List(entries) = entry.value {
            let mut a = Attrs::empty(span);
            for e in entries {
                a.restore(e);
            }
            a
        } else {
            return Err(Error::new(
                entry.span(),
                "write `#[worth(fk(on_delete = block))]` or `#[worth(fk)]`",
            ));
        };
        let field_name = persisted(&field.ident);
        let rel_name = match fk_attrs.take("name")? {
            Some(e) => e.str()?,
            None => format!("{row_name}.{field_name}"),
        };
        let (rel_ident, rel_vis) = match fk_attrs.take("handle")? {
            Some(e) => {
                let id = e
                    .path()?
                    .get_ident()
                    .cloned()
                    .ok_or_else(|| Error::new(e.span(), "handle must be a single type name"))?;
                (id, vis.clone())
            }
            None => (
                format_ident!(
                    "__WorthFk_{}_{}",
                    entity,
                    field_name,
                    span = field.ident.span()
                ),
                vis.clone(),
            ),
        };
        let mut laws = vec![quote!(
            ::worth_query_decl::lowering::GraphLaw::Cardinality {
                max_out: ::core::option::Option::Some(1),
                max_in: ::core::option::Option::None,
            }
        )];
        let mut governance = TokenStream::new();
        if let Some(e) = fk_attrs.take("on_delete")? {
            let rule = match e.word()?.as_str() {
                "block" => quote!(Block),
                "cascade" => quote!(Cascade),
                "detach" | "unlink" => quote!(Detach),
                _ => {
                    return Err(Error::new(
                        e.span(),
                        "on_delete is `block`, `cascade` or `detach`",
                    ))
                }
            };
            laws.push(quote!(::worth_query_decl::lowering::GraphLaw::OnDelete(
                ::worth_query_decl::lowering::DeleteRule::#rule
            )));
        }
        if let Some(e) = fk_attrs.take("target_ability")? {
            let ab = ability(e.path()?)?;
            governance.extend(quote!(.requires_on_target(#ab)));
        }
        if fk_attrs.flag("cross_context")? {
            laws.push(quote!(::worth_query_decl::lowering::GraphLaw::CrossContext));
        }
        if let Some(entry) = fk_attrs.take("inverse")? {
            let inverse = entry
                .path()?
                .get_ident()
                .cloned()
                .ok_or_else(|| Error::new(entry.span(), "inverse names one cursor method"))?;
            let Type::Path(path) = &target else {
                return Err(Error::new(target.span(), "expected a named entity"));
            };
            let mut parent = path.path.clone();
            let segment = parent
                .segments
                .last_mut()
                .ok_or_else(|| Error::new(target.span(), "expected a named entity"))?;
            segment.ident = format_ident!("{}Cursor", segment.ident);
            out.items.extend(quote! {
                impl<'r> #parent<'r> {
                    #rel_vis fn #inverse(self)->::worth_query_host::ChildrenOf<'r,#rel_ident>{
                        self.0.children::<#rel_ident>()
                    }
                }
            });
        }
        fk_attrs.finish("name, handle, inverse, on_delete, target_ability, cross_context")?;

        out.items.extend(quote! {
            #[allow(non_camel_case_types)]
            #[doc(hidden)]
            #rel_vis struct #rel_ident;
            impl ::worth_query_decl::lowering::WorthRow for #rel_ident {
                type Kind = ();
                const ROW_NAME: &'static str = #rel_name;
                const VERSION: u16 = 1;
                const FIELDS: &'static [::worth_query_decl::lowering::FieldDecl] = &[];
                fn into_slots(self) -> ::core::result::Result<::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>>, ::worth_query_decl::Error> {
                    ::core::result::Result::Ok(::std::vec::Vec::new())
                }
                fn from_slots(slots: &[::core::option::Option<::worth_query_decl::lowering::Value>]) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                    let _ = ::worth_query_decl::lowering::RowSlots::admit::<Self>(slots)?;
                    ::core::result::Result::Ok(Self)
                }
            }
            impl ::worth_query_decl::__macro::__Emission for #rel_ident {
                type Allowed = ::worth_query_decl::lowering::Openness<false>;
            }
            impl ::worth_query_decl::lowering::WorthRelation for #rel_ident {
                type From = #entity;
                type To = #target;
                const RELATION: ::worth_query_decl::lowering::RelationDecl =
                    ::worth_query_decl::lowering::RelationDecl::new(
                        #rel_name,
                        1,
                        <#entity as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                        <#target as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                    )
                    .typed::<Self>()
                    .laws(&[#(#laws),*])
                    #governance;
            }
            impl ::worth_query_decl::__macro::InlineRelationOf<#entity> for #rel_ident {}
            impl<P> ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Relation> for #rel_ident
            where
                #entity: ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>,
            {
                type Part = <#entity as ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>>::Part;
                type At = <#entity as ::worth_query_decl::__macro::ListedIn<P, ::worth_query_decl::lowering::Entity>>::At;
            }
        });
        out.relations
            .push(quote!(<#rel_ident as ::worth_query_decl::lowering::WorthRelation>::RELATION));
        out.writes
            .push(quote!(::worth_query_decl::lowering::ActionWrite::Row(#rel_name)));
        field.fk_link = Some(quote!(#rel_ident));
    }
    Ok(out)
}

pub(crate) fn take_ranks(entity: &Ident, fields: &mut [Field]) -> Result<TokenStream> {
    let mut ranks = Vec::new();
    for field in fields.iter_mut() {
        let Some(entry) = field.attrs.take("rank")? else {
            continue;
        };
        let span = entry.span();
        let mut rank_attrs = if let Value::List(entries) = entry.value {
            let mut a = Attrs::empty(span);
            for e in entries {
                a.restore(e);
            }
            a
        } else {
            return Err(Error::new(
                entry.span(),
                "write `#[worth(rank(group = Membership, along(Precedes)))]`",
            ));
        };
        let group = rank_attrs
            .required("group", "a topological rank")?
            .path()?
            .clone();
        let along = rank_attrs
            .required("along", "a topological rank")?
            .names()?;
        rank_attrs.finish("group, along(..)")?;
        let field_const = constant(&field.ident);
        ranks.push(quote! {
            ::worth_query_decl::lowering::TopologicalRank::new(
                <#entity>::#field_const,
                &<#group as ::worth_query_decl::lowering::WorthRelation>::RELATION,
                &[#(<#along as ::worth_query_decl::lowering::WorthRelation>::RELATION),*],
            )
        });
    }
    if ranks.is_empty() {
        Ok(TokenStream::new())
    } else {
        Ok(quote!(.topological_ranks(&[#(#ranks),*])))
    }
}
