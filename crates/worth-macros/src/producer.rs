//! The producer and its executable read manifest.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::named_fields;

const SETTLED_KEYS: &str = "name, version, subject, output, refusal, check(pass = P, fail = R), reads(..), reductions(..), folds(..), evaluates(..), outgoing(..), incoming(..), probes(..), uses(..), shares(..), names(..), includes(..), labels(..), linked(..), linked_keyed(..), emits(..), targets(..), rank, owner, footprint, reads_earlier(..), uses_earlier(..), probes_earlier(..), departing(..), predecessor(..), disputes(..), reaches(..), memo(..), reproducibility, require_fresh_occurrence";
const RECIPE_KEYS: &str = "name, version, question, output, publishes, refusal, reads(..), reductions(..), folds(..), evaluates(..), outgoing(..), incoming(..), probes(..), uses(..), names(..), includes(..), labels(..), linked(..), linked_keyed(..), targets(..), reaches(..), memo(..), reproducibility, require_fresh_occurrence";
/// The declared refusal type, or the one no producer can construct.
pub(crate) fn refusal(attrs: &mut Attrs) -> Result<TokenStream> {
    Ok(match attrs.take("refusal")? {
        Some(entry) => {
            let ty = entry.path()?;
            quote!(#ty)
        }
        None => quote!(::worth_query_decl::lowering::NoRefusal),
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
            "a check is stored evidence: derive WorthProducer with `subject = Entity`",
        ));
    }
    let pass = check.required("pass", "a check")?.path()?.clone();
    let fail = check.required("fail", "a check")?.path()?.clone();
    check.finish("pass, fail")?;
    Ok(Some((pass, fail)))
}

pub(crate) enum Mode {
    Settled,
    Recipe,
}

fn attributes(input: &DeriveInput) -> Result<Attrs> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(input, "producer")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a producer is a unit struct",
        ));
    }
    for key in ["evaluation", "required", "case"] {
        if let Some(entry) = attrs.take(key)? {
            return Err(Error::new(entry.span(), format!(
                "remove {key}; derive WorthProducer for settlement, WorthRecipe for demand or WorthApprovalCase for approvals"
            )));
        }
    }
    Ok(attrs)
}

pub(crate) fn approval(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = attributes(&input)?;
    let name = attrs.name("acme.approval")?;
    let version = attrs.version()?;
    let subject = attrs
        .required("subject", "an approval case")?
        .path()?
        .clone();
    let output = attrs
        .required("output", "an approval case")?
        .path()?
        .clone();
    let ident = &input.ident;
    if !attrs.has("reads") {
        return Err(Error::new(
            ident.span(),
            "an approval case needs nonempty reads(...)",
        ));
    }
    let mut set = crate::reads::Permissions::default();
    set.parse(&mut attrs)?;
    attrs.finish("name, version, subject, output, reads(..) and read permissions")?;
    let reads = set.emit(ident)?;
    Ok(quote! {
        #reads
        impl ::worth_query_decl::lowering::WorthApprovalCase for #ident {
            type Subject = #subject;
            type Output = #output;
            const NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const READS: &'static [::worth_query_decl::lowering::Read] = <Self as ::worth_query_decl::lowering::WorthReadSet>::READS;
        }
    })
}

