//! Golden output captured from anyhow 1.0.105, which `util::error` replaced: the engine's error strings travel over IPC, so `{}`, `{:#}`, `{:?}` and
//! `{:#?}` must stay byte-identical.

use super::error::{bail, ensure, format_err, Context, Error, Result};

#[derive(Debug)]
struct Outer {
    source: std::io::Error,
}
impl std::fmt::Display for Outer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("outer failure")
    }
}
impl std::error::Error for Outer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

#[derive(Debug, PartialEq)]
struct Marker(u32);
impl std::fmt::Display for Marker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "marker {}", self.0)
    }
}
impl std::error::Error for Marker {}

fn not_found() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "no such file")
}

fn bails(n: u32) -> Result<()> {
    if n > 1 {
        bail!("count {n} is too large");
    }
    ensure!(n != 1, "count must not be {}", n);
    bail!("plain bail")
}

fn io_question_mark() -> Result<()> {
    std::fs::read("/definitely/not/here/fileid-golden").map(|_| ())?;
    Ok(())
}

fn render(error: &Error) -> Vec<String> {
    vec![
        format!("{error}"),
        format!("{error:#}"),
        format!("{error:?}"),
        format!("{error:#?}"),
        error.to_string(),
        error.chain().map(|cause| cause.to_string()).collect::<Vec<_>>().join(" | "),
    ]
}

fn cases() -> Vec<(&'static str, Vec<String>)> {
    let literal = format_err!("plain literal");
    let formatted = format_err!("formatted {} and {:?}", 5, "q");
    let inline = { let x = 7; format_err!("inline {x}") };
    let msg = Error::msg("from msg");
    let msg_string = Error::msg(String::from("from string"));
    let io_ctx = Err::<(), _>(not_found()).context("opening catalog").unwrap_err();
    let nested = Err::<(), _>(not_found())
        .context("reading header")
        .context("opening catalog")
        .with_context(|| format!("scanning {}", "/a/b"))
        .unwrap_err();
    let option = None::<u8>.context("value missing").unwrap_err();
    let option_with = None::<u8>.with_context(|| format!("value {} missing", 3)).unwrap_err();
    let new_outer = Error::new(Outer { source: not_found() });
    let new_outer_ctx = Error::new(Outer { source: not_found() }).context("top");
    let from_outer: Error = Outer { source: not_found() }.into();
    let multiline = Err::<(), _>(Error::msg("first line\nsecond line"))
        .context("ctx a\nctx b")
        .unwrap_err();
    let multiline_deep = Err::<(), _>(Error::msg("root\nroot2"))
        .context("mid\nmid2")
        .context("top\ntop2")
        .unwrap_err();
    let macro_expr = { let s = String::from("from expression"); format_err!(s) };
    let macro_err = format_err!(not_found());
    let macro_err_ctx = format_err!(Outer { source: not_found() }).context("wrapped");
    let bail_big = bails(5).unwrap_err();
    let ensure_one = bails(1).unwrap_err();
    let bail_plain = bails(0).unwrap_err();
    let io_q = io_question_mark().unwrap_err();
    let error_context = Error::msg("base").context(Marker(4)).context("outer");
    let display_ctx = Error::msg("inner").context(format!("ctx {}", 9));
    vec![
        ("literal", render(&literal)),
        ("formatted", render(&formatted)),
        ("inline", render(&inline)),
        ("msg", render(&msg)),
        ("msg_string", render(&msg_string)),
        ("io_ctx", render(&io_ctx)),
        ("nested", render(&nested)),
        ("option", render(&option)),
        ("option_with", render(&option_with)),
        ("new_outer", render(&new_outer)),
        ("new_outer_ctx", render(&new_outer_ctx)),
        ("from_outer", render(&from_outer)),
        ("multiline", render(&multiline)),
        ("multiline_deep", render(&multiline_deep)),
        ("macro_expr", render(&macro_expr)),
        ("macro_err", render(&macro_err)),
        ("macro_err_ctx", render(&macro_err_ctx)),
        ("bail_big", render(&bail_big)),
        ("ensure_one", render(&ensure_one)),
        ("bail_plain", render(&bail_plain)),
        ("error_context", render(&error_context)),
        ("display_ctx", render(&display_ctx)),
        ("downcasts", vec![
            format!("{}", io_ctx.downcast_ref::<std::io::Error>().is_some()),
            format!("{}", io_ctx.downcast_ref::<&str>().is_some()),
            format!("{}", nested.downcast_ref::<std::io::Error>().is_some()),
            nested.downcast_ref::<&str>().map(|s| s.to_string()).unwrap_or_default(),
            nested.downcast_ref::<String>().cloned().unwrap_or_default(),
            format!("{}", option.downcast_ref::<&str>().is_some()),
            format!("{}", new_outer.downcast_ref::<Outer>().is_some()),
            format!("{}", new_outer.downcast_ref::<std::io::Error>().is_some()),
            format!("{}", new_outer_ctx.downcast_ref::<Outer>().is_some()),
            format!("{}", macro_err.downcast_ref::<std::io::Error>().is_some()),
            format!("{}", macro_err_ctx.downcast_ref::<Outer>().is_some()),
            format!("{}", macro_expr.downcast_ref::<String>().is_some()),
            format!("{}", literal.downcast_ref::<&str>().is_some()),
            format!("{}", inline.downcast_ref::<String>().is_some()),
            format!("{:?}", error_context.downcast_ref::<Marker>()),
            format!("{}", error_context.is::<Marker>()),
            format!("{}", error_context.is::<&str>()),
            format!("{}", nested.chain().filter_map(|c| c.downcast_ref::<std::io::Error>()).count()),
            format!("{}", new_outer_ctx.chain().filter(|c| c.is::<Outer>()).count()),
            format!("{}", io_q.downcast_ref::<std::io::Error>().map(|e| e.kind() == std::io::ErrorKind::NotFound).unwrap_or(false)),
            nested.source().map(|s| s.to_string()).unwrap_or_default(),
        ]),
    ]
}

