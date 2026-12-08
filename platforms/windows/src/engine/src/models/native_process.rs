use crate::util::error::{ensure, format_err, Result};
#[cfg(windows)]
use crate::util::error::Context;
use crate::util::sync::Mutex;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use fileid_rt::process::{Child, Command};
use crate::resource_scheduler::Lease;

pub(crate) fn configure(command: &mut Command) {
    command.kill_on_drop(true);
    #[cfg(target_os = "linux")]
    unsafe {
        let parent = std::process::id();
        command.pre_exec(move || install_parent_death(parent));
    }
}
#[cfg(target_os = "linux")]
fn install_parent_death(parent: u32) -> std::io::Result<()> {
    unsafe {
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::getppid() as u32 != parent {
            return Err(std::io::Error::other("native runtime parent exited"));
        }
    }
    Ok(())
}

#[derive(Clone, Default)]
struct ExitState {
    exit: Option<std::process::ExitStatus>,
    failure: Option<String>,
}
#[derive(Default)]
struct Resources {
    _resident: Option<Arc<Lease>>,
    work: Option<Arc<Lease>>,
    reaped: bool,
}
#[derive(Clone)]
struct ProcessHandle {
    stop: fileid_rt::sync::watch::Sender<bool>,
    state: fileid_rt::sync::watch::Receiver<ExitState>,
    resources: Arc<Mutex<Resources>>,
}
impl ProcessHandle {
    fn request_stop(&self) { self.stop.send_replace(true); }
    async fn wait(&self, bound: Duration) -> Result<()> {
        let mut state = self.state.clone();
        let wait = async {
            loop {
                let current = state.borrow().clone();
                if let Some(error) = current.failure {
                    return Err(format_err!("Native cleanup failed (reaped={}): {error}", current.exit.is_some()));
                }
                if current.exit.is_some() { return Ok(()); }
                state.changed().await.map_err(|_| format_err!("Native cleanup ended without confirmed reaping"))?;
            }
        };
        fileid_rt::time::timeout(bound, wait).await
            .map_err(|_| format_err!("Native cleanup timed out; exit unconfirmed, ownership/resources retained"))?
    }
}
#[derive(Default)]
struct ProcessRegistry { handles: Vec<ProcessHandle>, closed: bool }
#[derive(Default)]
pub(crate) struct ProcessTracker(Arc<Mutex<ProcessRegistry>>);
impl ProcessTracker {
    pub(crate) fn shared() -> &'static Self {
        static SHARED: std::sync::OnceLock<ProcessTracker> = std::sync::OnceLock::new();
        SHARED.get_or_init(Self::default)
    }
    #[cfg(test)]
    pub(crate) fn has_unreaped(&self) -> bool { self.0.lock().handles.iter().any(|handle| handle.state.borrow().exit.is_none()) }
    pub(crate) fn allows_fallback(&self) -> bool {
        let registry = self.0.lock();
        !registry.closed && registry.handles.iter().all(|handle| {
            let state = handle.state.borrow();
            state.exit.is_some() && state.failure.is_none()
        })
    }
    pub(crate) fn allows_discovery(&self) -> bool {
        let registry = self.0.lock();
        !registry.closed && registry.handles.iter().all(|handle| {
            let state = handle.state.borrow();
            state.failure.is_none() && (state.exit.is_some() || !*handle.stop.borrow())
        })
    }
    pub(crate) async fn shutdown(&self) -> Result<()> {
        let handles = { let mut registry = self.0.lock(); registry.closed = true; registry.handles.clone() };
        for handle in &handles { handle.request_stop(); }
        let mut errors = Vec::new();
        for handle in handles {
            if let Err(error) = handle.wait(Duration::from_secs(6)).await { errors.push(error.to_string()); }
        }
        self.0.lock().handles.retain(|handle| handle.state.borrow().exit.is_none());
        if !errors.is_empty() { return Err(format_err!(errors.join("; "))); }
        Ok(())
    }
}

