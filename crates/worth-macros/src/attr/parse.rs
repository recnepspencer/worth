use super::{Entry, Value};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::parse::Parse;
use syn::spanned::Spanned;
use syn::{bracketed, parenthesized, Error, LitFloat, LitInt, LitStr, Path, Result, Token};

pub(super) fn entry(meta: &ParseNestedMeta<'_>) -> Result<Entry> {
    let path = meta.path.clone();
    let value = if meta.input.peek(Token![=]) {
        let input = meta.value()?;
        if path.is_ident("initial") || path.is_ident("answered_by") {
            Value::Expr(Box::new(input.parse()?))
        } else if path.is_ident("prepared") {
            Value::Types(vec![input.parse()?])
        } else if path.is_ident("with") {
            if input.peek(syn::token::Paren) {
                let content;
                parenthesized!(content in input);
                let tys = content.parse_terminated(syn::Type::parse, Token![,])?;
                if tys.is_empty() {
                    return Err(Error::new(
                        path.span(),
                        "`with = ()` declares no resource; remove `with` or name a resource type",
                    ));
                }
                Value::Types(tys.into_iter().collect())
            } else {
                Value::Types(vec![input.parse()?])
            }
        } else if input.peek(LitStr) {
            Value::Str(input.parse()?)
        } else if input.peek(LitInt) {
            Value::Int(input.parse()?)
        } else if input.peek(LitFloat) {
            Value::Float(input.parse()?)
        } else if input.peek(syn::token::Bracket) {
            let content;
            bracketed!(content in input);
            let paths = content.parse_terminated(Path::parse_mod_style, Token![,])?;
            Value::Paths(paths.into_iter().collect())
        } else {
            let value: Path = input.parse()?;
            if path.is_ident("on_broken")
                && value.is_ident("block")
                && input.peek(syn::token::Paren)
            {
                let content;
                parenthesized!(content in input);
                let gate = content.parse()?;
                if !content.is_empty() {
                    return Err(content.error("expected block(Gate)"));
                }
                Value::List(vec![Entry {
                    path: gate,
                    value: Value::Flag,
                }])
            } else if path.is_ident("footprint")
                && value.is_ident("global")
                && input.peek(syn::token::Paren)
            {
                let reason;
                parenthesized!(reason in input);
                let text: LitStr = reason.parse()?;
                if !reason.is_empty() || text.value().trim().is_empty() {
                    return Err(Error::new(
                        text.span(),
                        "global footprint requires one non-empty reason",
                    ));
                }
                Value::GlobalBarrier(text)
            } else if path.is_ident("filter_profile") && input.peek(syn::token::Paren) {
                let args;
                parenthesized!(args in input);
                if !args.is_empty() {
                    return Err(args.error(
                        "expected `filter_profile = PROFILE` or `filter_profile = ExpressionProfile::engineering()`",
                    ));
                }
                Value::Call(value)
            } else {
                Value::Path(value)
            }
        }
    } else if meta.input.peek(syn::token::Paren) {
        if ["reads", "reads_earlier", "evaluates", "departing", "writes"]
            .iter()
            .any(|k| path.is_ident(k))
        {
            let content;
            parenthesized!(content in meta.input);
            let mut fields = Vec::new();
            while !content.is_empty() {
                let leading_colon = content.parse::<Option<Token![::]>>()?;
                let mut owner = Path::from(content.call(syn::Ident::parse_any)?);
                owner.leading_colon = leading_colon;
                let mut grouped = false;
                while content.peek(Token![::]) {
                    content.parse::<Token![::]>()?;
                    if content.peek(syn::token::Brace) {
                        grouped = true;
                        let group;
                        syn::braced!(group in content);
                        for ident in
                            group.parse_terminated(|i| i.parse::<syn::Ident>(), Token![,])?
                        {
                            let mut field = owner.clone();
                            field.segments.push(ident.into());
                            fields.push(Entry {
                                path: field,
                                value: Value::Flag,
                            });
                        }
                        break;
                    }
                    owner
                        .segments
                        .push(content.call(syn::Ident::parse_any)?.into());
                }
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
                if !grouped {
                    fields.push(Entry {
                        path: owner,
                        value: Value::Flag,
                    });
                }
            }
            return Ok(Entry {
                path,
                value: Value::List(fields),
            });
        }
        if path.is_ident("totals") {
            let content;
            parenthesized!(content in meta.input);
            let field = content.call(Path::parse_mod_style)?;
            let keyword: syn::Ident = content.parse()?;
            if keyword != "by" {
                return Err(Error::new(
                    keyword.span(),
                    "expected totals(Row::FIELD by owner)",
                ));
            }
            let by: syn::Ident = content.parse()?;
            if !content.is_empty() {
                return Err(content.error("expected one grouping field"));
            }
            return Ok(Entry {
                path,
                value: Value::Partitioned(field, by.into()),
            });
        }
        if path.is_ident("schedule") {
            let mut entries = Vec::new();
            meta.parse_nested_meta(|item| {
                let value = Value::Expr(Box::new(item.value()?.parse()?));
                entries.push(Entry {
                    path: item.path,
                    value,
                });
                Ok(())
            })?;
            return Ok(Entry {
                path,
                value: Value::List(entries),
            });
        }
        if path.is_ident("gates") {
            // Gate types can have generic arguments, unlike nested attribute keys.
            let content;
            parenthesized!(content in meta.input);
            let gates = content.parse_terminated(Path::parse, Token![,])?;
            let entries = gates
                .into_iter()
                .map(|path| Entry {
                    path,
                    value: Value::Flag,
                })
                .collect();
            return Ok(Entry {
                path,
                value: Value::List(entries),
            });
        }
        if path.is_ident("reasons") {
            let content;
            parenthesized!(content in meta.input);
            let list = content.parse_terminated(|i| i.parse::<LitStr>(), Token![,])?;
            let entries = list
                .into_iter()
                .map(|lit| Entry {
                    path: syn::Ident::new("reason", lit.span()).into(),
                    value: Value::Str(lit),
                })
                .collect();
            return Ok(Entry {
                path,
                value: Value::List(entries),
            });
        }
        if path.is_ident("on_broken") {
            return Err(meta.error("expected on_broken = ask | block(Gate) | clear"));
        }
        let probe = meta.input.fork();
        let content;
        parenthesized!(content in probe);
        if path.is_ident("in_class") {
            let body;
            parenthesized!(body in meta.input);
            let owner = body.parse()?;
            let via: syn::Ident = body.parse()?;
            if via != "via" {
                return Err(Error::new(via.span(), "expected in_class(Owner via field)"));
            }
            let field = body.parse()?;
            if !body.is_empty() {
                return Err(body.error("expected in_class(Owner via field)"));
            }
            return Ok(Entry {
                path,
                value: Value::Partitioned(owner, field),
            });
        }
        if path.is_ident("groups") {
            let body;
            parenthesized!(body in meta.input);
            let row = body.parse()?;
            let by: syn::Ident = body.parse()?;
            if by != "by" {
                return Err(Error::new(
                    by.span(),
                    "expected groups(Row by (Row::FIELD, ...))",
                ));
            }
            let keys;
            parenthesized!(keys in body);
            let fields = keys.parse_terminated(Path::parse_mod_style, Token![,])?;
            if !body.is_empty() || !(1..=4).contains(&fields.len()) {
                return Err(body.error("expected one to four group fields"));
            }
            return Ok(Entry {
                path,
                value: Value::Paths(std::iter::once(row).chain(fields).collect()),
            });
        }
        if path.is_ident("spatial") && content.peek2(Token![;]) {
            let content;
            parenthesized!(content in meta.input);
            let key = content.parse()?;
            content.parse::<Token![;]>()?;
            let area = content.parse()?;
            if !content.is_empty() {
                return Err(content.error("expected spatial(partition; area)"));
            }
            return Ok(Entry {
                path,
                value: Value::Partitioned(key, area),
            });
        }
        let mut entries = Vec::new();
        // An empty `key()` parses as an empty list, so the derive that reads
        // the key refuses it with its own fix instead of a parser error.
        if content.is_empty() {
            let _empty;
            parenthesized!(_empty in meta.input);
        } else {
            meta.parse_nested_meta(|inner| {
                entries.push(entry(&inner)?);
                Ok(())
            })?;
        }
        Value::List(entries)
    } else {
        Value::Flag
    };
    Ok(Entry { path, value })
}