const GOLDEN: &[(&str, &[&str])] = &[
        ("literal", &[
            "plain literal",
            "plain literal",
            "plain literal",
            "\"plain literal\"",
            "plain literal",
            "plain literal",
        ]),
        ("formatted", &[
            "formatted 5 and \"q\"",
            "formatted 5 and \"q\"",
            "formatted 5 and \"q\"",
            "\"formatted 5 and \\\"q\\\"\"",
            "formatted 5 and \"q\"",
            "formatted 5 and \"q\"",
        ]),
        ("inline", &[
            "inline 7",
            "inline 7",
            "inline 7",
            "\"inline 7\"",
            "inline 7",
            "inline 7",
        ]),
        ("msg", &[
            "from msg",
            "from msg",
            "from msg",
            "\"from msg\"",
            "from msg",
            "from msg",
        ]),
        ("msg_string", &[
            "from string",
            "from string",
            "from string",
            "\"from string\"",
            "from string",
            "from string",
        ]),
        ("io_ctx", &[
            "opening catalog",
            "opening catalog: no such file",
            "opening catalog\n\nCaused by:\n    no such file",
            "Error {\n    context: \"opening catalog\",\n    source: Custom {\n        kind: NotFound,\n        error: \"no such file\",\n    },\n}",
            "opening catalog",
            "opening catalog | no such file",
        ]),
        ("nested", &[
            "scanning /a/b",
            "scanning /a/b: opening catalog: reading header: no such file",
            "scanning /a/b\n\nCaused by:\n    0: opening catalog\n    1: reading header\n    2: no such file",
            "Error {\n    context: \"scanning /a/b\",\n    source: Error {\n        context: \"opening catalog\",\n        source: Error {\n            context: \"reading header\",\n            source: Custom {\n                kind: NotFound,\n                error: \"no such file\",\n            },\n        },\n    },\n}",
            "scanning /a/b",
            "scanning /a/b | opening catalog | reading header | no such file",
        ]),
        ("option", &[
            "value missing",
            "value missing",
            "value missing",
            "value missing",
            "value missing",
            "value missing",
        ]),
        ("option_with", &[
            "value 3 missing",
            "value 3 missing",
            "value 3 missing",
            "value 3 missing",
            "value 3 missing",
            "value 3 missing",
        ]),
        ("new_outer", &[
            "outer failure",
            "outer failure: no such file",
            "outer failure\n\nCaused by:\n    no such file",
            "Outer {\n    source: Custom {\n        kind: NotFound,\n        error: \"no such file\",\n    },\n}",
            "outer failure",
            "outer failure | no such file",
        ]),
        ("new_outer_ctx", &[
            "top",
            "top: outer failure: no such file",
            "top\n\nCaused by:\n    0: outer failure\n    1: no such file",
            "Error {\n    context: \"top\",\n    source: Outer {\n        source: Custom {\n            kind: NotFound,\n            error: \"no such file\",\n        },\n    },\n}",
            "top",
            "top | outer failure | no such file",
        ]),
        ("from_outer", &[
            "outer failure",
            "outer failure: no such file",
            "outer failure\n\nCaused by:\n    no such file",
            "Outer {\n    source: Custom {\n        kind: NotFound,\n        error: \"no such file\",\n    },\n}",
            "outer failure",
            "outer failure | no such file",
        ]),
        ("multiline", &[
            "ctx a\nctx b",
            "ctx a\nctx b: first line\nsecond line",
            "ctx a\nctx b\n\nCaused by:\n    first line\n    second line",
            "Error {\n    context: \"ctx a\\nctx b\",\n    source: \"first line\\nsecond line\",\n}",
            "ctx a\nctx b",
            "ctx a\nctx b | first line\nsecond line",
        ]),
        ("multiline_deep", &[
            "top\ntop2",
            "top\ntop2: mid\nmid2: root\nroot2",
            "top\ntop2\n\nCaused by:\n    0: mid\n       mid2\n    1: root\n       root2",
            "Error {\n    context: \"top\\ntop2\",\n    source: Error {\n        context: \"mid\\nmid2\",\n        source: \"root\\nroot2\",\n    },\n}",
            "top\ntop2",
            "top\ntop2 | mid\nmid2 | root\nroot2",
        ]),
        ("macro_expr", &[
            "from expression",
            "from expression",
            "from expression",
            "\"from expression\"",
            "from expression",
            "from expression",
        ]),
        ("macro_err", &[
            "no such file",
            "no such file",
            "no such file",
            "Custom {\n    kind: NotFound,\n    error: \"no such file\",\n}",
            "no such file",
            "no such file",
        ]),
        ("macro_err_ctx", &[
            "wrapped",
            "wrapped: outer failure: no such file",
            "wrapped\n\nCaused by:\n    0: outer failure\n    1: no such file",
            "Error {\n    context: \"wrapped\",\n    source: Outer {\n        source: Custom {\n            kind: NotFound,\n            error: \"no such file\",\n        },\n    },\n}",
            "wrapped",
            "wrapped | outer failure | no such file",
        ]),
        ("bail_big", &[
            "count 5 is too large",
            "count 5 is too large",
            "count 5 is too large",
            "\"count 5 is too large\"",
            "count 5 is too large",
            "count 5 is too large",
        ]),
        ("ensure_one", &[
            "count must not be 1",
            "count must not be 1",
            "count must not be 1",
            "\"count must not be 1\"",
            "count must not be 1",
            "count must not be 1",
        ]),
        ("bail_plain", &[
            "plain bail",
            "plain bail",
            "plain bail",
            "\"plain bail\"",
            "plain bail",
            "plain bail",
        ]),
        ("error_context", &[
            "outer",
            "outer: marker 4: base",
            "outer\n\nCaused by:\n    0: marker 4\n    1: base",
            "Error {\n    context: \"outer\",\n    source: Error {\n        context: \"marker 4\",\n        source: \"base\",\n    },\n}",
            "outer",
            "outer | marker 4 | base",
        ]),
        ("display_ctx", &[
            "ctx 9",
            "ctx 9: inner",
            "ctx 9\n\nCaused by:\n    inner",
            "Error {\n    context: \"ctx 9\",\n    source: \"inner\",\n}",
            "ctx 9",
            "ctx 9 | inner",
        ]),
        ("downcasts", &[
            "true",
            "true",
            "true",
            "opening catalog",
            "scanning /a/b",
            "true",
            "true",
            "false",
            "true",
            "true",
            "true",
            "true",
            "true",
            "true",
            "Some(Marker(4))",
            "true",
            "true",
            "1",
            "1",
            "true",
            "opening catalog",
        ]),
];

#[test]
fn formatting_and_downcasts_match_the_anyhow_golden_output() {
    let actual = cases();
    assert_eq!(actual.len(), GOLDEN.len());
    for ((name, values), (golden_name, golden_values)) in actual.iter().zip(GOLDEN) {
        assert_eq!(name, golden_name);
        assert_eq!(values, golden_values, "{name}");
    }
}

#[test]
fn an_error_is_one_pointer_wide() {
    assert_eq!(size_of::<Error>(), size_of::<usize>());
    assert_eq!(size_of::<Result<()>>(), size_of::<usize>());
    assert_eq!(size_of::<Option<Error>>(), size_of::<usize>());
}
