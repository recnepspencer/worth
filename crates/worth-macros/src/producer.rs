//! `#[derive(WorthProducer)]`: a derived node with a declared evaluation
//! class, read set, optional memo footprint and coupled required outputs.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::named_fields;

const KEYS: &str = "producer, version, evaluation, output, reads(..), linked(Relation, Target::FIELD), linked(Relation, Back, Source::FIELD), emits(..), memo(..), required, rank, owner, stage, footprint, after(..), coupled(..), reproducibility, require_fresh_occurrence";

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
    let mut decl = quote! {
        ::worth_query_decl::ProducerDecl::new::<#output>(#name, #version, ::worth_query_decl::Evaluation::#evaluation)
            .reads(&[#(<#reads as ::worth_query_decl::WorthRow>::ROW_NAME),*])
    };
    let mut linked = Vec::new();
    for entry in attrs.take_all("linked") {
        let args = entry.names()?;
        linked.push(match args.as_slice() {
            [relation, field] => {
                quote!(::worth_query_decl::ProducerDecl::linked_field::<#relation, _, _>(#field))
            }
            [out, back, field] => {
                quote!(::worth_query_decl::ProducerDecl::linked_through::<#out, #back, _, _>(#field))
            }
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "write linked(Relation, Target::FIELD) or linked(Relation, Back, Source::FIELD)",
                ))
            }
        });
    }
    decl.extend(quote!(.linked(&[#(#linked),*])));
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
    let footprint = if let Some(entry) = attrs.take("footprint")? {
        if !attrs.has("rank") || !attrs.has("owner") {
            return Err(Error::new(
                entry.span(),
                "footprint = Source requires rank and owner",
            ));
        }
        let source = entry.path()?.clone();
        if source.is_ident(ident) {
            return Err(Error::new(
                entry.span(),
                "a footprint must come from an earlier producer",
            ));
        }
        Some(source)
    } else {
        None
    };
    match (
        attrs.take("rank")?,
        attrs.take("owner")?,
        attrs.take("stage")?,
    ) {
        (None, None, None) => {}
        (Some(rank), Some(owner), stage) => {
            let rank = rank.path()?;
            let owner = owner.path()?;
            if let Some(stage) = stage {
                let stage = stage.int::<u16>()?;
                decl.extend(quote!(.ranked(#rank, #owner, #stage)));
            } else {
                decl.extend(quote!(.ranked_auto(#rank, #owner)));
            }
        }
        _ => {
            return Err(Error::new(
                attrs.span(),
                "declare rank = Row::ORDER, owner = Row::OWNER together, optionally with stage",
            ))
        }
    }
    if let Some(entry) = attrs.take("after")? {
        let inputs = entry.names()?;
        decl.extend(quote!(.after(&[#(<#inputs as ::worth_query_decl::WorthProducer>::NAME),*])));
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
        #(impl ::worth_query_decl::Emits<#emits> for #ident {})*
        impl ::worth_query_decl::WorthProducer for #ident {
            const NAME: &'static str = #name;
            type Output = #output;
            const PRODUCER: ::worth_query_decl::ProducerDecl = #decl;
        }
    })
}
