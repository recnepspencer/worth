//! The producer and its executable read manifest.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::named_fields;

const KEYS: &str = "producer, version, subject, output, question, publishes, case, refusal, check(pass = P, fail = R), reads(..), reductions(..), folds(..), evaluates(..), outgoing(..), incoming(..), probes(..), uses(..), shares(..), names(..), includes(..), labels(..), linked(..), linked_keyed(..), emits(..), targets(..), rank, owner, footprint, reads_earlier(..), uses_earlier(..), probes_earlier(..), departing(..), predecessor(..), disputes(..), reaches(..), memo(..), evaluation (demand only), reproducibility, require_fresh_occurrence";
/// The declared refusal type, or the one no producer can construct.
pub(crate) fn refusal(attrs: &mut Attrs) -> Result<TokenStream> {
    Ok(match attrs.take("refusal")? {
        Some(entry) => {
            let ty = entry.path()?;
            quote!(#ty)
        }
        None => quote!(::worth_query_decl::NoRefusal),
    })
}

/// The proof and the reason of `check(pass = P, fail = R)`.
fn check(attrs: &mut Attrs, settled: bool) -> Result<Option<(syn::Path, syn::Path)>> {
    let Some(mut check) = attrs.group("check")? else {
        return Ok(None);
    };
    for key in ["output", "refusal", "emits"] {
        if let Some(entry) = attrs.take(key)? {
            return Err(Error::new(
                entry.span(),
                format!("a check stores its `Verdict<P, R>` and refuses with R: remove `{key}`"),
            ));
        }
    }
    if !settled {
        return Err(Error::new(
            attrs.span(),
            "a check is stored evidence: add `subject = Entity`",
        ));
    }
    let pass = check.required("pass", "a check")?.path()?.clone();
    let fail = check.required("fail", "a check")?.path()?.clone();
    check.finish("pass, fail")?;
    Ok(Some((pass, fail)))
}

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
        if evaluation.word()? != "fresh" || !attrs.flag("required")? || !attrs.has("reads") {
            return Err(Error::new(
                entry.span(),
                "an approval case needs evaluation = fresh, required and nonempty reads(...)",
            ));
        }
        let mut set = crate::reads::Permissions::default();
        set.parse(&mut attrs)?;
        attrs.finish("producer, version, evaluation, required, reads(..), case, relation, index, output, linked and naming inputs")?;
        let reads = set.emit(ident)?;
        return Ok(quote! {
            #reads
            impl ::worth_query_decl::ApprovalCase for #ident {
                type Output = #output;
                const NAME: &'static str = #name;
                const VERSION: u16 = #version;
                const READS: &'static [::worth_query_decl::Read] = <Self as ::worth_query_decl::WorthReadSet>::READS;
            }
        });
    }
    let subject = attrs
        .take("subject")?
        .map(|e| e.path().cloned())
        .transpose()?;
    let mut set = crate::reads::Permissions::default();
    set.settled = subject.is_some();
    for key in ["required", "coupled", "after", "global"] {
        if let Some(e) = attrs.take(key)? {
            return Err(Error::new(e.span(),format!("remove `{key}`. Declare subject = Entity for commit settlement and name dependencies in the read manifest")));
        }
    }
    let evaluation = match attrs.take("evaluation")? {
        None if subject.is_some() => quote!(Fresh),
        Some(entry) if subject.is_some() => return Err(Error::new(entry.span(), "settled producers are always fresh. Remove evaluation")) ,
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
            evaluation
        }
    };
    let check = check(&mut attrs, subject.is_some())?;
    let (output, refusal) = match &check {
        Some((pass, fail)) => (
            quote!(::worth_query_decl::Verdict<#pass, #fail>),
            quote!(#fail),
        ),
        None => {
            let output = match attrs.take("output")? {
                Some(output) => {
                    let ty = output.path()?;
                    quote!(#ty)
                }
                None => quote!(()),
            };
            (output, refusal(&mut attrs)?)
        }
    };
    let mut decl = quote! {
        ::worth_query_decl::ProducerDecl::new::<#output>(#name, #version, ::worth_query_decl::Evaluation::#evaluation)
            .reads(<Self as ::worth_query_decl::WorthReadSet>::READS)
    };
    if let Some(subject) = &subject {
        decl.extend(quote!(.subject::<#subject>()));
    }
    let question = attrs
        .take("question")?
        .map(|entry| {
            if subject.is_some() {
                return Err(Error::new(
                    entry.span(),
                    "a settled producer is read, never asked. Remove `question` or `subject`",
                ));
            }
            entry.path().cloned()
        })
        .transpose()?;
    if let Some(question) = &question {
        decl.extend(quote!(.question::<#question>()));
    }
    if let Some(entry) = attrs.take("publishes")? {
        let field = entry.path()?;
        if question.is_none() {
            return Err(Error::new(
                entry.span(),
                "publishes = Row::FIELD names the output of a producer declared with `question`",
            ));
        }
        decl.extend(quote!(.publishes(#field.id())));
    }
    if let Some(entry) = attrs.take("shares")? {
        let inputs = entry.names()?;
        for input in &inputs {
            set.permission(quote!(#input,23));
        }
        decl.extend(quote!(.shares(&[#(::worth_query_decl::SharedDecl::of::<#inputs>()),*])));
    }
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
    let check_memo = attrs.has("memo").then(|| {
        let name = &input.ident;
        quote! { const _: () = ::core::assert!(<#name as ::worth_query_decl::WorthProducer>::PRODUCER.undeclared_memo_field().is_none(), "memo field is missing from reads(...)"); }
    });
    if let Some(entry) = attrs.take("memo")? {
        let fields = entry.names()?;
        decl.extend(quote!(.memo(::worth_query_decl::MemoFootprint::new(&[#(#fields.id()),*]))));
    }
    if let Some(entry) = attrs.take("reproducibility")? {
        let posture =
            match entry.word()?.as_str() {
                "exact" => quote!(Exact),
                "observational" => quote!(Observational),
                _ => return Err(Error::new(
                    entry.span(),
                    "reproducibility is `exact` or `observational`. A seed belongs in the question",
                )),
            };
        decl.extend(quote!(.reproducibility(::worth_query_decl::Reproducibility::#posture)));
    }
    if attrs.flag("require_fresh_occurrence")? {
        decl.extend(quote!(.require_fresh_occurrence()));
    }
    let ident = &input.ident;
    let ranked = attrs.has("rank") && attrs.has("owner");
    match (attrs.take("rank")?, attrs.take("owner")?) {
        (None, None)
            if !attrs.has("reads_earlier")
                && !attrs.has("probes_earlier")
                && !attrs.has("uses_earlier") => {}
        (Some(rank), Some(owner)) => {
            let rank = rank.path()?;
            let owner = owner.path()?;
            decl.extend(quote!(.ranked(#rank, #owner)));
            set.permission(quote!((), 16));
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
    set.parse(&mut attrs)?;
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
    let targets = attrs
        .take("targets")?
        .map(|e| e.names())
        .transpose()?
        .unwrap_or_default();
    decl.extend(quote!(.targets(&[#(<#targets as ::worth_query_decl::WorthEntity>::ENTITY),*])));
    let mut permissions = std::collections::BTreeMap::new();
    for path in emits.iter().chain(&targets) {
        permissions.insert(quote!(#path).to_string(), path);
    }
    for permission in permissions.values() {
        set.permission(quote!(#permission,17));
    }
    let reads = set.emit(ident)?;
    attrs.finish(KEYS)?;
    let source = if let Some(source) = footprint {
        decl.extend(quote!(.footprint_from::<#source>()));
        quote!(#source)
    } else {
        quote!(())
    };
    let door = if emits.is_empty() {
        quote!(Scalar)
    } else {
        quote!(RowWriter)
    };
    let binding = subject.map(|subject| {
        quote! {
            impl ::worth_query_decl::SettledProducer for #ident {
                type Subject = #subject;
                type Door = ::worth_query_decl::#door;
                type Footprint = #source;
            }
        }
    });
    let check = check.map(
        |(pass, _)| quote!(impl ::worth_query_decl::WorthCheck for #ident { type Pass = #pass; }),
    );
    let recipe = question.map(|question| {
        quote! {
            impl ::worth_query_decl::WorthRecipe for #ident {
                type Question = #question;
            }
        }
    });
    Ok(quote! {
        #reads
        #binding
        #recipe
        #check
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