pub(crate) fn derive(input: DeriveInput, mode: Mode) -> Result<TokenStream> {
    let mut attrs = attributes(&input)?;
    let name = attrs.name("acme.daily_totals")?;
    let version = attrs.version()?;
    let (subject, question) = match mode {
        Mode::Settled => (
            Some(attrs.required("subject", "WorthProducer")?.path()?.clone()),
            None,
        ),
        Mode::Recipe => (
            None,
            Some(attrs.required("question", "WorthRecipe")?.path()?.clone()),
        ),
    };
    let mut set = crate::reads::Permissions::default();
    set.settled = subject.is_some();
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
                None if subject.is_some() && attrs.has("emits") => quote!(()),
                None => {
                    return Err(Error::new(
                        attrs.span(),
                        "declare output = Type for a scalar producer or recipe",
                    ))
                }
            };
            (output, refusal(&mut attrs)?)
        }
    };
    let mut decl = quote! {
        ::worth_query_decl::lowering::ProducerDecl::new::<#output>(#name, #version)
            .reads(<Self as ::worth_query_decl::lowering::WorthReadSet>::READS)
    };
    if let Some(subject) = &subject {
        decl.extend(quote!(.subject::<#subject>()));
    }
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
        decl.extend(
            quote!(.shares(&[#(::worth_query_decl::lowering::SharedDecl::of::<#inputs>()),*])),
        );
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
    decl.extend(quote!{.__derived_output(
        const {
            use ::worth_query_decl::__macro::__DerivedFallback as _;
            ::worth_query_decl::__macro::__DerivedProbe::<#output>::STRUCTURAL
                && ::core::matches!(::worth_query_decl::__macro::__DerivedProbe::<#output>::LAYOUT.references, ::worth_query_decl::lowering::References::None)
        },
        const {
            use ::worth_query_decl::__macro::__DerivedFallback as _;
            ::worth_query_decl::__macro::__DerivedProbe::<#output>::DERIVED_STRUCT
        },
    )});
    let memo_entry = attrs.take("memo")?;
    let memo_is_none = memo_entry
        .as_ref()
        .is_some_and(|e| matches!(&e.value, crate::attr::Value::Path(p) if p.is_ident("none")));
    let check_memo = memo_entry.as_ref().filter(|_| !memo_is_none).map(|_| {
        let name = &input.ident;
        quote! { const _: () = ::core::assert!(<#name as ::worth_query_decl::lowering::WorthProducer>::PRODUCER.undeclared_memo_field().is_none(), "memo field is missing from reads(...)"); }
    });
    let explicit_memo = match memo_entry {
        Some(_) if memo_is_none => None,
        Some(entry) => {
            let fields = entry.names()?;
            Some(
                quote!(.memo(::worth_query_decl::lowering::MemoFootprint::new(&[#(#fields.id()),*]))),
            )
        }
        None => None,
    };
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
        decl.extend(
            quote!(.reproducibility(::worth_query_decl::lowering::Reproducibility::#posture)),
        );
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
    if let Some(memo_call) = explicit_memo {
        decl.extend(memo_call);
    } else if matches!(mode, Mode::Recipe)
        && !memo_is_none
        && (!set.fields_is_empty() || !set.includes_is_empty())
    {
        decl.extend(quote!(.memo_if_nonempty(
            <Self as ::worth_query_decl::lowering::WorthReadSet>::FIELDS
        )));
    }
    if question.is_some() && attrs.has("emits") {
        return Err(Error::new(
            attrs.span(),
            "only WorthProducer can emit settled rows",
        ));
    }
    let emits = attrs
        .take("emits")?
        .map(|entry| entry.names())
        .transpose()?
        .unwrap_or_default();
    let label_checks = reads_labels.then(|| emits.iter().map(|row| {
        use syn::spanned::Spanned;
        quote::quote_spanned!(row.span()=> const _: () = ::core::assert!(!<#row as ::worth_query_decl::__macro::__Emission>::ADDRESSABLE, "a labels reader cannot emit an emitted_key row");)
    }).collect::<TokenStream>());
    decl.extend(quote!(#(.emits::<#emits>())*));
    let targets = attrs
        .take("targets")?
        .map(|e| e.names())
        .transpose()?
        .unwrap_or_default();
    decl.extend(
        quote!(.targets(&[#(<#targets as ::worth_query_decl::lowering::WorthEntity>::ENTITY),*])),
    );
    let mut permissions = std::collections::BTreeMap::new();
    for path in emits.iter().chain(&targets) {
        permissions.insert(quote!(#path).to_string(), path);
    }
    for permission in permissions.values() {
        set.permission(quote!(#permission,17));
    }
    let reads = set.emit(ident)?;
    let keys = match mode {
        Mode::Settled => SETTLED_KEYS,
        Mode::Recipe => RECIPE_KEYS,
    };
    attrs.finish(keys)?;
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
            impl ::worth_query_decl::lowering::SettledProducer for #ident {
                type Subject = #subject;
                type Door = ::worth_query_decl::lowering::#door;
                type Footprint = #source;
            }
        }
    });
    let check = check.map(
        |(pass, _)| quote!(impl ::worth_query_decl::lowering::WorthCheck for #ident { type Pass = #pass; }),
    );
    let recipe = question.map(|question| {
        quote! {
            impl ::worth_query_decl::lowering::WorthRecipe for #ident {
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
        #(impl ::worth_query_decl::lowering::Emits<#emits> for #ident {})*
        impl ::worth_query_decl::lowering::WorthProducer for #ident {
            type Output = #output;
            type Refusal = #refusal;
            const PRODUCER: ::worth_query_decl::lowering::ProducerDecl = #decl;
        }
    })
}