trait NativeChild: Send + 'static {
    fn start_kill(&mut self) -> std::io::Result<()>;
    fn wait(&mut self) -> Pin<Box<dyn Future<Output = std::io::Result<std::process::ExitStatus>> + Send + '_>>;
}
impl NativeChild for Child {
    fn start_kill(&mut self) -> std::io::Result<()> { Child::start_kill(self) }
    fn wait(&mut self) -> Pin<Box<dyn Future<Output = std::io::Result<std::process::ExitStatus>> + Send + '_>> {
        Box::pin(Child::wait(self))
    }
}
pub(crate) struct OwnedProcess { handle: ProcessHandle, pid: Option<u32> }
impl OwnedProcess {
    pub(crate) fn spawn(command: &mut Command, resources: Option<Arc<Lease>>, tracker: &ProcessTracker) -> Result<Self> {
        let (owned, _, _) = Self::spawn_piped(command, resources, tracker)?;
        Ok(owned)
    }
    pub(crate) fn spawn_piped(command: &mut Command, resources: Option<Arc<Lease>>, tracker: &ProcessTracker)
        -> Result<(Self, Option<fileid_rt::process::ChildStdout>, Option<fileid_rt::process::ChildStderr>)> {
        let mut registry = tracker.0.lock();
        ensure!(!registry.closed, "Native runtime spawning closed at shutdown");
        ensure!(!registry.handles.iter().any(|handle| {
            let state = handle.state.borrow();
            state.failure.is_some() || (*handle.stop.borrow() && state.exit.is_none())
        }), "Native runtime spawning blocked by unconfirmed or failed cleanup");
        configure(command);
        let mut child = command.spawn()?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (ownership, failure) = match ParentOwnership::new(&child) {
            Ok(owned) => (Some(owned), None),
            Err(error) => (None, Some(format!("Native parent ownership: {error}"))),
        };
        let mut owned = Self::own(child, resources, tracker.0.clone(), &mut registry.handles, ownership, failure, Duration::from_secs(5));
        owned.pid = pid;
        Ok((owned, stdout, stderr))
    }
    fn own(mut child: impl NativeChild, resources: Option<Arc<Lease>>, registrations: Arc<Mutex<ProcessRegistry>>,
        handles: &mut Vec<ProcessHandle>, ownership: Option<ParentOwnership>, failure: Option<String>, wait_bound: Duration) -> Self {
        let (stop, mut receive) = fileid_rt::sync::watch::channel(failure.is_some());
        let (status, state) = fileid_rt::sync::watch::channel(ExitState { exit: None, failure });
        let resources = Arc::new(Mutex::new(Resources { _resident: resources, work: None, reaped: false }));
        let handle = ProcessHandle { stop, state, resources: resources.clone() };
        handles.push(handle.clone());
        fileid_rt::spawn(async move {
            #[cfg(windows)]
            let mut ownership = ownership;
            #[cfg(not(windows))]
            let _ = ownership;
            let mut stopping = *receive.borrow();
            loop {
                if stopping
                    && let Err(error) = child.start_kill() {
                        status.send_modify(|s| s.failure = Some(format!("kill failed: {error}")));
                    }
                let outcome = if stopping {
                    match fileid_rt::time::timeout(wait_bound, child.wait()).await {
                        Ok(result) => result.map_err(|error| format!("wait failed: {error}")),
                        Err(_) => Err("wait timed out; exit unconfirmed".into()),
                    }
                } else {
                    fileid_rt::select! {
                        result = child.wait() => result.map_err(|error| format!("wait failed: {error}")),
                        _ = receive.changed() => { stopping = true; continue; },
                    }
                };
                match outcome {
                    Ok(exit) => {
                        // Only confirmed wait releases either startup or inference admission.
                        #[cfg(windows)]
                        drop(ownership.take());
                        *resources.lock() = Resources { _resident: None, work: None, reaped: true };
                        status.send_modify(|s| s.exit = Some(exit));
                        let clean_exit = status.borrow().failure.is_none();
                        if clean_exit {
                            registrations.lock().handles.retain(|registered| {
                                !Arc::ptr_eq(&registered.resources, &resources)
                            });
                        }
                        break;
                    }
                    Err(error) => {
                        fileid_log::error!(%error, "Native cleanup unconfirmed; retaining ownership/resources and retrying");
                        status.send_modify(|s| s.failure = Some(error));
                        stopping = true;
                        fileid_rt::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        });
        Self { handle, pid: None }
    }
    pub(crate) fn poll_exit(&self) -> Result<Option<std::process::ExitStatus>> {
        let state = self.handle.state.borrow();
        if let Some(error) = &state.failure { return Err(format_err!(error.clone())); }
        Ok(state.exit)
    }
    pub(crate) fn retain_work(&self, lease: Arc<Lease>) -> Result<()> {
        let failed = self.handle.state.borrow().failure.is_some();
        let mut resources = self.handle.resources.lock();
        if resources.reaped || failed || *self.handle.stop.borrow() || resources.work.is_some() {
            return Err(format_err!("Native process reaped, cleanup pending, or work already owned"));
        }
        resources.work = Some(lease);
        Ok(())
    }
    pub(crate) fn reusable_idle(&self) -> bool {
        let healthy = { let state = self.handle.state.borrow(); state.failure.is_none() && state.exit.is_none() };
        let stopping = *self.handle.stop.borrow(); let resources = self.handle.resources.lock();
        healthy && !stopping && !resources.reaped && resources.work.is_none()
    }
    pub(crate) fn request_stop(&self) { self.handle.request_stop(); }
    pub(crate) fn pid(&self) -> Option<u32> { self.pid }
    pub(crate) fn release_work(&self) { self.handle.resources.lock().work = None; }
    pub(crate) async fn wait_exit(&self) -> Result<std::process::ExitStatus> {
        self.handle.wait(Duration::from_secs(5)).await?;
        self.handle.state.borrow().exit.ok_or_else(|| format_err!("Native exit unconfirmed"))
    }
    pub(crate) async fn stop_and_wait(&self) -> Result<()> {
        self.handle.request_stop();
        self.handle.wait(Duration::from_secs(6)).await
    }
    pub(crate) async fn shutdown(self) -> Result<()> { self.stop_and_wait().await }
}
impl Drop for OwnedProcess {
    fn drop(&mut self) { self.handle.request_stop(); }
}

#[cfg(not(windows))]
pub(crate) struct ParentOwnership;
#[cfg(not(windows))]
impl ParentOwnership {
    pub(crate) fn new(_child: &Child) -> Result<Self> { Ok(Self) }
}

#[cfg(windows)]
pub(crate) struct ParentOwnership(isize);
#[cfg(windows)]
unsafe impl Send for ParentOwnership {}
#[cfg(windows)]
impl ParentOwnership {
    pub(crate) fn new(child: &Child) -> Result<Self> {
        Self::from_handle(child.raw_handle().context("native child handle")? as isize)
    }
    fn from_handle(process: isize) -> Result<Self> {
        #[repr(C)]
        #[derive(Default)]
        struct BasicLimits {
            process_time: i64, job_time: i64, flags: u32, minimum: usize,
            maximum: usize, active: u32, affinity: usize, priority: u32, scheduling: u32,
        }
        #[repr(C)]
        #[derive(Default)]
        struct ExtendedLimits {
            basic: BasicLimits, io: [u64; 6], process_memory: usize,
            job_memory: usize, peak_process: usize, peak_job: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateJobObjectW(attributes: *const std::ffi::c_void, name: *const u16) -> isize;
            fn SetInformationJobObject(job: isize, class: i32, info: *const std::ffi::c_void, size: u32) -> i32;
            fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
        }
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            ensure!(job != 0, "CreateJobObjectW: {}", std::io::Error::last_os_error());
            let owned = Self(job);
            let mut limits = ExtendedLimits::default();
            limits.basic.flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE owns abrupt parent exit.
            ensure!(SetInformationJobObject(job, 9, &limits as *const _ as *const _, std::mem::size_of_val(&limits) as u32) != 0, "SetInformationJobObject: {}", std::io::Error::last_os_error());
            ensure!(AssignProcessToJobObject(job, process) != 0, "AssignProcessToJobObject: {}", std::io::Error::last_os_error());
            Ok(owned)
        }
    }
}
#[cfg(windows)]
impl Drop for ParentOwnership {
    fn drop(&mut self) {
        #[link(name = "kernel32")]
        unsafe extern "system" { fn CloseHandle(handle: isize) -> i32; }
        unsafe { CloseHandle(self.0); }
    }
}

/// Re-execution of this engine binary as one of its own AVFoundation media
/// workers (the Mac app's `fileidd`), so a decoder crash on a damaged file ends
/// a worker rather than the engine. Only FileID's own executable is started,
/// with a fixed worker flag first; no shell, other program or network.
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
pub(crate) mod self_worker {
    use crate::util::error::{bail, format_err, Context, Result};
    use std::ffi::OsStr;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Worker {
        SampleVideo,
        SampleVideoPool,
        ConvertVideo,
    }

    impl Worker {
        pub(crate) const ALL: [Worker; 3] = [Worker::SampleVideo, Worker::SampleVideoPool, Worker::ConvertVideo];

        pub(crate) fn flag(self) -> &'static str {
            match self {
                Worker::SampleVideo => "--sample-video",
                Worker::SampleVideoPool => "--sample-video-pool",
                Worker::ConvertVideo => "--convert-video",
            }
        }

        pub(crate) fn from_flag(flag: &OsStr) -> Option<Self> {
            Self::ALL.into_iter().find(|worker| OsStr::new(worker.flag()) == flag)
        }
    }

    pub(crate) struct Output {
        pub(crate) status: i32,
        pub(crate) stdout: Vec<u8>,
    }

    fn executable() -> Result<std::path::PathBuf> {
        // Unit tests run inside the test harness; the engine binary sits one
        // folder up in Cargo's target directory.
        #[cfg(test)]
        if let Some(path) = std::env::var_os("FILEID_TEST_ENGINE_PATH") {
            return Ok(path.into());
        }
        let current = std::env::current_exe().context("The engine executable is unavailable")?;
        #[cfg(test)]
        let current = current.parent().and_then(|deps| deps.parent()).context("No target folder")?.join("FileIDEngine");
        Ok(current)
    }

    /// Whether a test can start a worker. `cargo test` also builds a plain `FileIDEngine` beside the test binary, one
    /// without the Apple adapters that does not know the worker flags, so only a binary named by
    /// `FILEID_TEST_ENGINE_PATH` counts.
    #[cfg(all(test, target_os = "macos", feature = "apple-adapters"))]
    pub(crate) fn test_worker_present() -> bool {
        std::env::var_os("FILEID_TEST_ENGINE_PATH").is_some_and(|path| std::path::Path::new(&path).is_file())
    }

    /// Runs `worker` to completion. Stdout (at most `limit` bytes) is returned
    /// with the exit status; the child is killed and an error returned when
    /// `cancel` is set or `timeout` passes.
    pub(crate) fn run(worker: Worker, args: &[&OsStr], timeout: Duration, limit: usize, cancel: &AtomicBool) -> Result<Output> {
        if cancel.load(Ordering::Acquire) {
            bail!("The media worker was cancelled")
        }
        let mut child = Command::new(executable()?)
            .arg(worker.flag())
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("The media worker could not start")?;
        let stdout = child.stdout.take().context("The media worker has no output")?;
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.take(limit as u64 + 1).read_to_end(&mut bytes);
            bytes
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            let stop = if cancel.load(Ordering::Acquire) {
                Some("The media worker was cancelled")
            } else if started.elapsed() > timeout {
                Some("The media worker exceeded its time limit and was stopped")
            } else {
                None
            };
            if let Some(reason) = stop {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                bail!(reason)
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let stdout = reader.join().map_err(|_| format_err!("The media worker output reader failed"))?;
        if stdout.len() > limit {
            bail!("The media worker returned too much output")
        }
        Ok(Output { status: status.code().unwrap_or(-1), stdout })
    }
}

#[cfg(test)]
#[path = "native_owner_integration_tests.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "native_request_accounting_tests.rs"]
mod request_accounting_tests;

#[cfg(test)]
#[path = "fallback_guard_tests.rs"]
mod fallback_guard_tests;

#[cfg(test)]
#[path = "batch_terminal_cleanup_tests.rs"]
mod batch_terminal_cleanup_tests;
