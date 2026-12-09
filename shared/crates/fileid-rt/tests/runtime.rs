use fileid_rt::runtime::{Builder, Handle, RuntimeFlavor};
use fileid_rt::sync::{Mutex, Notify, OnceCell, Semaphore, mpsc, oneshot, watch};
use fileid_rt::time::{Duration, Instant, MissedTickBehavior, interval, sleep, timeout};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[fileid_rt::test]
async fn spawned_tasks_return_their_output() {
    let handles: Vec<_> = (0..100).map(|i| fileid_rt::spawn(async move { i * 2 })).collect();
    let mut sum = 0;
    for handle in handles {
        sum += handle.await.unwrap();
    }
    assert_eq!(sum, (0..100).map(|i| i * 2).sum::<i32>());
}

#[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
async fn tasks_spread_over_workers_and_wake_each_other() {
    let (tx, mut rx) = mpsc::channel::<u32>(4);
    let producers: Vec<_> = (0..8)
        .map(|p| {
            let tx = tx.clone();
            fileid_rt::spawn(async move {
                for i in 0..1000 {
                    tx.send(p * 1000 + i).await.unwrap();
                }
            })
        })
        .collect();
    drop(tx);
    let mut seen = 0u64;
    while let Some(v) = rx.recv().await {
        seen += u64::from(v);
    }
    for p in producers {
        p.await.unwrap();
    }
    assert_eq!(seen, (0..8000u64).sum::<u64>());
}

#[fileid_rt::test]
async fn a_panicking_task_reports_a_panic() {
    let error = fileid_rt::spawn(async { panic!("boom") }).await.unwrap_err();
    assert!(error.is_panic());
    assert!(error.to_string().contains("boom"), "{error}");
    let payload = error.into_panic();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom"));
}

#[fileid_rt::test]
async fn abort_cancels_a_pending_task_and_drops_its_future() {
    struct Flag(Arc<AtomicBool>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Flag(dropped.clone());
    let handle = fileid_rt::spawn(async move {
        let _flag = flag;
        std::future::pending::<()>().await;
    });
    fileid_rt::task::yield_now().await;
    handle.abort();
    let error = handle.await.unwrap_err();
    assert!(error.is_cancelled());
    assert!(dropped.load(Ordering::SeqCst));
}

#[fileid_rt::test]
async fn spawn_blocking_runs_off_the_runtime_with_its_context() {
    let (flavor, value) = fileid_rt::task::spawn_blocking(|| {
        let flavor = Handle::current().runtime_flavor();
        (flavor, std::thread::current().name().map(str::to_string))
    })
    .await
    .unwrap();
    assert_eq!(flavor, RuntimeFlavor::CurrentThread);
    assert_eq!(value.as_deref(), Some("fileid-rt-blocking"));
    let error = fileid_rt::task::spawn_blocking(|| panic!("blocking boom"))
        .await
        .unwrap_err();
    assert!(error.is_panic());
}

#[fileid_rt::test(flavor = "multi_thread", worker_threads = 1)]
async fn block_in_place_lets_other_tasks_run() {
    let started = Arc::new(AtomicBool::new(false));
    let other = {
        let started = started.clone();
        fileid_rt::spawn(async move {
            started.store(true, Ordering::SeqCst);
        })
    };
    let ran = fileid_rt::spawn(async move {
        fileid_rt::task::block_in_place(|| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !started.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            started.load(Ordering::SeqCst)
        })
    });
    assert!(ran.await.unwrap());
    other.await.unwrap();
}

#[test]
fn handle_block_on_from_a_plain_thread_uses_the_runtime() {
    let runtime = Builder::new_multi_thread().worker_threads(2).build().unwrap();
    let handle = runtime.handle().clone();
    let out = std::thread::spawn(move || {
        handle.block_on(async {
            let inner = fileid_rt::spawn(async { 7 });
            sleep(Duration::from_millis(5)).await;
            inner.await.unwrap()
        })
    })
    .join()
    .unwrap();
    assert_eq!(out, 7);
}

