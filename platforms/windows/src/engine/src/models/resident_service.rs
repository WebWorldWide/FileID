use std::{path::PathBuf, sync::{Arc, OnceLock, atomic::{AtomicBool, AtomicUsize, Ordering}}, time::{Instant, Duration}, future::Future};
use crate::util::error::{format_err, Error, Result};
use super::{vlm_server::VlmServer, model_provenance::VerifiedModel, runtime_cache::RuntimeInputs, native_admission::HostAdmissionError};
use crate::resource_scheduler::ResourceScheduler;
#[derive(PartialEq,Eq)]
pub(crate) struct Key {pub(crate) cpu:bool,pub(crate) runtime:Option<RuntimeInputs>}
async fn resident_key(cpu: bool, cancel: Arc<AtomicBool>) -> Result<Key> {
    // Embedded workers live inside this process. There is no executable to
    // fingerprint, and model provenance is checked separately on each lease.
    let runtime = if cpu && !cfg!(feature = "embedded-llm-only") {
        Some(super::runtime_cache::capture(cancel).await?)
    } else {
        None
    };
    Ok(Key { cpu, runtime })
}

#[cfg(all(test, feature = "embedded-llm-only"))]
#[fileid_rt::test]
async fn embedded_cpu_lease_needs_no_external_fingerprint() {
    let cpu = resident_key(true, Arc::new(AtomicBool::new(false))).await.unwrap();
    assert!(cpu.cpu && cpu.runtime.is_none());
    let gpu = resident_key(false, Arc::new(AtomicBool::new(false))).await.unwrap();
    assert!(cpu != gpu);
}

