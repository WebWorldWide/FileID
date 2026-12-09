//! `select!`, `join!`, `try_join!` and `pin!`.
//!
//! Each branch's future is pinned on the stack and polled through `Option::as_pin_mut`, so the expansion needs no
//! unsafe code. Branch names come from a fixed list of identifiers, which caps a `select!` at 16 branches and a
//! `join!` at 12 futures.

use std::cell::Cell;

/// A start index in `0..n`, so an unbiased `select!` does not always favour its first branch.
#[doc(hidden)]
pub fn start_index(n: usize) -> usize {
    thread_local! {
        static STATE: Cell<u64> = Cell::new({
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64);
            seed | 1
        });
    }
    STATE.with(|state| {
        let mut x = state.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        state.set(x);
        (x % n.max(1) as u64) as usize
    })
}

/// Waits on several futures and runs the handler of the first to complete whose output matches its pattern; the
/// other futures are dropped first. `biased;` polls branches in order; otherwise the first branch polled varies.
/// A branch with `, if condition` is skipped when the condition is false, and a branch whose output does not match
/// its pattern is disabled. `else` runs when every branch is disabled; without it, that panics.
#[macro_export]
macro_rules! select {
    (biased; $($rest:tt)*) => {
        $crate::__select_parse!(@ true; [(_0 0) (_1 1) (_2 2) (_3 3) (_4 4) (_5 5) (_6 6) (_7 7) (_8 8) (_9 9) (_10 10) (_11 11) (_12 12) (_13 13) (_14 14) (_15 15)]; []; $($rest)*)
    };
    ($($rest:tt)*) => {
        $crate::__select_parse!(@ false; [(_0 0) (_1 1) (_2 2) (_3 3) (_4 4) (_5 5) (_6 6) (_7 7) (_8 8) (_9 9) (_10 10) (_11 11) (_12 12) (_13 13) (_14 14) (_15 15)]; []; $($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __select_parse {
    (@ $biased:tt; $ids:tt; [$($done:tt)*]; else => $else:block $(,)?) => {
        $crate::__select_emit!($biased; [$($done)*]; $else)
    };
    (@ $biased:tt; $ids:tt; [$($done:tt)*]; else => $else:expr $(,)?) => {
        $crate::__select_emit!($biased; [$($done)*]; { $else })
    };
    (@ $biased:tt; $ids:tt; [$($done:tt)*]; $(,)?) => {
        $crate::__select_emit!($biased; [$($done)*]; {
            ::core::panic!("all branches are disabled and there is no else branch")
        })
    };
    (@ $biased:tt; $ids:tt; $done:tt; , $($rest:tt)*) => {
        $crate::__select_parse!(@ $biased; $ids; $done; $($rest)*)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr, if $c:expr => $h:block $($rest:tt)*) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [$c] $h)]; $($rest)*)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr, if $c:expr => $h:expr, $($rest:tt)*) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [$c] { $h })]; $($rest)*)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr, if $c:expr => $h:expr) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [$c] { $h })];)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr => $h:block $($rest:tt)*) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [true] $h)]; $($rest)*)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr => $h:expr, $($rest:tt)*) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [true] { $h })]; $($rest)*)
    };
    (@ $biased:tt; [($id:ident $idx:tt) $($ids:tt)*]; [$($done:tt)*];
        $p:pat = $f:expr => $h:expr) => {
        $crate::__select_parse!(@ $biased; [$($ids)*]; [$($done)* ($id $idx [$p] [$f] [true] { $h })];)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __select_emit {
    ($biased:tt; [$( ($id:ident $idx:tt [$p:pat] [$f:expr] [$c:expr] $h:block) )+]; $else:block) => {{
        #[allow(non_camel_case_types, dead_code)]
        enum __SelectOut<$($id,)+> {
            $($id($id),)+
            Disabled,
            Unused,
        }
        const __SELECT_BRANCHES: usize = [$($idx),+].len();
        let __select_out = {
            $(
                let mut $id = ::core::pin::pin!(if $c {
                    ::core::option::Option::Some(::core::future::IntoFuture::into_future($f))
                } else {
                    ::core::option::Option::None
                });
            )+
            ::core::future::poll_fn(|__cx| {
                let __start = if $biased { 0 } else { $crate::macros::start_index(__SELECT_BRANCHES) };
                let mut __pending = false;
                for __offset in 0..__SELECT_BRANCHES {
                    let mut __branch = __start + __offset;
                    if __branch >= __SELECT_BRANCHES {
                        __branch -= __SELECT_BRANCHES;
                    }
                    $(
                        if __branch == $idx
                            && let ::core::option::Option::Some(__future) = $id.as_mut().as_pin_mut()
                        {
                            let __value = match ::core::future::Future::poll(__future, __cx) {
                                ::core::task::Poll::Ready(__value) => __value,
                                ::core::task::Poll::Pending => {
                                    __pending = true;
                                    continue;
                                }
                            };
                            #[allow(unused_variables, unused_mut, unreachable_patterns)]
                            match &__value {
                                $p => {}
                                _ => {
                                    $id.set(::core::option::Option::None);
                                    continue;
                                }
                            }
                            return ::core::task::Poll::Ready(__SelectOut::$id(__value));
                        }
                    )+
                }
                if __pending {
                    ::core::task::Poll::Pending
                } else {
                    ::core::task::Poll::Ready(__SelectOut::Disabled)
                }
            })
            .await
        };
        match __select_out {
            $(__SelectOut::$id($p) => $h,)+
            __SelectOut::Disabled => $else,
            _ => ::core::unreachable!("select! output did not match its own pattern"),
        }
    }};
}

/// Polls futures concurrently until all complete; returns their outputs as a tuple.
#[macro_export]
macro_rules! join {
    ($($f:expr),+ $(,)?) => {
        $crate::__join!(@ [(_0 __o0) (_1 __o1) (_2 __o2) (_3 __o3) (_4 __o4) (_5 __o5) (_6 __o6) (_7 __o7) (_8 __o8) (_9 __o9) (_10 __o10) (_11 __o11)]; []; $($f),+)
    };
}

/// Like [`join!`] for futures of `Result`: returns the first error as soon as it appears.
#[macro_export]
macro_rules! try_join {
    ($($f:expr),+ $(,)?) => {
        $crate::__try_join!(@ [(_0 __o0) (_1 __o1) (_2 __o2) (_3 __o3) (_4 __o4) (_5 __o5) (_6 __o6) (_7 __o7) (_8 __o8) (_9 __o9) (_10 __o10) (_11 __o11)]; []; $($f),+)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __join {
    (@ [($id:ident $out:ident) $($ids:tt)*]; [$($done:tt)*]; $f:expr $(, $rest:expr)*) => {
        $crate::__join!(@ [$($ids)*]; [$($done)* ($id $out ($f))]; $($rest),*)
    };
    (@ $ids:tt; [$( ($id:ident $out:ident $f:tt) )+];) => {{
        $(
            let mut $id = ::core::pin::pin!(::core::future::IntoFuture::into_future($f));
            let mut $out = ::core::option::Option::None;
        )+
        ::core::future::poll_fn(|__cx| {
            let mut __all = true;
            $(
                if $out.is_none() {
                    match ::core::future::Future::poll($id.as_mut(), __cx) {
                        ::core::task::Poll::Ready(__value) => $out = ::core::option::Option::Some(__value),
                        ::core::task::Poll::Pending => __all = false,
                    }
                }
            )+
            if __all {
                ::core::task::Poll::Ready(($($out.take().expect("join! output"),)+))
            } else {
                ::core::task::Poll::Pending
            }
        })
        .await
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __try_join {
    (@ [($id:ident $out:ident) $($ids:tt)*]; [$($done:tt)*]; $f:expr $(, $rest:expr)*) => {
        $crate::__try_join!(@ [$($ids)*]; [$($done)* ($id $out ($f))]; $($rest),*)
    };
    (@ $ids:tt; [$( ($id:ident $out:ident $f:tt) )+];) => {{
        $(
            let mut $id = ::core::pin::pin!(::core::future::IntoFuture::into_future($f));
            let mut $out = ::core::option::Option::None;
        )+
        ::core::future::poll_fn(|__cx| {
            let mut __all = true;
            $(
                if $out.is_none() {
                    match ::core::future::Future::poll($id.as_mut(), __cx) {
                        ::core::task::Poll::Ready(::core::result::Result::Ok(__value)) => {
                            $out = ::core::option::Option::Some(__value)
                        }
                        ::core::task::Poll::Ready(::core::result::Result::Err(__error)) => {
                            return ::core::task::Poll::Ready(::core::result::Result::Err(__error));
                        }
                        ::core::task::Poll::Pending => __all = false,
                    }
                }
            )+
            if __all {
                ::core::task::Poll::Ready(::core::result::Result::Ok(($($out.take().expect("try_join! output"),)+)))
            } else {
                ::core::task::Poll::Pending
            }
        })
        .await
    }};
}

/// Pins each named local on the stack, shadowing it with a `Pin<&mut _>`.
#[macro_export]
macro_rules! pin {
    ($($x:ident),* $(,)?) => {
        $(
            let mut $x = ::core::pin::pin!($x);
        )*
    };
}