#[test]
fn dropping_the_runtime_drops_pending_tasks() {
    let dropped = Arc::new(AtomicUsize::new(0));
    struct Count(Arc<AtomicUsize>);
    impl Drop for Count {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let runtime = Builder::new_multi_thread().worker_threads(2).build().unwrap();
    for _ in 0..10 {
        let count = Count(dropped.clone());
        runtime.spawn(async move {
            let _count = count;
            sleep(Duration::from_secs(3600)).await;
        });
    }
    runtime.block_on(sleep(Duration::from_millis(20)));
    runtime.shutdown_timeout(Duration::ZERO);
    assert_eq!(dropped.load(Ordering::SeqCst), 10);
}

#[fileid_rt::test]
async fn sleeps_and_timeouts_keep_time() {
    let start = Instant::now();
    sleep(Duration::from_millis(30)).await;
    assert!(start.elapsed() >= Duration::from_millis(30));
    assert!(
        timeout(Duration::from_millis(20), std::future::pending::<()>())
            .await
            .is_err()
    );
    assert_eq!(timeout(Duration::from_secs(5), async { 3 }).await.unwrap(), 3);
    let many: Vec<_> = (0..200)
        .map(|i| fileid_rt::spawn(sleep(Duration::from_millis(i % 20))))
        .collect();
    for handle in many {
        handle.await.unwrap();
    }
}

#[fileid_rt::test]
async fn interval_first_tick_is_immediate_and_delay_restarts_the_period() {
    let mut ticks = interval(Duration::from_millis(20));
    let start = Instant::now();
    ticks.tick().await;
    assert!(start.elapsed() < Duration::from_millis(15));
    ticks.tick().await;
    assert!(start.elapsed() >= Duration::from_millis(20));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    std::thread::sleep(Duration::from_millis(50));
    ticks.tick().await;
    let late = Instant::now();
    ticks.tick().await;
    assert!(late.elapsed() >= Duration::from_millis(15));
}

#[fileid_rt::test]
async fn select_honours_bias_conditions_patterns_and_else() {
    let mut order = Vec::new();
    for _ in 0..3 {
        fileid_rt::select! {
            biased;
            () = std::future::ready(()) => order.push(1),
            () = std::future::ready(()) => order.push(2),
        }
    }
    assert_eq!(order, [1, 1, 1]);

    let enabled = false;
    let picked = fileid_rt::select! {
        v = std::future::ready(1), if enabled => v,
        v = async { 2 } => v,
    };
    assert_eq!(picked, 2);

    let (tx, mut rx) = mpsc::channel::<u32>(1);
    drop(tx);
    let picked = fileid_rt::select! {
        Some(v) = rx.recv() => v,
        else => 99,
    };
    assert_eq!(picked, 99);

    let mut fut = Box::pin(sleep(Duration::from_millis(10)));
    let mut loops = 0;
    loop {
        fileid_rt::select! {
            _ = &mut fut => break,
            _ = fileid_rt::task::yield_now() => { loops += 1; continue; },
        }
    }
    assert!(loops > 0);
}

#[fileid_rt::test]
async fn join_and_try_join() {
    let (a, b, c) = fileid_rt::join!(async { 1 }, async { "two" }, sleep(Duration::from_millis(1)));
    assert_eq!((a, b, c), (1, "two", ()));
    let ok: Result<(u8, u8), &str> = fileid_rt::try_join!(async { Ok(1) }, async { Ok(2) });
    assert_eq!(ok, Ok((1, 2)));
    let err: Result<(u8, u8), &str> = fileid_rt::try_join!(async { Err("first") }, std::future::pending());
    assert_eq!(err, Err("first"));
    let fut = async { 5 };
    fileid_rt::pin!(fut);
    assert_eq!(fut.as_mut().await, 5);
}

#[fileid_rt::test]
async fn mutex_is_fifo_and_a_dropped_waiter_gives_way() {
    let mutex = Arc::new(Mutex::new(Vec::new()));
    let guard = mutex.lock().await;
    let mut waiters = Vec::new();
    for i in 0..5 {
        let mutex = mutex.clone();
        waiters.push(fileid_rt::spawn(async move { mutex.lock().await.push(i) }));
        fileid_rt::task::yield_now().await;
    }
    {
        let lock = mutex.lock();
        assert!(timeout(Duration::from_millis(5), lock).await.is_err());
    }
    assert!(mutex.try_lock().is_err());
    drop(guard);
    for waiter in waiters {
        waiter.await.unwrap();
    }
    assert_eq!(*mutex.lock().await, [0, 1, 2, 3, 4]);
    let owned = mutex.clone().lock_owned().await;
    assert_eq!(owned.len(), 5);
    drop(owned);
    let mut plain = Mutex::new(1);
    *plain.get_mut() += 1;
    assert_eq!(plain.into_inner(), 2);
}

#[fileid_rt::test]
async fn a_status_timeout_keeps_the_waiters_place_in_line() {
    let mutex = Arc::new(Mutex::new(()));
    let first = mutex.clone().lock_owned().await;
    let mut early = Box::pin(mutex.lock());
    assert!(timeout(Duration::from_millis(5), early.as_mut()).await.is_err());
    let later = {
        let mutex = mutex.clone();
        fileid_rt::spawn(async move { drop(mutex.lock().await) })
    };
    fileid_rt::task::yield_now().await;
    drop(first);
    let guard = early.await;
    assert!(!later.is_finished());
    drop(guard);
    later.await.unwrap();
}

#[fileid_rt::test]
async fn semaphore_counts_permits() {
    let semaphore = Arc::new(Semaphore::new(2));
    let a = semaphore.acquire().await.unwrap();
    let b = semaphore.clone().acquire_owned().await.unwrap();
    assert_eq!(semaphore.available_permits(), 0);
    assert!(semaphore.try_acquire().is_err());
    drop(a);
    assert_eq!(semaphore.available_permits(), 1);
    drop(b);
    semaphore.close();
    assert!(semaphore.acquire().await.is_err());
}

#[fileid_rt::test]
async fn notify_one_stores_a_permit_and_notify_waiters_reaches_unpolled_futures() {
    let notify = Notify::new();
    notify.notify_one();
    notify.notified().await;

    let early = notify.notified();
    notify.notify_waiters();
    timeout(Duration::from_secs(1), early).await.unwrap();
    assert!(timeout(Duration::from_millis(5), notify.notified()).await.is_err());

    let notify = Arc::new(Notify::new());
    let waiter = {
        let notify = notify.clone();
        fileid_rt::spawn(async move { notify.notified().await })
    };
    fileid_rt::task::yield_now().await;
    notify.notify_one();
    timeout(Duration::from_secs(1), waiter).await.unwrap().unwrap();

    let enabled = notify.notified();
    fileid_rt::pin!(enabled);
    enabled.as_mut().enable();
    notify.notify_one();
    timeout(Duration::from_secs(1), enabled).await.unwrap();
}

#[fileid_rt::test]
async fn oneshot_delivers_or_reports_closure() {
    let (tx, rx) = oneshot::channel();
    tx.send(5).unwrap();
    assert_eq!(rx.await.unwrap(), 5);
    let (tx, rx) = oneshot::channel::<u8>();
    drop(tx);
    assert!(rx.await.is_err());
    let (tx, rx) = oneshot::channel::<u8>();
    drop(rx);
    assert!(tx.is_closed());
    assert_eq!(tx.send(1), Err(1));
    let (mut tx, rx) = oneshot::channel::<u8>();
    let closed = fileid_rt::spawn(async move { tx.closed().await });
    fileid_rt::task::yield_now().await;
    drop(rx);
    closed.await.unwrap();
}

#[fileid_rt::test]
async fn bounded_channels_apply_backpressure_and_close() {
    let (tx, mut rx) = mpsc::channel::<u32>(2);
    tx.try_send(1).unwrap();
    tx.send(2).await.unwrap();
    assert!(matches!(tx.try_send(3), Err(mpsc::error::TrySendError::Full(3))));
    assert!(timeout(Duration::from_millis(5), tx.send(3)).await.is_err());
    assert_eq!(rx.recv().await, Some(1));
    tx.send(3).await.unwrap();
    rx.close();
    assert!(tx.send(4).await.is_err());
    assert_eq!(rx.recv().await, Some(2));
    assert_eq!(rx.recv().await, Some(3));
    assert_eq!(rx.recv().await, None);

    let (tx, mut rx) = mpsc::channel::<u32>(1);
    let writer = std::thread::spawn(move || {
        for i in 0..100 {
            tx.blocking_send(i).unwrap();
        }
    });
    let mut got = Vec::new();
    while let Some(v) = rx.recv().await {
        got.push(v);
    }
    writer.join().unwrap();
    assert_eq!(got, (0..100).collect::<Vec<_>>());

    let (tx, mut rx) = mpsc::unbounded_channel();
    tx.send(1).unwrap();
    assert_eq!(rx.try_recv(), Ok(1));
    assert_eq!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty));
    drop(tx);
    assert_eq!(rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected));
}

