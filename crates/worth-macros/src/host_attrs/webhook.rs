//! A webhook action has one user handler. Ingress owns verification,
//! deduplication, cursor advancement and optional quarantine.
use crate::attr::Attrs;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident, ItemFn, Result};

pub(super) fn emit(
    mut attrs: Attrs,
    mut hook: Attrs,
    action: Ident,
    func: ItemFn,
) -> Result<TokenStream> {
    let vis = &func.vis;
    let handler = &func.sig.ident;
    let [draft, event] = func.sig.inputs.iter().collect::<Vec<_>>()[..] else {
        return Err(Error::new(
            handler.span(),
            "a webhook receives a draft and a borrowed event",
        ));
    };
    let program = super::action::infer_draft_program(super::fn_arg_type(draft)?)?;
    let event = super::strip_ref(super::fn_arg_type(event)?);
    let ty = hook.required("as", "webhook")?.path()?.clone();
    let provider = hook.required("provider", "webhook")?.str()?;
    let destination = hook.required("destination", "webhook")?.int::<u64>()?;
    let operation = hook.required("operation", "webhook")?.int::<u64>()?;
    let purpose = hook.required("purpose", "webhook")?.path()?.clone();
    let (mode, admit, basis) = if let Some(entry) = hook.take("staged")? {
        let policy = entry.path()?;
        (
            quote!(::worth_jobs::AdmissionMode::StagingBranch(#policy)),
            quote!(::worth_jobs::admit_staged),
            quote!(basis = reviewed,),
        )
    } else {
        (
            quote!(::worth_jobs::AdmissionMode::Direct),
            quote!(::worth_jobs::admit_direct),
            quote!(),
        )
    };
    hook.finish("as, provider, destination, operation, purpose, staged")?;
    let mut sequence = attrs.group("sequence")?.ok_or_else(|| {
        Error::new(
            handler.span(),
            "add sequence(subject(id), seq=revision) to order this webhook",
        )
    })?;
    let fields = sequence.required("subject", "sequence")?.names()?;
    if fields.is_empty() {
        return Err(Error::new(
            handler.span(),
            "name at least one subject field in sequence(subject(...))",
        ));
    }
    let seq = sequence.required("seq", "sequence")?.path()?.clone();
    sequence.finish("subject(...), seq")?;
    let writes = attrs.required("writes", "webhook")?.names()?;
    let raw = attrs.into_tokens();
    let entry = quote::format_ident!("__worth_deliver_{}", handler);
    Ok(quote! {
        #func
        #[::worth_query_host::action(as=#action, #basis #raw,writes(#(#writes,)* ::worth_jobs::WebhookInbox,::worth_jobs::ExternalCursor,::worth_jobs::WebhookReply))]
        #vis fn #entry(draft:&mut ::worth_query_host::Draft<'_,#program,#action>,delivery: ::worth_jobs::WebhookDelivery)->Result<::worth_jobs::InboxKey,::worth_jobs::Error>{
            #admit::<#ty>(draft,delivery)
        }
        #vis struct #ty;
        impl ::worth_jobs::WorthWebhook for #ty {
            type Program=#program;
            type Event=#event;
            type Admit=#action;
            const PROVIDER:&'static str=#provider;
            const DESTINATION:u64=#destination;
            const OPERATION:u64=#operation;
            const PURPOSE: ::worth_query_decl::PurposeId=#purpose;
            const ADMISSION: ::worth_jobs::AdmissionMode=#mode;
            const ORDER: ::worth_jobs::OutOfOrderPolicy=::worth_jobs::OutOfOrderPolicy::IgnoreStale;
            fn action(delivery: ::worth_jobs::WebhookDelivery)->Self::Admit {#action{delivery}}
            fn version(event:&Self::Event)->::worth_jobs::ExternalVersion{
                let mut subject=Vec::new();
                #(subject.extend_from_slice(&event.#fields.to_be_bytes());)*
                ::worth_jobs::ExternalVersion{ subject,seq:event.#seq }
            }
            fn admit(draft:&mut ::worth_query_host::Draft<'_,#program,#action>,event:&Self::Event)->Result<(),::worth_jobs::Error>{
                #handler(draft,event)
            }
        }
    })
}