struct Entry {proof:Arc<VerifiedModel>,root:PathBuf,key:Key,server:VlmServer}
struct State {entry:Option<Entry>,last_used:Instant,failure:Option<String>}
pub(crate) struct ResidentService {
    state:Arc<fileid_rt::sync::Mutex<State>>,closed:AtomicBool,stopped:fileid_rt::sync::Notify,
    idle:Duration,scheduler:Arc<ResourceScheduler>,cpu:Box<dyn Fn()->bool+Send+Sync>,
    waiters:AtomicUsize,
}
struct Waiting<'a>(&'a AtomicUsize);
impl Drop for Waiting<'_> {fn drop(&mut self){self.0.fetch_sub(1,Ordering::AcqRel);}}
pub(crate) struct ResidentLease {service:Arc<ResidentService>,state:fileid_rt::sync::OwnedMutexGuard<State>}
impl std::ops::Deref for ResidentLease {type Target=VlmServer;fn deref(&self)->&Self::Target{&self.state.entry.as_ref().expect("live resident lease").server}}
impl ResidentService {
    pub(crate) fn shared()->Arc<Self> {
        static SHARED:OnceLock<Arc<ResidentService>>=OnceLock::new();
        SHARED.get_or_init(|| {
            let service=Self::new(ResourceScheduler::shared(),Duration::from_secs(120),super::runtime::user_forced_cpu);
            let owner=service.clone();fileid_rt::spawn(async move {
                let mut tick=fileid_rt::time::interval(Duration::from_secs(1));
                loop {fileid_rt::select!{biased;_ = owner.stopped.notified()=>break,_=tick.tick()=>{if owner.closed.load(Ordering::Relaxed){break;}
                    if let Err(error)=owner.sweep().await{fileid_log::error!(%error,"Resident cleanup failed; native tracker retains fault");}}}}
            });service
        }).clone()
    }
    pub(crate) fn new(scheduler:Arc<ResourceScheduler>,idle:Duration,cpu:impl Fn()->bool+Send+Sync+'static)->Arc<Self> {
        Arc::new(Self{state:Arc::new(fileid_rt::sync::Mutex::new(State{entry:None,last_used:Instant::now(),failure:None})),closed:AtomicBool::new(false),stopped:fileid_rt::sync::Notify::new(),idle,scheduler,cpu:Box::new(cpu),waiters:AtomicUsize::new(0)})
    }
    pub(crate) fn has_waiters(&self)->bool {self.waiters.load(Ordering::Acquire)>0}
    pub(crate) async fn acquire(self:&Arc<Self>,kind:&str,cancel:Arc<AtomicBool>)->Result<ResidentLease> {
        let root=crate::paths::models_dir()?;let proof_cancel=cancel.clone();let key_cancel=cancel.clone();let load_cancel=cancel.clone();
        self.acquire_with(kind,root,cancel,
            ||super::model_provenance::verify_installed(kind,proof_cancel),
            || resident_key(super::runtime::user_forced_cpu(), key_cancel.clone()),
            |proof|async move {let(a,b)=proof.paths();VlmServer::start(a,b,&load_cancel).await}).await
    }
    pub(crate) async fn acquire_with<P:Future<Output=Result<VerifiedModel>>,K:Future<Output=Result<Key>>,L:Future<Output=Result<VlmServer>>>(
        self:&Arc<Self>,kind:&str,root:PathBuf,cancel:Arc<AtomicBool>,proof:impl FnOnce()->P,mut key:impl FnMut()->K,load:impl FnOnce(Arc<VerifiedModel>)->L,
    )->Result<ResidentLease> {
        if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
        self.waiters.fetch_add(1,Ordering::AcqRel);
        let waiting=Waiting(&self.waiters);
        let mut state=fileid_rt::select!{biased;_=wait_cancelled(&cancel)=>return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into()),state=self.state.clone().lock_owned()=>state};
        drop(waiting);
        if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
        if let Some(failure)=&state.failure{return Err(HostAdmissionError(format_err!(failure.clone())).into());}
        let verified=match &state.entry {
            Some(entry) if entry.root==root&&entry.proof.matches_kind(kind)=>{
                let verified=entry.proof.clone();
                if let Err(error)=verified.recheck(cancel.clone()).await {
                    if !cancel.load(Ordering::Relaxed)
                        && let Err(cleanup)=retire(&mut state).await {return Err(HostAdmissionError(format_err!("{error:#}; resident cleanup: {cleanup:#}")).into());}
                    return Err(error);
                }
                verified
            },
            _=>Arc::new(proof().await?),
        };
        if !verified.matches_kind(kind) {return Err(HostAdmissionError(format_err!("Resident proof kind does not match request")).into());}
        if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
        if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
        let current=key().await?;
        if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
        if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
        let reusable=state.entry.as_ref().is_some_and(|entry|entry.root==root&&entry.proof.matches_kind(kind)&&entry.key==current&&current.cpu&&entry.server.reusable_idle());
        if reusable {
            if self.closed.load(Ordering::Relaxed){retire(&mut state).await?;return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
            if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
            fileid_log::info!(model=kind,"Reusing owned CPU-policy process; native provider acceptance separate");
            return Ok(ResidentLease{service:self.clone(),state});
        }
        retire(&mut state).await?;
        if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
        if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
        let server=load(verified.clone()).await?;
        let validity=async {
            if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
            if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
            verified.recheck(cancel.clone()).await?;
            if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
            if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
            if key().await?!=current{return Err(HostAdmissionError(format_err!("Resident runtime/policy changed during startup")).into());}
            if self.closed.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident owner closed")).into());}
            if cancel.load(Ordering::Relaxed){return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());}
            Ok::<_,Error>(())
        }.await;
        if let Err(error)=validity {
            let reason=format!("{error:#}");
            let cleanup=server.shutdown().await;
            if let Err(failure)=&cleanup {
                let sticky=format!("{reason}; resident startup cleanup failed: {failure:#}");
                state.failure=Some(sticky.clone());
                return Err(HostAdmissionError(format_err!(sticky)).into());
            }
            let typed=if error.downcast_ref::<HostAdmissionError>().is_some(){error}else{HostAdmissionError(error).into()};
            return Err(cleanup.err().map_or(typed,|failure|HostAdmissionError(format_err!("{reason}; resident startup cleanup failed: {failure:#}")).into()));
        }
        if self.closed.load(Ordering::Relaxed){
            let cleanup=server.shutdown().await;
            if let Err(failure)=cleanup {
                let reason=format!("Resident cleanup failed: {failure:#}");
                state.failure=Some(reason.clone());
                return Err(HostAdmissionError(format_err!("Resident owner closed; {reason}")).into());
            }
            return Err(HostAdmissionError(format_err!("Resident owner closed")).into());
        }
        if cancel.load(Ordering::Relaxed){
            let cleanup=server.shutdown().await;
            if let Err(failure)=cleanup {
                let reason=format!("Resident cleanup failed: {failure:#}");
                state.failure=Some(reason.clone());
                return Err(HostAdmissionError(format_err!("Resident checkout cancelled; {reason}")).into());
            }
            return Err(HostAdmissionError(format_err!("Resident checkout cancelled")).into());
        }
        state.entry=Some(Entry{proof:verified,root,key:current,server});state.last_used=Instant::now();
        Ok(ResidentLease{service:self.clone(),state})
    }
    pub(crate) async fn sweep(&self)->Result<()> {
        let Ok(mut state)=self.state.try_lock() else{return Ok(());};
        if state.entry.is_some()&&(self.closed.load(Ordering::Relaxed)||self.scheduler.under_pressure()||state.last_used.elapsed()>=self.idle||!state.entry.as_ref().unwrap().server.reusable_idle()){retire(&mut state).await?;}
        Ok(())
    }
    pub(crate) async fn shutdown(&self)->Result<()> {
        self.closed.store(true,Ordering::Relaxed);self.stopped.notify_one();
        let mut state=fileid_rt::time::timeout(Duration::from_secs(8),self.state.lock()).await.map_err(|_|HostAdmissionError(format_err!("Resident shutdown waits on active job; native tracker must reap")))?;
        retire(&mut state).await
    }
}
impl ResidentLease {
    pub(crate) async fn shutdown(mut self)->Result<()> {retire(&mut self.state).await}
    pub(crate) async fn finish(mut self,keep:bool)->Result<()> {
        let reusable=keep&&!self.service.closed.load(Ordering::Relaxed)&&(self.service.cpu)()&&!self.service.scheduler.under_pressure()&&self.state.entry.as_ref().is_some_and(|entry|entry.key.cpu&&entry.server.reusable_idle());
        if !reusable{return retire(&mut self.state).await;}
        self.state.last_used=Instant::now();fileid_log::debug!("CPU-policy process idle in owned cache; host residency remains charged");Ok(())
    }
}
impl Drop for ResidentLease {fn drop(&mut self){self.state.last_used=Instant::now();}}
async fn retire(state:&mut State)->Result<()> {
    if let Some(entry)=state.entry.take()&& let Err(error)=entry.server.shutdown().await{let reason=format!("Resident cleanup failed: {error:#}");state.failure=Some(reason.clone());return Err(HostAdmissionError(format_err!(reason)).into());}
    if let Some(failure)=&state.failure{return Err(HostAdmissionError(format_err!(failure.clone())).into());}Ok(())
}
async fn wait_cancelled(cancel:&AtomicBool){while !cancel.load(Ordering::Relaxed){fileid_rt::time::sleep(Duration::from_millis(25)).await;}}
