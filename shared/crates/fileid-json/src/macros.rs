/// Builds a [`Value`](crate::Value) from JSON-like syntax. Keys are string literals or any expression that is
/// `Into<String>`; values are `null`, `true`, `false`, nested `[...]` / `{...}`, or any [`ToJson`](crate::ToJson)
/// expression.
///
/// ```
/// let name = "Ada";
/// let value = fileid_json::json!({"name": name, "tags": ["a", 1, null], "size": 3_u64});
/// assert_eq!(value.to_string(), r#"{"name":"Ada","size":3,"tags":["a",1,null]}"#);
/// ```
#[macro_export]
macro_rules! json {
    (null) => {
        $crate::Value::Null
    };
    (true) => {
        $crate::Value::Bool(true)
    };
    (false) => {
        $crate::Value::Bool(false)
    };
    ([]) => {
        $crate::Value::Array(::std::vec::Vec::new())
    };
    ([ $($tt:tt)+ ]) => {
        $crate::Value::Array($crate::__json_array!([] $($tt)+))
    };
    ({}) => {
        $crate::Value::Object($crate::Map::new())
    };
    ({ $($tt:tt)+ }) => {
        $crate::Value::Object({
            let mut object = $crate::Map::new();
            $crate::__json_object!(object () ($($tt)+));
            object
        })
    };
    ($other:expr) => {
        $crate::ToJson::to_json_value(&$other)
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __json_array {
    ([$($elems:expr,)*]) => {
        ::std::vec![$($elems,)*]
    };
    ([$($elems:expr),*]) => {
        ::std::vec![$($elems),*]
    };
    ([$($elems:expr,)*] null $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!(null)] $($rest)*)
    };
    ([$($elems:expr,)*] true $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!(true)] $($rest)*)
    };
    ([$($elems:expr,)*] false $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!(false)] $($rest)*)
    };
    ([$($elems:expr,)*] [$($array:tt)*] $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!([$($array)*])] $($rest)*)
    };
    ([$($elems:expr,)*] {$($object:tt)*} $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!({$($object)*})] $($rest)*)
    };
    ([$($elems:expr,)*] $next:expr, $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)* $crate::json!($next),] $($rest)*)
    };
    ([$($elems:expr,)*] $last:expr) => {
        $crate::__json_array!([$($elems,)* $crate::json!($last)])
    };
    ([$($elems:expr),*] , $($rest:tt)*) => {
        $crate::__json_array!([$($elems,)*] $($rest)*)
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __json_object {
    ($object:ident () ()) => {};
    ($object:ident [$($key:tt)+] ($value:expr) , $($rest:tt)*) => {
        let _ = $object.insert(($($key)+).into(), $value);
        $crate::__json_object!($object () ($($rest)*));
    };
    ($object:ident [$($key:tt)+] ($value:expr)) => {
        let _ = $object.insert(($($key)+).into(), $value);
    };
    ($object:ident ($($key:tt)+) (: null $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!(null)) $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: true $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!(true)) $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: false $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!(false)) $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: [$($array:tt)*] $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!([$($array)*])) $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: {$($map:tt)*} $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!({$($map)*})) $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: $value:expr , $($rest:tt)*)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!($value)) , $($rest)*);
    };
    ($object:ident ($($key:tt)+) (: $value:expr)) => {
        $crate::__json_object!($object [$($key)+] ($crate::json!($value)));
    };
    ($object:ident () (($key:expr) : $($rest:tt)*)) => {
        $crate::__json_object!($object ($key) (: $($rest)*));
    };
    ($object:ident ($($key:tt)*) ($tt:tt $($rest:tt)*)) => {
        $crate::__json_object!($object ($($key)* $tt) ($($rest)*));
    };
}

