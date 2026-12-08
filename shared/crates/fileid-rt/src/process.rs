//! Child processes. Pipes are read and written on the blocking pool; `wait` parks on a watcher thread that learns of
//! the exit without reaping, so the child can still be killed by `Child` until `Child` itself reaps it.

use crate::io::{AsyncRead, AsyncReadExt, AsyncWrite, Blocking};
use crate::lock;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::process::{ExitStatus, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

#[derive(Debug)]
pub struct Command {
    std: std::process::Command,
    kill_on_drop: bool,
}

impl Command {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            std: std::process::Command::new(program),
            kill_on_drop: false,
        }
    }

    pub fn as_std(&self) -> &std::process::Command {
        &self.std
    }

    /// For platform extensions such as `CommandExt::pre_exec`.
    pub fn as_std_mut(&mut self) -> &mut std::process::Command {
        &mut self.std
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.std.arg(arg);
        self
    }

    pub fn args<I, S>(&mut self, args: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.std.args(args);
        self
    }

    pub fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Self {
        self.std.env(key, value);
        self
    }

    pub fn envs<I, K, V>(&mut self, vars: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        self.std.envs(vars);
        self
    }

    pub fn env_remove(&mut self, key: impl AsRef<OsStr>) -> &mut Self {
        self.std.env_remove(key);
        self
    }

    pub fn env_clear(&mut self) -> &mut Self {
        self.std.env_clear();
        self
    }

    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Self {
        self.std.current_dir(dir);
        self
    }

    pub fn stdin(&mut self, cfg: impl Into<Stdio>) -> &mut Self {
        self.std.stdin(cfg);
        self
    }

    pub fn stdout(&mut self, cfg: impl Into<Stdio>) -> &mut Self {
        self.std.stdout(cfg);
        self
    }

    pub fn stderr(&mut self, cfg: impl Into<Stdio>) -> &mut Self {
        self.std.stderr(cfg);
        self
    }

    /// Kill the child if its [`Child`] is dropped before the child exits.
    pub fn kill_on_drop(&mut self, on: bool) -> &mut Self {
        self.kill_on_drop = on;
        self
    }

    #[cfg(unix)]
    pub fn process_group(&mut self, pgroup: i32) -> &mut Self {
        std::os::unix::process::CommandExt::process_group(&mut self.std, pgroup);
        self
    }

    /// Runs `f` in the child after fork and before exec.
    ///
    /// # Safety
    /// The same contract as [`std::os::unix::process::CommandExt::pre_exec`]: `f` may only call async-signal-safe functions.
    #[cfg(unix)]
    #[allow(unsafe_code)]
    pub unsafe fn pre_exec<F>(&mut self, f: F) -> &mut Self
    where
        F: FnMut() -> io::Result<()> + Send + Sync + 'static,
    {
        // SAFETY: the caller upholds CommandExt::pre_exec's contract, which this forwards unchanged.
        unsafe { std::os::unix::process::CommandExt::pre_exec(&mut self.std, f) };
        self
    }

    #[cfg(windows)]
    pub fn creation_flags(&mut self, flags: u32) -> &mut Self {
        std::os::windows::process::CommandExt::creation_flags(&mut self.std, flags);
        self
    }

    pub fn spawn(&mut self) -> io::Result<Child> {
        let mut child = self.std.spawn()?;
        Ok(Child {
            stdin: child.stdin.take().map(|pipe| ChildStdin {
                inner: Blocking::new(pipe),
            }),
            stdout: child.stdout.take().map(|pipe| ChildStdout {
                inner: Blocking::new(pipe),
            }),
            stderr: child.stderr.take().map(|pipe| ChildStderr {
                inner: Blocking::new(pipe),
            }),
            child: Some(child),
            status: None,
            kill_on_drop: self.kill_on_drop,
            exit: None,
        })
    }

    /// Runs the child with stdout and stderr captured and stdin closed, and collects its output.
    pub async fn output(&mut self) -> io::Result<Output> {
        self.std
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        self.spawn()?.wait_with_output().await
    }

    pub async fn status(&mut self) -> io::Result<ExitStatus> {
        self.spawn()?.wait().await
    }
}

impl From<std::process::Command> for Command {
    fn from(std: std::process::Command) -> Self {
        Self {
            std,
            kill_on_drop: false,
        }
    }
}

#[derive(Default)]
struct ExitWatch {
    state: Mutex<(bool, Option<Waker>)>,
}

impl ExitWatch {
    fn set_exited(&self) {
        let waker = {
            let mut state = lock(&self.state);
            state.0 = true;
            state.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn poll_exited(&self, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = lock(&self.state);
        if state.0 {
            return Poll::Ready(());
        }
        if !state.1.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
            state.1 = Some(cx.waker().clone());
        }
        Poll::Pending
    }
}

#[derive(Debug)]
pub struct Child {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    child: Option<std::process::Child>,
    status: Option<ExitStatus>,
    kill_on_drop: bool,
    exit: Option<Arc<ExitWatch>>,
}

impl std::fmt::Debug for ExitWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExitWatch").finish_non_exhaustive()
    }
}