#[fileid_rt::test]
async fn watch_receivers_see_changes_and_closure() {
    let (tx, mut rx) = watch::channel(0);
    let mut second = tx.subscribe();
    tx.send(1).unwrap();
    rx.changed().await.unwrap();
    assert_eq!(*rx.borrow_and_update(), 1);
    assert!(second.has_changed().unwrap());
    tx.send_modify(|v| *v += 1);
    second.changed().await.unwrap();
    assert_eq!(*second.borrow(), 2);
    let waiter = fileid_rt::spawn(async move { rx.changed().await });
    fileid_rt::task::yield_now().await;
    drop(tx);
    assert!(waiter.await.unwrap().is_ok());
    assert!(second.changed().await.is_err());

    let (tx, rx) = watch::channel(());
    drop(rx);
    assert!(tx.send(()).is_err());
    assert_eq!(tx.send_replace(()), ());
}

#[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_cell_runs_one_initializer() {
    let cell = Arc::new(OnceCell::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let tasks: Vec<_> = (0..16)
        .map(|_| {
            let (cell, calls) = (cell.clone(), calls.clone());
            fileid_rt::spawn(async move {
                *cell
                    .get_or_init(|| async {
                        calls.fetch_add(1, Ordering::SeqCst);
                        sleep(Duration::from_millis(5)).await;
                        42
                    })
                    .await
            })
        })
        .collect();
    for task in tasks {
        assert_eq!(task.await.unwrap(), 42);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let failing: OnceCell<u8> = OnceCell::new();
    assert!(failing.get_or_try_init(|| async { Err::<u8, ()>(()) }).await.is_err());
    assert_eq!(*failing.get_or_try_init(|| async { Ok::<u8, ()>(3) }).await.unwrap(), 3);
}

#[fileid_rt::test]
async fn yield_now_lets_others_run_on_a_current_thread_runtime() {
    let flag = Arc::new(AtomicBool::new(false));
    let other = {
        let flag = flag.clone();
        fileid_rt::spawn(async move { flag.store(true, Ordering::SeqCst) })
    };
    fileid_rt::task::yield_now().await;
    assert!(flag.load(Ordering::SeqCst));
    other.await.unwrap();
}

#[fileid_rt::main(flavor = "current_thread")]
async fn async_main_returns(value: ()) -> u8 {
    let () = value;
    4
}

#[test]
fn main_attribute_builds_a_runtime() {
    assert_eq!(async_main_returns(()), 4);
}

#[fileid_rt::test]
async fn a_watch_stays_open_until_every_sender_is_gone() {
    let (tx, mut rx) = fileid_rt::sync::watch::channel(0);
    let second = tx.clone();
    drop(tx);
    second.send(5).unwrap();
    assert!(rx.changed().await.is_ok());
    assert_eq!(*rx.borrow(), 5);
    drop(second);
    assert!(rx.changed().await.is_err());
}

#[test]
fn mutex_guards_stay_pointer_sized() {
    type Big = [u8; 4096];
    assert!(std::mem::size_of::<fileid_rt::sync::OwnedMutexGuard<Big>>() <= 3 * std::mem::size_of::<usize>());
    assert!(std::mem::size_of::<fileid_rt::sync::MutexGuard<'static, Big>>() <= 3 * std::mem::size_of::<usize>());
    let mutex = fileid_rt::sync::Mutex::new([7u8; 4096]);
    for round in 0..3u8 {
        let mut guard = mutex.try_lock().unwrap();
        assert_eq!(guard[0], 7 + round);
        guard[0] += 1;
    }
    assert_eq!(mutex.into_inner()[0], 10);
}
