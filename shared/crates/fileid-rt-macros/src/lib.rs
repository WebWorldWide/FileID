//! `#[fileid_rt::test]` and `#[fileid_rt::main]`: turn an `async fn` into a plain function that builds a runtime and
//! blocks on the body. Written against `proc_macro` alone, so the attribute costs no extra crates.

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// Runs an `async fn` test on a fresh runtime: current-thread by default, or
/// `#[fileid_rt::test(flavor = "multi_thread", worker_threads = N)]`.
#[proc_macro_attribute]
pub fn test(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, true)
}

/// Runs an `async fn main` on a multi-thread runtime unless `flavor = "current_thread"` is given.
#[proc_macro_attribute]
pub fn main(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, false)
}

struct Options {
    multi_thread: bool,
    worker_threads: Option<String>,
}

fn expand(args: TokenStream, item: TokenStream, is_test: bool) -> TokenStream {
    let options = match parse_options(args, !is_test) {
        Ok(options) => options,
        Err((message, span)) => return compile_error(&message, span),
    };
    let mut tokens: Vec<TokenTree> = item.into_iter().collect();
    let Some(async_at) = tokens
        .iter()
        .position(|t| matches!(t, TokenTree::Ident(i) if i.to_string() == "async"))
    else {
        return compile_error("the function must be `async fn`", Span::call_site());
    };
    tokens.remove(async_at);
    let Some(TokenTree::Group(body)) = tokens.pop() else {
        return compile_error("expected a function body", Span::call_site());
    };
    if body.delimiter() != Delimiter::Brace {
        return compile_error("expected a function body", body.span());
    }

    let mut builder = String::from(if options.multi_thread {
        "::fileid_rt::runtime::Builder::new_multi_thread()"
    } else {
        "::fileid_rt::runtime::Builder::new_current_thread()"
    });
    if let Some(n) = &options.worker_threads {
        builder.push_str(&format!(".worker_threads({n})"));
    }
    builder.push_str(".build().expect(\"building the fileid-rt runtime\").block_on(__fileid_rt_body)");

    let mut inner: Vec<TokenTree> = "let __fileid_rt_body = async move"
        .parse::<TokenStream>()
        .unwrap()
        .into_iter()
        .collect();
    inner.push(TokenTree::Group(body.clone()));
    inner.push(TokenTree::Punct(Punct::new(';', Spacing::Alone)));
    inner.extend(builder.parse::<TokenStream>().unwrap());
    let mut new_body = Group::new(Delimiter::Brace, inner.into_iter().collect());
    new_body.set_span(body.span());

    let mut out: Vec<TokenTree> = Vec::new();
    if is_test {
        out.extend("#[::core::prelude::v1::test]".parse::<TokenStream>().unwrap());
    }
    out.extend(tokens);
    out.push(TokenTree::Group(new_body));
    out.into_iter().collect()
}

fn parse_options(args: TokenStream, default_multi_thread: bool) -> Result<Options, (String, Span)> {
    let mut options = Options {
        multi_thread: default_multi_thread,
        worker_threads: None,
    };
    let tokens: Vec<TokenTree> = args.into_iter().collect();
    for pair in tokens.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ',')) {
        match pair {
            [] => {}
            [TokenTree::Ident(key), TokenTree::Punct(eq), TokenTree::Literal(value)] if eq.as_char() == '=' => {
                apply(&mut options, key, value)?;
            }
            other => {
                let span = other.first().map_or(Span::call_site(), TokenTree::span);
                return Err(("expected `key = value`".into(), span));
            }
        }
    }
    if options.worker_threads.is_some() && !options.multi_thread {
        return Err((
            "`worker_threads` needs `flavor = \"multi_thread\"`".into(),
            Span::call_site(),
        ));
    }
    Ok(options)
}

fn apply(options: &mut Options, key: &Ident, value: &Literal) -> Result<(), (String, Span)> {
    let text = value.to_string();
    match key.to_string().as_str() {
        "flavor" => match text.as_str() {
            "\"multi_thread\"" => options.multi_thread = true,
            "\"current_thread\"" => options.multi_thread = false,
            _ => return Err(("flavor is \"multi_thread\" or \"current_thread\"".into(), value.span())),
        },
        "worker_threads" => {
            if text.parse::<usize>().map_or(true, |n| n == 0) {
                return Err(("worker_threads must be a positive integer".into(), value.span()));
            }
            options.worker_threads = Some(text);
        }
        other => return Err((format!("unknown option `{other}`"), key.span())),
    }
    Ok(())
}

fn compile_error(message: &str, span: Span) -> TokenStream {
    let mut out: TokenStream = format!("::core::compile_error!({message:?});").parse().unwrap();
    out = out
        .into_iter()
        .map(|mut t| {
            t.set_span(span);
            t
        })
        .collect();
    out
}
