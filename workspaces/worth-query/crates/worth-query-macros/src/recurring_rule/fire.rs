//! Splices application callbacks into the temporal invoker's two phases.
use super::RecurringRule;
use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{parenthesized, Path, Token, Type};

pub(super) struct Preparation {
    handler: Path,
    decision: Type,
}

impl Preparation {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let content;
        parenthesized!(content in meta.input);
        let handler = content.parse()?;
        content.parse::<Token![,]>()?;
        let decision = content.parse()?;
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
        if !content.is_empty() {
            return Err(content.error("expected prepare_fire(path, Decision)"));
        }
        Ok(Self { handler, decision })
    }
}

pub(super) struct Fire {
    pub projection: TokenStream,
    pub prepare: TokenStream,
    pub unpack: TokenStream,
    pub apply: TokenStream,
}

pub(super) fn emit(
    rule: &RecurringRule,
    temporal: &TokenStream,
    kind: &TokenStream,
    target: TokenStream,
) -> Fire {
    let mut projection = target.clone();
    let mut prepare = quote!(reader.mutation_target(&firing).map_err(refused));
    let mut unpack = TokenStream::new();
    let mut decision_arg = TokenStream::new();
    if let Some(Preparation { handler, decision }) = &rule.prepare_fire {
        projection = quote!((#target, #decision));
        prepare = quote! {
            let decision = #handler(#temporal::WorthQueryRecurringFire::new(input), &firing, reader)
                .map_err(|cause| #temporal::recurring_invocation_failure(
                    #kind::ProjectionRejected, cause,
                ))?;
            let target = reader.mutation_target(&firing).map_err(refused)?;
            ::core::result::Result::Ok((target, decision))
        };
        unpack = quote!(let (firing, decision) = firing;);
        decision_arg = quote!(decision,);
    }
    let fired_count = rule.column("fired_count");
    let advance = quote! {
        effects
            .write_field(&firing, #fired_count, input.fired_count.saturating_add(1))
            .map_err(|cause| {
                #temporal::recurring_invocation_failure(#kind::InvocationRejected, cause)
            })
    };
    let apply = if let Some(handler) = &rule.on_fire {
        quote! {
            #handler(#temporal::WorthQueryRecurringFire::new(&input), &firing, #decision_arg effects)
                .map_err(|cause| #temporal::recurring_invocation_failure(
                    #kind::InvocationRejected, cause,
                ))?;
            #advance
        }
    } else {
        advance
    };
    Fire {
        projection,
        prepare,
        unpack,
        apply,
    }
}
