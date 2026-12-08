use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::task::{Context, Poll};

/// Drives `future` to completion, turning a panic in any of its polls into `Err(payload)`.
pub(crate) fn catch_panic<F: Future>(future: F) -> CatchPanic<F> {
    CatchPanic(future)
}

pub(crate) struct CatchPanic<F>(F);

impl<F: Future> Future for CatchPanic<F> {
    type Output = Result<F::Output, Box<dyn Any + Send>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: the inner future is only reached through this pinned projection and `CatchPanic` has no `Drop`.
        let inner = unsafe { self.map_unchecked_mut(|s| &mut s.0) };
        match catch_unwind(AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Err(payload) => Poll::Ready(Err(payload)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::catch_panic;

    #[fileid_rt::test]
    async fn returns_the_output_of_a_future_that_completes() {
        let value = catch_panic(async {
            fileid_rt::task::yield_now().await;
            7
        })
        .await;
        assert_eq!(value.unwrap(), 7);
    }

    #[fileid_rt::test]
    async fn turns_a_panic_before_the_first_await_into_an_error() {
        let outcome = catch_panic(async { panic!("boom") }).await;
        let payload = outcome.unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom"));
    }

    #[fileid_rt::test]
    async fn turns_a_panic_after_an_await_into_an_error() {
        let outcome = catch_panic(async {
            fileid_rt::task::yield_now().await;
            panic!("late")
        })
        .await;
        assert!(outcome.is_err());
    }
}
