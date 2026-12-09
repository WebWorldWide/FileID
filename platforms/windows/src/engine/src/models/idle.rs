use crate::util::error::Result;
use crate::util::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const PARK_AFTER: Duration = Duration::from_secs(300);
const SWEEP_EVERY: Duration = Duration::from_secs(30);

pub trait Park: Sync {
    fn park_idle(&self, now: Instant) -> bool;
}

static SLOTS: Mutex<Vec<&'static dyn Park>> = Mutex::new(Vec::new());
static SWEEPER: AtomicBool = AtomicBool::new(false);

pub struct IdleSlot<T> {
    name: &'static str,
    idle: Duration,
    registered: AtomicBool,
    state: Mutex<Option<(T, Instant)>>,
}

impl<T: Send> IdleSlot<T> {
    pub const fn new(name: &'static str, idle: Duration) -> Self {
        Self { name, idle, registered: AtomicBool::new(false), state: Mutex::new(None) }
    }

    /// A failed load leaves the slot empty so the next use retries.
    pub fn with<R>(&'static self, load: impl FnOnce() -> Result<T>, work: impl FnOnce(&mut T) -> R) -> Result<R> {
        self.register();
        let mut state = self.state.lock();
        if state.is_none() {
            *state = Some((load()?, Instant::now()));
            fileid_log::debug!(model = self.name, "model loaded");
        }
        let (value, _) = state.as_mut().expect("loaded above");
        let result = work(value);
        if let Some((_, used)) = state.as_mut() {
            *used = Instant::now();
        }
        Ok(result)
    }

    pub fn peek<R>(&self, work: impl FnOnce(&T) -> R) -> Option<R> {
        let mut state = self.state.lock();
        let (value, used) = state.as_mut()?;
        *used = Instant::now();
        Some(work(value))
    }

    pub fn put(&'static self, value: T) {
        self.register();
        let replaced = self.state.lock().replace((value, Instant::now()));
        drop(replaced);
    }

    pub fn clear(&self) -> bool {
        let parked = self.state.lock().take();
        parked.is_some()
    }

    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.state.lock().is_some()
    }

    fn register(&'static self) {
        if self.registered.swap(true, Ordering::AcqRel) {
            return;
        }
        SLOTS.lock().push(self);
        if !SWEEPER.swap(true, Ordering::AcqRel) {
            let started = std::thread::Builder::new().name("fileid-model-park".into()).spawn(|| loop {
                std::thread::sleep(SWEEP_EVERY);
                sweep(Instant::now());
            });
            if let Err(error) = started {
                SWEEPER.store(false, Ordering::Release);
                fileid_log::warn!(?error, "model park sweeper did not start; idle models stay loaded");
            }
        }
    }
}

impl<T: Send> Park for IdleSlot<T> {
    /// Never waits: a slot in use is not idle.
    fn park_idle(&self, now: Instant) -> bool {
        let Some(mut state) = self.state.try_lock() else { return false };
        let idle = state.as_ref().is_some_and(|(_, used)| now.saturating_duration_since(*used) >= self.idle);
        let parked = if idle { state.take() } else { None };
        drop(state);
        let freed = parked.is_some();
        drop(parked);
        if freed {
            fileid_log::info!(model = self.name, "idle model parked");
        }
        freed
    }
}

pub fn sweep(now: Instant) -> usize {
    let slots: Vec<&'static dyn Park> = SLOTS.lock().clone();
    slots.into_iter().filter(|slot| slot.park_idle(now)).count()
}

#[cfg(test)]
mod tests {
    use crate::util::error::bail;
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Model(&'static AtomicUsize);
    impl Drop for Model {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn parks_after_the_idle_period_and_reloads_on_next_use() {
        let _sweeps = SWEEPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        static LOADS: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        static SLOT: IdleSlot<Model> = IdleSlot::new("test-model", Duration::from_secs(60));
        let load = || {
            LOADS.fetch_add(1, Ordering::SeqCst);
            Ok(Model(&DROPS))
        };
        assert_eq!(SLOT.with(load, |_| 7).unwrap(), 7);
        SLOT.with(load, |_| ()).unwrap();
        assert_eq!(LOADS.load(Ordering::SeqCst), 1, "a loaded model is reused");
        let start = Instant::now();
        assert!(!SLOT.park_idle(start + Duration::from_secs(59)));
        assert!(SLOT.is_loaded());
        assert!(SLOT.park_idle(start + Duration::from_secs(61)));
        assert!(!SLOT.is_loaded());
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "parking frees the model");
        assert!(!SLOT.park_idle(start + Duration::from_secs(600)), "an empty slot has nothing to park");
        SLOT.with(load, |_| ()).unwrap();
        assert_eq!(LOADS.load(Ordering::SeqCst), 2, "next use reloads");
        assert!(sweep(Instant::now() + Duration::from_secs(61)) >= 1);
        assert!(!SLOT.is_loaded());
    }

    /// Held by tests that sweep every registered slot, and by tests a sweep would disturb.
    static SWEEPS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn using_a_model_restarts_its_idle_period() {
        let _sweeps = SWEEPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A minute's idle period and explicit instants: the background sweeper never parks it mid-test.
        static SLOT: IdleSlot<u32> = IdleSlot::new("test-restart", Duration::from_secs(60));
        SLOT.with(|| Ok(1), |_| ()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        SLOT.with(|| Ok(1), |_| ()).unwrap();
        let used = Instant::now();
        assert!(!SLOT.park_idle(used + Duration::from_millis(59_900)), "60.1 s since the load but 59.9 s since the last use");
        assert!(SLOT.is_loaded());
        assert!(SLOT.park_idle(used + Duration::from_secs(60)), "60 s since the last use parks it");
    }

    #[test]
    fn a_value_can_be_put_peeked_and_cleared_without_a_loader() {
        static SLOT: IdleSlot<u32> = IdleSlot::new("test-put", Duration::from_secs(60));
        assert_eq!(SLOT.peek(|v| *v), None);
        SLOT.put(5);
        SLOT.put(6);
        assert_eq!(SLOT.peek(|v| *v), Some(6));
        assert!(SLOT.park_idle(Instant::now() + Duration::from_secs(61)), "a put value parks like a loaded one");
        SLOT.put(7);
        assert!(SLOT.clear());
        assert!(!SLOT.clear() && !SLOT.is_loaded());
    }

    #[test]
    fn a_model_in_use_is_never_parked_and_a_failed_load_retries() {
        static SLOT: IdleSlot<u32> = IdleSlot::new("test-busy", Duration::ZERO);
        assert!(SLOT.with(|| bail!("weights missing"), |_| ()).is_err());
        assert!(!SLOT.is_loaded());
        SLOT.with(
            || Ok(1),
            |_| assert!(!SLOT.park_idle(Instant::now() + Duration::from_secs(3600))),
        )
        .unwrap();
        assert!(SLOT.park_idle(Instant::now()));
    }
}
