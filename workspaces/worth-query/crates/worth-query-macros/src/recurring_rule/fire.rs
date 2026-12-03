//! Splices application callbacks into the temporal invoker's two phases.
use super::RecurringRule;
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{parenthesized, Ident, Path, Token, Type};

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

pub(super) struct FireLocals {
    pub(super) input: Ident,
    pub(super) reader: Ident,
    pub(super) firing: Ident,
    pub(super) refused: Ident,
    pub(super) effects: Ident,
}

impl FireLocals {
    pub(super) fn new() -> Self {
        let span = Span::mixed_site();
        Self {
            input: Ident::new("__worth_input", span),
            reader: Ident::new("__worth_reader", span),
            firing: Ident::new("__worth_firing", span),
            refused: Ident::new("__worth_refused", span),
            effects: Ident::new("__worth_effects", span),
        }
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
    target_type: TokenStream,
    locals: &FireLocals,
) -> Fire {
    let FireLocals {
        input,
        reader,
        firing,
        refused,
        effects,
    } = locals;
    let span = Span::mixed_site();
    let decision_local = Ident::new("__worth_decision", span);
    let target = Ident::new("__worth_target", span);
    let mut projection = target_type.clone();
    let mut prepare = quote!(#reader.mutation_target(&#firing).map_err(#refused));
    let mut unpack = TokenStream::new();
    let mut decision_arg = TokenStream::new();
    if let Some(Preparation { handler, decision }) = &rule.prepare_fire {
        projection = quote!((#target_type, #decision));
        prepare = quote! {
            let #decision_local = #handler(#temporal::WorthQueryRecurringFire::new(#input), &#firing, #reader)
                .map_err(|cause| #temporal::recurring_fire_invocation_failure(
                    #kind::ProjectionRejected, cause,
                ))?;
            let #target = #reader.mutation_target(&#firing).map_err(#refused)?;
            ::core::result::Result::Ok((#target, #decision_local))
        };
        unpack = quote!(let (#firing, #decision_local) = #firing;);
        decision_arg = quote!(#decision_local,);
    }
    let fired_count = rule.column("fired_count");
    let advance = quote! {
        #effects
            .write_field(&#firing, #fired_count, #input.fired_count.saturating_add(1))
            .map_err(|cause| {
                #temporal::recurring_invocation_failure(#kind::InvocationRejected, cause)
            })
    };
    let apply = if let Some(handler) = &rule.on_fire {
        quote! {
            #handler(#temporal::WorthQueryRecurringFire::new(&#input), &#firing, #decision_arg #effects)
                .map_err(|cause| #temporal::recurring_fire_invocation_failure(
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