/// Implements [`ToJson`](crate::ToJson) and [`FromJson`](crate::FromJson) for a struct with named fields, with
/// serde's derive rules. Fields are listed in declaration order (the order they are written in) with their JSON key:
///
/// ```
/// #[derive(Debug, Default, PartialEq)]
/// struct Scan {
///     root_path: String,
///     note: Option<String>,
///     depth: u32,
///     tags: Vec<String>,
/// }
///
/// fn is_zero(n: &u32) -> bool {
///     *n == 0
/// }
///
/// fileid_json::object!(Scan {
///     root_path: "rootPath",
///     note: "note" [opt],
///     depth: "depth" [default, skip = is_zero],
///     tags: "tags" [default],
/// });
///
/// let scan: Scan = fileid_json::from_str(r#"{"rootPath":"/a","extra":1}"#).unwrap();
/// assert_eq!(scan, Scan { root_path: "/a".into(), ..Scan::default() });
/// assert_eq!(fileid_json::to_string(&scan).unwrap(), r#"{"rootPath":"/a","tags":[]}"#);
/// ```
///
/// Field options (none means required, except that an absent `Option` is `None`):
/// - `default`: absent is `Default::default()`; `default = path`: absent is `path()`;
/// - `skip = path`: not written when `path(&field)` is true;
/// - `opt`: `default, skip = Option::is_none`.
///
/// Container options in brackets after the name: `[deny_unknown_fields]` refuses unknown keys (otherwise they are
/// skipped); `[default]` takes absent fields without their own `default` from `<Self as Default>::default()`.
/// `ser Name` or `de Name` implements one direction only; `ser` accepts lifetime parameters.
#[macro_export]
macro_rules! object {
    (ser $name:ident $(<$($lt:lifetime),+>)? { $($body:tt)* }) => {
        $crate::__object_ser!($name [$($($lt),+)?] { $($body)* });
    };
    (de $name:ident $([$($flag:ident),*])? { $($body:tt)* }) => {
        $crate::__object_de!($name [$($($flag),*)?] { $($body)* });
    };
    ($name:ident $([$($flag:ident),*])? { $($body:tt)* }) => {
        $crate::__object_ser!($name [] { $($body)* });
        $crate::__object_de!($name [$($($flag),*)?] { $($body)* });
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_ser {
    ($name:ident [$($lt:lifetime),*] { $($field:ident : $key:literal $([$($attr:ident $(= $val:path)?),* $(,)?])?),* $(,)? }) => {
        impl<$($lt),*> $crate::ToJson for $name<$($lt),*> {
            fn write_json(&self, out: &mut ::std::vec::Vec<u8>) {
                let start = out.len();
                $(
                    if !$crate::__object_skip!(self.$field; $($($attr $(= $val)?),*)?) {
                        $crate::ser::key(out, start, ::core::concat!("\"", $key, "\":"));
                        $crate::ToJson::write_json(&self.$field, out);
                    }
                )*
                $crate::ser::end_object(out, start);
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_skip {
    ($v:expr;) => {
        false
    };
    ($v:expr; skip = $p:path $(, $($rest:tt)*)?) => {
        $p(&$v)
    };
    ($v:expr; opt $(, $($rest:tt)*)?) => {
        ::core::option::Option::is_none(&$v)
    };
    ($v:expr; $other:ident $(= $val:path)? $(, $($rest:tt)*)?) => {
        $crate::__object_skip!($v; $($($rest)*)?)
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_de {
    ($name:ident $flags:tt { $($field:ident : $key:literal $([$($attr:ident $(= $val:path)?),* $(,)?])?),* $(,)? }) => {
        impl $crate::FromJson for $name {
            fn from_json(p: &mut $crate::Parser<'_>) -> $crate::Result<Self> {
                $(let mut $field = ::core::option::Option::None;)*
                p.begin_object(::core::concat!("struct ", ::core::stringify!($name)))?;
                while let ::core::option::Option::Some(key) = p.next_key()? {
                    match &*key {
                        $($key => {
                            if $field.is_some() {
                                return ::core::result::Result::Err(p.key_error($crate::Error::duplicate_field($key)));
                            }
                            $field = ::core::option::Option::Some($crate::FromJson::from_json(p)?);
                        })*
                        other => $crate::__object_unknown!(p, other, [$($key),*], $flags),
                    }
                }
                $crate::__object_container_default!(container_default; $flags);
                ::core::result::Result::Ok(Self {
                    $($field: match $field {
                        ::core::option::Option::Some(value) => value,
                        ::core::option::Option::None => $crate::__object_absent!(
                            $key, container_default.$field, $flags; $($($attr $(= $val)?),*)?
                        )?,
                    },)*
                })
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_unknown {
    ($p:ident, $other:ident, [$($key:literal),*], []) => {
        $p.skip_value()?
    };
    ($p:ident, $other:ident, [$($key:literal),*], [deny_unknown_fields $(, $($rest:ident),*)?]) => {
        return ::core::result::Result::Err($p.key_error($crate::Error::unknown_field($other, &[$($key),*])))
    };
    ($p:ident, $other:ident, [$($key:literal),*], [$flag:ident $(, $($rest:ident),*)?]) => {
        $crate::__object_unknown!($p, $other, [$($key),*], [$($($rest),*)?])
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_container_default {
    ($d:ident; []) => {};
    ($d:ident; [default $(, $($rest:ident),*)?]) => {
        let $d = <Self as ::core::default::Default>::default();
    };
    ($d:ident; [$flag:ident $(, $($rest:ident),*)?]) => {
        $crate::__object_container_default!($d; [$($($rest),*)?])
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_absent {
    ($key:literal, $from:expr, $flags:tt; default $(, $($rest:tt)*)?) => {
        ::core::result::Result::<_, $crate::Error>::Ok(::core::default::Default::default())
    };
    ($key:literal, $from:expr, $flags:tt; opt $(, $($rest:tt)*)?) => {
        ::core::result::Result::<_, $crate::Error>::Ok(::core::option::Option::None)
    };
    ($key:literal, $from:expr, $flags:tt; default = $p:path $(, $($rest:tt)*)?) => {
        ::core::result::Result::<_, $crate::Error>::Ok($p())
    };
    ($key:literal, $from:expr, $flags:tt; $other:ident $(= $val:path)? $(, $($rest:tt)*)?) => {
        $crate::__object_absent!($key, $from, $flags; $($($rest)*)?)
    };
    ($key:literal, $from:expr, $flags:tt;) => {
        $crate::__object_container_absent!($key, $from; $flags)
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __object_container_absent {
    ($key:literal, $from:expr; []) => {
        $crate::FromJson::absent($key)
    };
    ($key:literal, $from:expr; [default $(, $($rest:ident),*)?]) => {
        ::core::result::Result::<_, $crate::Error>::Ok($from)
    };
    ($key:literal, $from:expr; [$flag:ident $(, $($rest:ident),*)?]) => {
        $crate::__object_container_absent!($key, $from; [$($($rest),*)?])
    };
}

/// Implements [`ToJson`](crate::ToJson) and [`FromJson`](crate::FromJson) for a fieldless enum written as strings:
/// `string_enum!(Phase { Discovering = "discovering", PostScan = "postScan" })`.
#[macro_export]
macro_rules! string_enum {
    ($name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        impl $crate::ToJson for $name {
            fn write_json(&self, out: &mut ::std::vec::Vec<u8>) {
                out.extend_from_slice(match self {
                    $(Self::$variant => ::core::concat!("\"", $text, "\""),)*
                }.as_bytes());
            }
            fn to_json_value(&self) -> $crate::Value {
                $crate::Value::String(::std::string::String::from(match self {
                    $(Self::$variant => $text,)*
                }))
            }
        }
        impl $crate::FromJson for $name {
            fn from_json(p: &mut $crate::Parser<'_>) -> $crate::Result<Self> {
                let text = p.variant_name()?;
                match &*text {
                    $($text => ::core::result::Result::Ok(Self::$variant),)*
                    other => ::core::result::Result::Err($crate::Error::unknown_variant(other, &[$($text),*])),
                }
            }
        }
    };
}

/// Implements [`ToJson`](crate::ToJson) and [`FromJson`](crate::FromJson) for an enum of one-field variants in
/// serde's externally tagged form, `{"tag": payload}`:
/// `tagged_union!(Command { Shutdown = "shutdown", StartScan = "startScan" })`.
#[macro_export]
macro_rules! tagged_union {
    ($name:ident { $($variant:ident = $tag:literal),* $(,)? }) => {
        impl $crate::ToJson for $name {
            fn write_json(&self, out: &mut ::std::vec::Vec<u8>) {
                match self {
                    $(Self::$variant(payload) => {
                        out.extend_from_slice(::core::concat!("{\"", $tag, "\":").as_bytes());
                        $crate::ToJson::write_json(payload, out);
                    })*
                }
                out.push(b'}');
            }
        }
        impl $crate::FromJson for $name {
            fn from_json(p: &mut $crate::Parser<'_>) -> $crate::Result<Self> {
                let tag = p.begin_tagged(&[$($tag),*])?;
                let value = match &*tag {
                    $($tag => Self::$variant($crate::FromJson::from_json(p)?),)*
                    other => {
                        return ::core::result::Result::Err(p.key_error($crate::Error::unknown_variant(other, &[$($tag),*])));
                    }
                };
                p.end_tagged()?;
                ::core::result::Result::Ok(value)
            }
        }
    };
}
