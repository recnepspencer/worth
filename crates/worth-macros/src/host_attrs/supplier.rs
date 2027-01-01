//! Lower supplier declarations to the ordinary answer row and dispatch contract.
use crate::attr::Attrs;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident, Path, Result, Type, Visibility};

fn path(attrs: &mut Attrs, key: &str) -> Result<Path> {
    Ok(attrs.required(key, "supplier")?.path()?.clone())
}

pub(super) fn emit(
    attrs: &mut Attrs,
    vis: &Visibility,
    q: &Ident,
    program: &Type,
) -> Result<TokenStream> {
    let Some(entry) = attrs.take("answered_by")? else {
        return Ok(TokenStream::new());
    };
    let expr = entry.expr()?;
    let mut nested = Attrs::parse(&[syn::parse_quote!(#[worth(#expr)])], entry.span())?;
    let worker = nested.has("worker");
    let mut spec = nested
        .group(if worker { "worker" } else { "person" })?
        .ok_or_else(|| Error::new(entry.span(), "use answered_by = person(...) or worker(...)"))?;
    nested.finish("worker(...) or person(...)")?;
    let subject = path(attrs, "about")?;
    let row = path(&mut spec, "row")?;
    let value = path(&mut spec, "value")?;
    let field = path(&mut spec, "field")?;
    let name = spec.required("name", "answer row")?.str()?;
    let reference = quote!(::worth_query_decl::EntityRef<#subject>);
    let receipt = quote!(::worth_query_decl::EntityRef<#row>);
    let mut extra = TokenStream::new();
    let (supplier, request, output, refusal, body) = if worker {
        let job = path(&mut spec, "job")?;
        let dest = spec.required("destination", "worker")?.int::<u64>()?;
        let op = spec.required("operation", "worker")?.int::<u64>()?;
        let purpose = path(&mut spec, "purpose")?;
        let limits = spec
            .take("limits")?
            .map(|e| e.path().cloned())
            .transpose()?
            .map(|l| quote!(const LIMITS: ::worth_jobs::JobLimits=#l;));
        let mut lands = attrs
            .group("lands")?
            .unwrap_or_else(|| Attrs::empty(entry.span()));
        let staging = lands
            .take("staged")?
            .map(|e| e.path().cloned())
            .transpose()?;
        let admission = staging.map_or_else(
            || quote!(::worth_jobs::AdmissionMode::Direct),
            |policy| quote!(::worth_jobs::AdmissionMode::StagingBranch(#policy)),
        );
        let lane = |id: &Path, operation: u64, admit: TokenStream| {
            quote! {
                #vis struct #id;
                impl ::worth_jobs::WorthJob for #id {
                    const DESTINATION:u64=#dest;
                    const OPERATION:u64=#operation;
                    const PURPOSE: ::worth_query_decl::PurposeId=#purpose;
                    const ADMISSION: ::worth_jobs::AdmissionMode=#admit;
                    #limits
                    type Answer=#row;
                }
            }
        };
        extra.extend(lane(&job, op, admission));
        let (request, prepare, dispatch) = if lands.has("direct") {
            let other = path(&mut lands, "direct")?;
            let second = lands.required("operation", "direct lane")?.int::<u64>()?;
            extra.extend(lane(
                &other,
                second,
                quote!(::worth_jobs::AdmissionMode::Direct),
            ));
            (
                quote!((#reference,::worth_jobs::JobOptions,bool)),
                quote!(let (subject,options,direct)=input;),
                quote!(if direct {dispatcher.dispatch::<#other>(draft,&asked,options)?}else{dispatcher.dispatch::<#job>(draft,&asked,options)?}),
            )
        } else {
            let lease = attrs.required("lease", "worker")?.str()?;
            let seconds = lease
                .strip_suffix('s')
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| (1..=900).contains(n))
                .ok_or_else(|| Error::new(entry.span(), "lease must be 1s through 900s"))?;
            let attempts = attrs.required("attempts", "worker")?.int::<u32>()?;
            if attempts == 0 {
                return Err(Error::new(entry.span(), "set attempts to at least 1"));
            }
            let (request, bind) = if spec.has("agent") {
                let agent = path(&mut spec, "agent")?;
                (
                    reference.clone(),
                    quote!(let subject=input;let authority=::worth_jobs::JobAuthority::Workload(#agent);),
                )
            } else {
                (
                    quote!((#reference,::worth_jobs::JobAuthority)),
                    quote!(let (subject,authority)=input;),
                )
            };
            (
                request,
                quote!(#bind let options=::worth_jobs::JobOptions{authority,timeout: ::std::time::Duration::from_secs(#seconds),max_attempts:#attempts,deadline: ::core::option::Option::None};),
                quote!(dispatcher.dispatch::<#job>(draft,&asked,options)?),
            )
        };
        lands.finish("staged, direct, operation")?;
        if let Some(mut parts) = attrs.group("parts")? {
            let part = path(&mut parts, "row")?;
            let layout = path(&mut parts, "layout")?;
            parts.finish("row, layout")?;
            extra.extend(quote!{
                impl ::worth_jobs::FamilyAnswer for #row {
                    type Part=#part;
                    fn layout(input:&::worth_query_decl::lowering::QuestionOf<Self>)->Result<Vec<::worth_jobs::PartLayout<Self::Part>>,::worth_query_decl::Error>{#layout(input)}
                }
            });
        }
        (
            quote!(job),
            request,
            quote!((#receipt,::worth_jobs::JobId)),
            quote!(::worth_jobs::Error),
            quote! {
                #prepare
                let dispatcher=<#program as ::worth_query_decl::lowering::HasResource<::worth_jobs::JobDispatcher<#program>>>::get_resource(resources);
                let asked=draft.request_answer::<#q>(subject)?;
                let id=#dispatch;
                Ok((asked.row(),id))
            },
        )
    } else {
        (
            quote!(person),
            reference,
            receipt,
            quote!(::worth_query_host::Error),
            quote!(Ok(draft.request_answer::<#q>(input)?.row())),
        )
    };
    spec.finish("row, name, field, value, job, destination, operation, purpose, limits, agent")?;
    Ok(quote! {
        #[::worth_query_decl::entity(name=#name,answers=#q)]
        #vis struct #row {
            pub #field: ::worth_query_decl::EntityRef<#subject>,
            #[worth(evidence)] pub asked: ::worth_query_decl::EvidenceRef<#q>,
            #[worth(answer=#supplier)] pub answer: Option<#value>,
        }
        #extra
        impl ::worth_query_decl::lowering::WriteTarget for #q {type Row=#row;}
        impl<W: ::worth_query_decl::lowering::WorthAction + ::worth_query_decl::lowering::Writes<#q>> ::worth_query_host::SuppliedQuestion<#program,W> for #q {
            type Request=#request;
            type Receipt=#output;
            type Refusal=#refusal;
            fn request(draft:&mut ::worth_query_host::Draft<'_,#program,W>,resources:&<#program as ::worth_query_decl::lowering::ProgramScope>::Resources,input:Self::Request)->Result<Self::Receipt,Self::Refusal>{
                let _=resources;
                #body
            }
        }
    })
}
