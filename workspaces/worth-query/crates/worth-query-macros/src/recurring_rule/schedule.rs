//! Generates the application action handler for creating and updating rule rows.
use super::RecurringRule;
use crate::facade_paths::{declaration, host};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{parenthesized, Ident, Token, Type};

pub(super) struct Schedule {
    binding: Type,
    handler: Ident,
}

impl Schedule {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let content;
        parenthesized!(content in meta.input);
        let binding = content.parse()?;
        content.parse::<Token![=>]>()?;
        let handler = content.parse()?;
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
        if !content.is_empty() {
            return Err(content.error("expected schedule(Binding => Handler)"));
        }
        Ok(Self { binding, handler })
    }

    pub(super) fn emit(&self, rule: &RecurringRule) -> TokenStream {
        let Self { binding, handler } = self;
        let RecurringRule {
            visibility,
            schema,
            entity,
            link,
            hub,
            ..
        } = rule;
        let (decl, host) = (declaration(), host());
        let graph = quote!(#host::primary_graph);
        let temporal = quote!(#host::temporal_contribution);
        let mutation =
            quote!(<#binding as #decl::application_operation::ApplicationMutationBinding<#schema>>);
        let decision_type =
            quote!(#temporal::WorthQueryRecurringScheduleDecision<#schema, #entity>);
        let failure = quote!(#graph::HandlerFailure<#mutation::Denial>);
        let execution = quote!(#graph::HandlerExecutionDenial);
        let refusal = quote!(#temporal::WorthQueryRecurringRuleRefusal);
        let [id, revision, fired_count, gate] =
            ["rule_id", "revision", "fired_count", "gate"].map(|field| rule.column(field));
        let schedule_fields = ["due_ns", "interval_ns", "max_fires", "lifecycle"];
        let columns = schedule_fields.map(|field| rule.column(field));
        let fields = schedule_fields.map(|field| Ident::new(field, Span::call_site()));
        let [input, reader, writer, decision, hub_target, existing, row, target, next, key] = [
            "input", "reader", "writer", "decision", "hub", "existing", "row", "target", "next",
            "key",
        ]
        .map(|name| Ident::new(&format!("__worth_{name}"), Span::mixed_site()));
        let ready = quote!(#temporal::WorthQueryRecurringGate::Ready);

        quote! {
            /// Creates or updates one recurring rule under the hub.
            #visibility struct #handler;

            impl #graph::OperationHandler<#schema, #binding> for #handler {
                fn decide(
                    &self,
                    #input: &#mutation::Input,
                    #reader: &mut #graph::DecisionReader<'_, '_, '_, #schema, #binding>,
                ) -> ::core::result::Result<#decision_type, #failure> {
                    if #input.rule_id == #hub {
                        return ::core::result::Result::Err(
                            #execution::new(#refusal::HubRuleIdentifier).into(),
                        );
                    }
                    let #key = <#decision_type>::rule_key(&#input.rule_id)
                        .map_err(#execution::new)?;
                    if #input.lifecycle == #temporal::WorthQueryRecurringLifecycle::Hub {
                        return ::core::result::Result::Err(
                            #execution::new(#refusal::HubLifecycle).into(),
                        );
                    }
                    let #hub_target = #reader.resolve_entity(#id, ::std::string::String::from(#hub))?;
                    let #hub_target = #reader.mutation_target(&#hub_target)?;
                    let #existing = match #reader.resolve_optional_entity(
                        #id, ::core::clone::Clone::clone(&#input.rule_id),
                    )? {
                        ::core::option::Option::Some(#row) => {
                            let #next = #reader.field(&#row, #revision)?.unwrap_or_default()
                                .checked_add(1)
                                .ok_or_else(|| #execution::new(#refusal::RevisionExhausted))?;
                            ::core::option::Option::Some((#reader.write_target(&#row)?, #next))
                        }
                        ::core::option::Option::None => ::core::option::Option::None,
                    };
                    ::core::result::Result::Ok(#temporal::WorthQueryRecurringScheduleDecision {
                        hub: #hub_target,
                        key: #key,
                        existing: #existing,
                    })
                }

                fn build_candidate(
                    &self,
                    #input: &#mutation::Input,
                    #decision: #decision_type,
                    #writer: &mut #graph::CandidateWriter<'_, #schema, #binding>,
                ) -> ::core::result::Result<(), #failure> {
                    if let ::core::option::Option::Some((#target, #next)) = #decision.existing {
                        let #row = #writer.projected_entity(&#target)?;
                        #writer.write_field(&#row, #revision, #next)?;
                        #(#writer.write_field(&#row, #columns, #input.#fields)?;)*
                        #writer.write_field(&#row, #gate, #ready)?;
                        return ::core::result::Result::Ok(());
                    }
                    let #hub_target = #writer.projected_entity(&#decision.hub)?;
                    let #row = #writer.create_entity_in_context(
                        &#hub_target, <#entity>::reference(), #decision.key,
                    )?;
                    #writer.initialize_field(&#row, #id, ::core::clone::Clone::clone(&#input.rule_id))?;
                    #writer.initialize_field(&#row, #revision, 1_u64)?;
                    #writer.initialize_field(&#row, #fired_count, 0_u64)?;
                    #(#writer.initialize_field(&#row, #columns, #input.#fields)?;)*
                    #writer.initialize_field(&#row, #gate, #ready)?;
                    #writer.link(
                        <#link>::reference(),
                        ::std::format!("recurrence:{}", #input.rule_id),
                        &#hub_target,
                        &#row,
                    )?;
                    ::core::result::Result::Ok(())
                }
            }
        }
    }
}
