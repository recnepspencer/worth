//! `#[derive(WorthProducer)]`: a derived node with a declared evaluation
//! class, read set, optional memo footprint and coupled required outputs.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::named_fields;

const KEYS: &str = "producer, version, evaluation, output, case, refusal, reads(..), labels(..), linked(Relation, Target::FIELD), linked(Relation, Back, Source::FIELD), linked_keyed(Relation, Child::FIELD), emits(..), memo(..), required, rank, owner, footprint, reads_earlier(..), uses(..), uses_earlier(..), departing, coupled(..), reproducibility, require_fresh_occurrence";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "producer")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a producer is a unit struct; its inputs are the rows it reads",
        ));
    }
    let name = attrs.name("producer", "acme.daily_totals")?;
    let version = attrs.version()?;
    if let Some(entry) = attrs.take("case")? {
        let output = entry.path()?;
        let ident = &input.ident;
        let evaluation = attrs.required("evaluation", "an approval case")?;
        let reads = attrs.optional_names("reads")?;
        if evaluation.word()? != "fresh" || !attrs.flag("required")? || reads.is_empty() {
            return Err(Error::new(
                entry.span(),
                "an approval case needs evaluation = fresh, required and nonempty reads(...)",
            ));
        }
        attrs.finish("producer, version, evaluation, required, reads(..), case")?;
        return Ok(quote! {
            impl ::worth_query_decl::ApprovalCase for #ident {
                type Output = #output;
                const NAME: &'static str = #name;
                const VERSION: u16 = #version;
                const READS: &'static [&'static str] = &[#(<#reads as ::worth_query_decl::WorthRow>::ROW_NAME),*];
            }
        });
    }
    let evaluation = match attrs.take("evaluation")? {
        None => {
            return Err(Error::new(
                attrs.span(),
                "a producer declares how its output relates to its inputs: add `evaluation = fresh` (a pure function of the current inputs; may be memoized), `evaluation = history_dependent` (depends on its previous output; materialized) or `evaluation = merge_only` (settles when branches merge)",
            ))
        }
        Some(entry) => {
            let evaluation = match entry.word()?.as_str() {
                "fresh" => quote!(Fresh),
                "history_dependent" => quote!(HistoryDependent),
                "merge_only" => quote!(MergeOnly),
                _ => return Err(Error::new(entry.span(), "evaluation is `fresh`, `history_dependent` or `merge_only`")),
            };
            if entry.word()? != "fresh" && attrs.has("memo") {
                return Err(Error::new(
                    entry.span(),
                    "only `evaluation = fresh` producers memoize: a history_dependent or merge_only output depends on more than its current inputs, so a memo keyed by its footprint would return stale results. Remove `memo(..)` or make the producer fresh",
                ));
            }
            if entry.word()? != "fresh" {
                for key in ["reproducibility", "require_fresh_occurrence"] {
                    if let Some(cached) = attrs.take(key)? {
                        return Err(Error::new(
                            cached.span(),
                            format!("`{key}` describes tier-two caching, which only `evaluation = fresh` producers reach; remove it or make the producer fresh"),
                        ));
                    }
                }
            }
            if entry.word()? == "merge_only" && attrs.has("required") {
                return Err(Error::new(
                    entry.span(),
                    "a merge_only producer settles when branches merge, so it cannot be `required` on every edit. Remove `required` or choose `fresh` or `history_dependent`",
                ));
            }
            evaluation
        }
    };
    let refusal = match attrs.take("refusal")? {
        Some(entry) => {
            let ty = entry.path()?;
            quote!(#ty)
        }
        None => quote!(::worth_query_decl::NoRefusal),
    };
    let output = match attrs.take("output")? {
        Some(entry) => entry.path()?.clone(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "a producer names its output: add `output = Type` (a WorthBinaryValue)",
            ))
        }
    };
    let reads = match attrs.take("reads")? {
        Some(entry) => entry.names()?,
        None => {
            return Err(Error::new(
                attrs.span(),
                "a producer declares what it reads: add `reads(Entity, ...)`",
            ))
        }
    };
    let earlier = attrs
        .take("reads_earlier")?
        .map(|e| e.names())
        .transpose()?
        .unwrap_or_default();
    let mut decl = quote! {
        ::worth_query_decl::ProducerDecl::new::<#output>(#name, #version, ::worth_query_decl::Evaluation::#evaluation)
            .reads(&[#(<#reads as ::worth_query_decl::WorthRow>::ROW_NAME,)* #(<#earlier as ::worth_query_decl::WorthRow>::ROW_NAME),*])
    };
    let labels = attrs.take("labels")?;
    let reads_labels = labels.is_some();
    if let Some(entry) = labels {
        let fields = entry.names()?;
        if fields.is_empty() || attrs.has("targets") {
            return Err(Error::new(
                entry.span(),
                "labels(Entity::FIELD) requires fields and cannot be combined with targets(...)",
            ));
        }
        decl.extend(quote!(.labels(&[#(#fields.id()),*])));
    }
    decl.extend(quote!{.__derived_output(const {
        use ::worth_query_decl::__DerivedFallback as _;
        ::worth_query_decl::__DerivedProbe::<#output>::STRUCTURAL
            && ::core::matches!(::worth_query_decl::__DerivedProbe::<#output>::LAYOUT.references, ::worth_query_decl::References::None)
    })});
    let mut linked = attrs.linked(true)?;
    for entry in attrs.take_all("linked_keyed") {
        let args = entry.names()?;
        let [relation, field] = args.as_slice() else {
            return Err(Error::new(
                entry.span(),
                "write linked_keyed(Relation, Child::FIELD)",
            ));
        };
        linked.push(
            quote!(::worth_query_decl::ProducerDecl::linked_keyed::<#relation, _, _, _>(#field)),
        );
    }
    decl.extend(quote!(.linked(&[#(#linked),*])));
    let check_memo = attrs.has("memo").then(|| {
        let name = &input.ident;
        quote! { const _: () = assert!(<#name as ::worth_query_decl::WorthProducer>::PRODUCER.undeclared_memo_field().is_none(), "memo field belongs to a row outside reads(...)"); }
    });
    if let Some(entry) = attrs.take("memo")? {
        let fields = entry.names()?;
        decl.extend(quote!(.memo(::worth_query_decl::MemoFootprint::new(&[#(#fields.id()),*]))));
    }
    if let Some(entry) = attrs.take("reproducibility")? {
        let posture = match entry.word()?.as_str() {
            "exact" => quote!(Exact),
            "seeded" => quote!(Seeded),
            "observational" => quote!(Observational),
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "reproducibility is `exact`, `seeded` or `observational`",
                ))
            }
        };
        decl.extend(quote!(.reproducibility(::worth_query_decl::Reproducibility::#posture)));
    }
    if attrs.flag("require_fresh_occurrence")? {
        decl.extend(quote!(.require_fresh_occurrence()));
    }
    if attrs.flag("required")? {
        decl.extend(quote!(.required()));
    }
    let ident = &input.ident;
    let ranked = attrs.has("rank") && attrs.has("owner");
    match (attrs.take("rank")?, attrs.take("owner")?) {
        (None, None) if earlier.is_empty() => {}
        (Some(rank), Some(owner)) => {
            let rank = rank.path()?;
            let owner = owner.path()?;
            decl.extend(quote!(.ranked(#rank, #owner)));
            if !earlier.is_empty() {
                decl.extend(quote!(.reads_earlier(&[#(<#earlier as ::worth_query_decl::WorthRow>::ROW_NAME),*])));
            }
        }
        _ => {
            return Err(Error::new(
                attrs.span(),
                "declare rank = Row::ORDER, owner = Row::OWNER together",
            ))
        }
    }
    let mut footprint = None;
    if let Some(entry) = attrs.take("footprint")? {
        if !ranked {
            return Err(Error::new(
                entry.span(),
                "a footprint requires rank and owner",
            ));
        }
        if let crate::attr::Value::GlobalBarrier(reason) = &entry.value {
            decl.extend(quote!(.global_barrier(#reason)));
        } else {
            let source = entry.path()?.clone();
            if source.is_ident(ident) {
                return Err(Error::new(
                    entry.span(),
                    "a footprint must come from an earlier producer",
                ));
            }
            footprint = Some(source);
        }
    }
    if attrs.flag("departing")? {
        decl.extend(quote!(.reads_departing()));
    }
    if let Some(entry) = attrs.take("uses_earlier")? {
        let inputs = entry.names()?;
        decl.extend(
            quote!(.uses_earlier(&[#(<#inputs as ::worth_query_decl::WorthProducer>::NAME),*])),
        );
    }
    if let Some(entry) = attrs.take("uses")? {
        let inputs = entry.names()?;
        decl.extend(quote!(.uses(&[#(<#inputs as ::worth_query_decl::WorthProducer>::NAME),*])));
    }
    if let Some(entry) = attrs.take("coupled")? {
        let partners = entry.names()?;
        decl.extend(
            quote!(.coupled(&[#(<#partners as ::worth_query_decl::WorthProducer>::NAME),*])),
        );
    }
    let emits = attrs
        .take("emits")?
        .map(|entry| entry.names())
        .transpose()?
        .unwrap_or_default();
    let label_checks = reads_labels.then(|| emits.iter().map(|row| {
        use syn::spanned::Spanned;
        quote::quote_spanned!(row.span()=> const _: () = ::core::assert!(!<#row as ::worth_query_decl::__Emission>::ADDRESSABLE, "a labels reader cannot emit an emitted_key row");)
    }).collect::<TokenStream>());
    decl.extend(quote!(#(.emits::<#emits>())*));
    attrs.finish(KEYS)?;
    let binding = footprint.map(|source| {
        decl.extend(quote!(.footprint_from::<#source>()));
        quote! {
            impl ::worth_query_decl::StageFootprint for #ident {
                type Source = #source;
            }
        }
    });
    Ok(quote! {
        #binding
        #label_checks
        #check_memo
        #(impl ::worth_query_decl::Emits<#emits> for #ident {})*
        impl ::worth_query_decl::WorthProducer for #ident {
            const NAME: &'static str = #name;
            type Output = #output;
            type Refusal = #refusal;
            const PRODUCER: ::worth_query_decl::ProducerDecl = #decl;
        }
    })
}