fn live(child: &mut Option<std::process::Child>) -> io::Result<&mut std::process::Child> {
    child
        .as_mut()
        .ok_or_else(|| io::Error::other("child process handle released"))
}

impl Child {
    /// The OS process id, until the child has been reaped.
    pub fn id(&self) -> Option<u32> {
        if self.status.is_some() {
            None
        } else {
            self.child.as_ref().map(std::process::Child::id)
        }
    }

    #[cfg(windows)]
    pub fn raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
        use std::os::windows::io::AsRawHandle;
        if self.status.is_some() {
            None
        } else {
            self.child.as_ref().map(AsRawHandle::as_raw_handle)
        }
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if let Some(status) = self.status {
            return Ok(Some(status));
        }
        let status = live(&mut self.child)?.try_wait()?;
        self.status = status;
        Ok(status)
    }

    /// Sends the kill signal without waiting. Fails once the child has been reaped.
    pub fn start_kill(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid argument: can't kill an exited process",
            ));
        }
        live(&mut self.child)?.kill()
    }

    pub async fn kill(&mut self) -> io::Result<()> {
        self.start_kill()?;
        self.wait().await.map(drop)
    }

    /// Closes stdin, then waits for the child to exit and reaps it.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        drop(self.stdin.take());
        std::future::poll_fn(|cx| self.poll_wait(cx)).await
    }

    fn poll_wait(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<ExitStatus>> {
        if let Some(status) = self.try_wait()? {
            return Poll::Ready(Ok(status));
        }
        let watch = match &self.exit {
            Some(watch) => watch.clone(),
            None => {
                let watch = Arc::new(ExitWatch::default());
                watch_exit(live(&mut self.child)?, watch.clone())?;
                self.exit = Some(watch.clone());
                watch
            }
        };
        if watch.poll_exited(cx).is_pending() {
            return Poll::Pending;
        }
        let child = live(&mut self.child)?;
        let status = match child.try_wait()? {
            Some(status) => status,
            None => child.wait()?,
        };
        self.status = Some(status);
        Poll::Ready(Ok(status))
    }

    pub async fn wait_with_output(mut self) -> io::Result<Output> {
        let mut stdout_pipe = self.stdout.take();
        let mut stderr_pipe = self.stderr.take();
        let (stdout, stderr) = crate::try_join!(
            async {
                let mut bytes = Vec::new();
                if let Some(pipe) = stdout_pipe.as_mut() {
                    pipe.read_to_end(&mut bytes).await?;
                }
                Ok::<_, io::Error>(bytes)
            },
            async {
                let mut bytes = Vec::new();
                if let Some(pipe) = stderr_pipe.as_mut() {
                    pipe.read_to_end(&mut bytes).await?;
                }
                Ok::<_, io::Error>(bytes)
            },
        )?;
        let status = self.wait().await?;
        Ok(Output { status, stdout, stderr })
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.status.is_some() {
            return;
        }
        let Some(mut child) = self.child.take() else { return };
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        if self.kill_on_drop {
            let _ = child.kill();
        }
        reap_in_background(child);
    }
}

#[cfg(unix)]
fn reap_in_background(mut child: std::process::Child) {
    let _ = std::thread::Builder::new()
        .name("fileid-rt-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

#[cfg(not(unix))]
fn reap_in_background(_child: std::process::Child) {}

#[cfg(unix)]
#[allow(unsafe_code)]
fn watch_exit(child: &std::process::Child, watch: Arc<ExitWatch>) -> io::Result<()> {
    let pid = child.id() as libc::id_t;
    std::thread::Builder::new()
        .name("fileid-rt-child".into())
        .spawn(move || {
            loop {
                let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
                // SAFETY: waitid writes at most one siginfo_t into `info`, which outlives the call. WNOWAIT leaves the
                // child unreaped, so its pid cannot be reused before `Child` reaps it and a kill cannot hit a stranger.
                let rc = unsafe { libc::waitid(libc::P_PID, pid, info.as_mut_ptr(), libc::WEXITED | libc::WNOWAIT) };
                if rc == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            watch.set_exited();
        })?;
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn watch_exit(child: &std::process::Child, watch: Arc<ExitWatch>) -> io::Result<()> {
    use std::os::windows::io::{AsHandle, AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WaitForSingleObject(handle: std::os::windows::io::RawHandle, milliseconds: u32) -> u32;
    }
    const INFINITE: u32 = u32::MAX;
    let process = child.as_handle().try_clone_to_owned()?;
    std::thread::Builder::new()
        .name("fileid-rt-child".into())
        .spawn(move || {
            // SAFETY: `process` is an owned duplicate of the child's process handle, open until it drops after the wait.
            unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
            drop(process);
            watch.set_exited();
        })?;
    Ok(())
}

#[derive(Debug)]
pub struct ChildStdin {
    inner: Blocking<std::process::ChildStdin>,
}

#[derive(Debug)]
pub struct ChildStdout {
    inner: Blocking<std::process::ChildStdout>,
}

#[derive(Debug)]
pub struct ChildStderr {
    inner: Blocking<std::process::ChildStderr>,
}

impl AsyncWrite for ChildStdin {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl AsyncRead for ChildStdout {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncRead for ChildStderr {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}
