const $ = selector => document.querySelector(selector);
const esc = value => String(value).replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;").replaceAll('"',"&quot;");
const icon = (name,size=18) => `<svg viewBox="0 0 24 24" width="${size}" height="${size}" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${glyphs[name]}</svg>`;
const mark = index => `<i class="mark" aria-hidden="true" style="background-position:${index*10}% 50%"></i>`;
const tasks = backlog.flatMap((group,groupIndex) => group.items.map(([id,title,platform,priority,check,deps,source]) =>
  ({id,title,platform,priority,check,requires:deps.split(" ").filter(Boolean),source:source||group.source,group:groupIndex})));
const taskById = id => tasks.find(task => task.id === id);
taskById("SHIP-08").requires = [...new Set([...taskById("SHIP-08").requires, ...tasks.filter(t => t.priority === "Required" && t.id !== "SHIP-08").map(t => t.id)])];
const latest = id => state.events.findLast(event => event.task === id);
const statusOf = task => latest(task.id)?.status || "todo";
const waiting = task => task.requires.filter(key => statusOf(taskById(key)) !== "done");
const ready = task => statusOf(task) === "todo" && !waiting(task).length;
const labels = {todo:"To do",running:"In progress",blocked:"Blocked",done:"Verified",active:"Approved",paused:"Paused",test:"Benchmark"};
const modeText = {pending:"Awaiting approval", active:"Approved", paused:"Work paused"};
const pages = {tasks:"Production plan",models:"Model lab",activity:"Activity"};
const area = $("#workspace");
const modal = $("dialog");
let state, group = -1, tab = "all", query = "", platform = "", priority = "", currentDetail = "";
let page = "tasks", noteTimer;
const filters = {all:"All",ready:"Ready",running:"In progress",blocked:"Blocked",done:"Verified"};
const matchTab = (task,key) => key === "all" || (key === "ready" ? ready(task) : statusOf(task) === key);
const dateText = value => new Date(value).toLocaleString(undefined,{month:"short",day:"numeric",hour:"numeric",minute:"2-digit"});
const pressed = on => `aria-pressed="${on}"`;
const button = (action, label, cls="") => `<button class="${cls}" data-action="${action}">${label}</button>`;
const search = (label,value) => `<label class="search">${icon("search")}<input id="search" type="search" placeholder="${label}" aria-label="${label}" value="${esc(value)}"></label>`;
const options = (array,value) => array.map(([key,name])=>`<option value="${esc(key)}" ${value===key?"selected":""}>${esc(name)}</option>`).join("");
const statusIcon = key => `<span class="state-icon ${key}" aria-label="${labels[key]}">${key==="done"?icon("check",14):key==="blocked"?"!":""}</span>`;

function notice(text) {
  $("#message").textContent = text;
  clearTimeout(noteTimer);
  noteTimer = setTimeout(()=>$("#message").textContent="",3600);
}

function activeWork() {
  const active=tasks.filter(t=>statusOf(t)==="running")
    .sort((a,b)=>state.events.lastIndexOf(latest(b.id))-state.events.lastIndexOf(latest(a.id)));
  $("#active-summary").parentElement?.toggleAttribute("hidden", !active.length);
  $("#active-summary").textContent=`In progress (${active.length}) · View latest updates`;
  $("#active-list").innerHTML=active.map(t=>{
    const event=latest(t.id);
    return `<button data-detail="${t.id}"><strong>${esc(t.title)}</strong><time>${esc(dateText(event.at))}</time><span>${esc(event.note)}</span></button>`;
  }).join("");
  scanProgress();
}

// Use successful writes rather than attempted files. Estimate only while reports are fresh.
const maxReportGap=270;
let samples=[];
function stageSnapshot(scan) {
  if(!Number.isSafeInteger(scan?.stageTotal)) return scan;
  return {...scan, captioned:scan.stageDone, total:scan.stageTotal, started:`${scan.started}/${scan.phase}`};
}

function analysisForecast(scan, start, now=Date.now()/1000) {
  const hybrid=Number.isSafeInteger(scan.stageTotal);
  scan=stageSnapshot(scan);
  start=stageSnapshot(start);
  const {captioned:saved,total,at}=scan;
  const ended={paused:"Paused",error:"Stopped · check scan",review:"Finished · review missing descriptions",
    complete:"Complete",verifying:"Verifying export",preparing:"Switching models"};
  if(hybrid) {
    ended.copy="Preparing Inkling checks";
    ended.review="Finished \u00b7 review needed";
  }
  if(Object.hasOwn(ended,scan.phase)) { samples=[]; return {label:ended[scan.phase]}; }
  if(scan.guard) {
    samples=[];
    if(!Number.isFinite(at) || now-at>maxReportGap) return {label:"Waiting for an update"};
    const label={memory:"Waiting for available memory",worker:"Retrying analysis",stall:"Restarting stalled analysis"};
    return {label:label[scan.guard] || "Waiting to resume"};
  }
  if(hybrid && saved>=total) return {label:"Finishing stage"};
  if(saved>=total) return {label:scan.primary ? "Verifying export" : "Complete"};
  if(!Number.isFinite(at) || now-at>maxReportGap) return {label:"Waiting for an update"};
  if(at>now+60) return {label:"Checking time"};
  const last=samples.at(-1);
  // A checkpoint resume keeps the pass ID. A tab can miss the pause between polls.
  if(last && (last.started!==scan.started || last.total!==total || samples[0].at<start?.at ||
      last.at>at || last.captioned>saved || at-last.at>maxReportGap)) samples=[];
  if(samples.at(-1)?.at!==at) samples.push({at,total,captioned:saved,started:scan.started});
  samples=samples.filter(s=>at-s.at<=1800).slice(-120);
  const oldest=samples[0];
  if(at-oldest.at>=600 && saved===oldest.captioned) return {label:"Waiting for progress"};
  const base=at-oldest.at>=600 ? oldest : start;
  if(!base || base.started!==scan.started || base.total!==total || at-base.at<60 || !Number.isFinite(base.at) ||
      !Number.isFinite(base.captioned) || saved-base.captioned<2) return {label:"Estimating time remaining…"};
  const secondsPerSave=(at-base.at)/(saved-base.captioned);
  const finish=at+(total-saved)*secondsPerSave;
  if(finish<=now || !Number.isFinite(new Date(finish*1000).getTime())) return {label:"Waiting for an update"};
  const duration=finish-now;
  const rough=duration>7*86400;
  const left=rough ? Math.ceil(duration/86400)+" days" : durationText(duration);
  return {label:"About "+left+" remaining", finish, rough, early:!!scan.started && (saved-base.captioned<10 || (hybrid && at-base.at<600)),
    perHour:Math.round(3600/secondsPerSave), basis:base===oldest ? "recent pace" : "average pace"};
}

function durationText(seconds) {
  const minutes=Math.ceil(seconds/60);
  if(minutes<60) return minutes+" min";
  const hours=Math.floor(minutes/60);
  return [Math.floor(hours/24)+" d",hours%24+" hr",minutes%60+" min"]
    .filter(part=>!part.startsWith("0 ")).join(" ");
}

function scanModels(scan,paused) {
  if(!scan.primary || !scan.fallback) return "";
  const modelName=id=>id==="inkling_2_mini_gguf_ud_iq3_xxs" ? "Inkling 2 Mini" :
    id==="qwen2_5_vl_7b_instruct_gguf_q4_k_m" ? "Qwen2.5-VL 7B" : displayName(id);
  const fresh=!paused && !scan.guard && Date.now()/1000-scan.at<=maxReportGap;
  if(Number.isSafeInteger(scan.stageTotal)) {
    const n=value=>Number(value).toLocaleString();
    const active=phase=>fresh && scan.phase===phase;
    const running=active("fallback") || active("checks");
    const queued=scan.checks ? `${n(scan.checks-scan.samples)} flagged + ${n(scan.samples)} spot checks` :
      scan.phase==="primary" ? "Blanks, flagged captions and 1% sample" : "No extra checks";
    return `<div class="scan-models">
      <span class="${active("primary")?"model-live":""}"><b>${esc(modelName(scan.primary))}</b> \u00b7 ${n(scan.primarySaved)} new${active("primary")?" \u00b7 Running":""}</span>
      <span class="${running?"model-live":""}"><b>${esc(modelName(scan.fallback))}</b> \u00b7 ${queued}${running?" \u00b7 Running":""}</span>
      <span>${n(scan.preserved)} earlier captions kept</span>
      ${scan.blanks?`<span>${n(scan.fallbackSaved)} of ${n(scan.blanks)} blanks filled</span>`:""}
      ${scan.checked?`<span>${n(scan.checked-scan.missed)} second opinions saved</span>`:""}
      ${scan.unresolved?`<span>${n(scan.unresolved)} still blank</span>`:""}
      ${scan.missed?`<span>${n(scan.missed)} checks unavailable</span>`:""}
    </div>`;
  }
  const badge=(key,title,model,count)=>{
    const active=fresh && scan.phase===key;
    return `<span class="${active?"model-live":""}">${esc(title)} · <b>${esc(modelName(model))}</b> · ${Number(count).toLocaleString()} saved${active?" · Running":""}</span>`;
  };
  return `<div class="scan-models">
    ${badge("primary","Primary",scan.primary,scan.primarySaved)}
    ${badge("fallback","Fallback",scan.fallback,scan.fallbackSaved)}
    <span>${Number(scan.preserved).toLocaleString()} earlier captions kept</span>
    ${scan.unresolved?`<span>${Number(scan.unresolved).toLocaleString()} still blank after both models</span>`:""}
  </div>`;
}

function scanProgress() {
  const scan=state.libraryAnalysis;
  const el=$("#current-scan");
  const valid=Number.isSafeInteger(scan?.total) && scan.total>0 &&
    Number.isSafeInteger(scan.captioned) && scan.captioned>=0 && scan.captioned<=scan.total;
  el.hidden=!valid;
  $("#active-work").hidden=page!=="tasks" || (!valid && !tasks.some(t=>statusOf(t)==="running"));
  if(!valid) { el.innerHTML=""; samples=[]; return; }
  const {captioned:saved,total,at}=scan;
  const start=state.analysisStart;
  const hybrid=Number.isSafeInteger(scan.stageTotal);
  const stage=hybrid && ({"primary":"First pass","fallback":"Blank retries","checks":"Quality checks"})[scan.phase];
  const secondary=stage && scan.phase!=="primary";
  const paused=state.mode==="paused" && (saved<total || stage);
  if(paused) samples=[];
  const forecast=paused ? {label:"Paused"} : analysisForecast(scan,start);
  const date=forecast.finish && new Date(forecast.finish*1000);
  const finish=date ? date.toLocaleString(undefined,forecast.rough ? {month:"long",day:"numeric",year:"numeric"} : {weekday:"short",month:"short",day:"numeric",
    year:"numeric",hour:"numeric",minute:"2-digit",timeZoneName:"short"}) : "";
  const elapsed=start?.started===scan.started && start?.total===total && Number.isFinite(start.at) && start.at<at && start.captioned<=saved
    ? "<span>"+durationText(at-start.at)+" elapsed</span>" : "";
  const barValue=secondary ? scan.stageDone : saved;
  const barTotal=secondary ? scan.stageTotal : total;
  const heading=stage ? `Visual analysis \u00b7 ${stage}` : "Visual analysis";
  const barLabel=secondary ? stage : "Saved descriptions";
  const recovery=scan.guard && !paused && Date.now()/1000-at<=maxReportGap;
  const rate=hybrid ? "files/hr" : "saved/hr";
  const content=`<div class="scan-main">
      <div class="scan-heading"><strong>${heading}</strong>
        <span>${barValue.toLocaleString()} of ${barTotal.toLocaleString()} ${secondary?"checked":"saved"} · ${(100*barValue/Math.max(1,barTotal)).toFixed(2)}%</span>
      </div>
      <progress aria-label="${barLabel}" value="${barValue}" max="${Math.max(1,barTotal)}"></progress>
      <div class="scan-facts"><span>${secondary?`${saved.toLocaleString()} of ${total.toLocaleString()} saved`:`${(total-saved).toLocaleString()} without a description`}</span>
        ${date?`<span>${forecast.perHour.toLocaleString()} ${rate} · ${forecast.basis}</span>`:""}
        ${elapsed}</div>
    </div>
    <div class="scan-estimate">
      <strong class="analysis-eta">${esc(forecast.label)}</strong>
      ${date?`<span>${stage?stage+" ":""}${forecast.early?"early ETA":"ETA"} <time datetime="${date.toISOString()}">${esc(finish)}</time></span>`:""}
      ${recovery?`<span>Checkpoint saved \u00b7 automatic resume${scan.retry?` \u00b7 retry ${Number(scan.retry)}`:""}</span>`:""}
      ${!recovery && stage==="First pass"?"<span>Inkling review time excluded</span>":!recovery && stage==="Blank retries"?"<span>Quality checks follow</span>":""}
      ${Number.isFinite(at)?`<time>Updated ${esc(dateText(at*1000))}</time>`:""}
    </div>${scanModels(scan,paused)}`;
  if(el.innerHTML!==content) el.innerHTML=content;
}

function hero() {
  activeWork();
  const verified = tasks.filter(t => statusOf(t)==="done").length;
  const running = tasks.filter(t => statusOf(t)==="running").length;
  const blocked = tasks.filter(t => statusOf(t)==="blocked").length;
  $("#mode").innerHTML = `<i class="${state.mode}"></i>${modeText[state.mode]}${running ? " · " + running + " in progress" : ""}`;
  $("h1").textContent = pages[page];
  $("#hero").classList.toggle("compact",page!=="tasks");
  $("#completion").innerHTML = page==="tasks" ?
    `<progress aria-label="Verified tasks" max="${tasks.length}" value="${verified}"></progress><span><b>${verified}</b> of ${tasks.length} verified</span><span>${blocked} blocked</span>`
    : page==="models" ? "Choose model variants, plan local tests and compare measured results." : "Task updates, decisions and test evidence from the local work log.";
  document.title = "FileID · " + pages[page];
  document.querySelectorAll(".top nav a").forEach(a => {
    if(a.hash==="#"+page) a.setAttribute("aria-current","page");
    else a.removeAttribute("aria-current");
  });
}

function sidebar() {
  return `<aside><h2>Workstreams</h2>
    ${[{name:"All tasks",icon:7},...backlog].map(({name,icon},i) => {
      const list = tasks.filter(task=> !i || task.group===i-1);
      return `<button data-group="${i-1}" ${pressed(group===i-1)}>${mark(icon)}${name}<small>${list.length}</small></button>`;
    }).join("")}
    <div class="docs">
      <a href="../shared/docs/DESIGN_LANGUAGE.md">${icon("file-text")}Design language<span>↗</span></a>
      <a href="HANDOFF.md">${icon("folder-open")}Engineering handoff<span>↗</span></a>
    </div></aside>`;
}

function dependencySummary() {
  const crates = ["ann","audio","http","image","jpeg","json","llm","log","meta","nn","pdf","rt","rt-macros","sqlite","unicode","video","zip"];
  return `<details class="ownership"><summary>17 FileID crates · View ownership audit</summary>
    <p>Source inventory at f1b24adc7. The release check still needs to verify the binaries for each target.</p>
    <div class="crates">${crates.map(name=>`<a target="_blank" rel="noopener" href="https://github.com/WebWorldWide/FileID/tree/f1b24adc7/shared/crates/fileid-${name}">fileid-${name}</a>`).join("")}</div>
    <h3>Replacement candidates</h3>
    <p>fileid-llm is opt-in. Compare output, speed and size against llama.cpp and MLX. Validate media and HEIC fallbacks by platform before removing helpers.</p>
    <h3>Retained upstream</h3>
    <p>SQLite behind the FileID wrapper, rustls and ring, OS frameworks, desktop bindings and toolchains. Model weights have separate licenses.</p>
    <a href="HANDOFF.md" class="ref">Full dependency inventory ↗</a></details>`;
}

function matchesPlatform(task) {
  if (!platform || task.platform === "All platforms" || task.platform.includes(platform)) return true;
  return task.platform === "Desktop" && ["macOS","Windows","Linux"].includes(platform);
}

function taskBody() {
  const subset = tasks.filter(t => (group<0||t.group===group) && matchesPlatform(t) && (!priority||priority===t.priority) &&
    [t.id,t.title,t.platform,t.priority,t.check].join(" ").toLowerCase().includes(query.trim().toLowerCase()));
  const visible = subset.filter(t=>matchTab(t,tab));
  $("#tabs").innerHTML = Object.entries(filters).map(([key,label])=>`<button data-tab="${key}" ${pressed(tab===key)}>${label} <small>${subset.filter(t=>matchTab(t,key)).length}</small></button>`).join("");
  $("#list").innerHTML = backlog.map(({name},index)=>{
    const items = visible.filter(t=>t.group===index);
    if (!items.length) return "";
    const completed = items.filter(t=>statusOf(t)==="done").length;
    return `<section class="section">
      <h3>${name} <span>${completed} / ${items.length}</span></h3>
      ${items.map(task=>{
        const status = statusOf(task);
        const text = status==="todo" && ready(task) ? "Ready" : labels[status];
        const info = ["running","blocked"].includes(status) ? latest(task.id) : null;
        return `<button class="task ${status}" data-detail="${task.id}">
          ${statusIcon(status)}<span class="subject">${task.title}${info?`<small>${esc(info.by)} · ${esc(info.note)}</small>`:""}</span>
          <span class="platform">${task.platform}</span><span class="tag ${text==="Ready"?"ready":status}">${text}</span>${icon("chevron-right",16)}</button>`;
      }).join("")}
    </section>`;
  }).join("") || `<div class="empty"><h3>No matching tasks</h3><p>${tab==="running"&&state.mode==="pending"?"Work starts after your go-ahead in Codex.":"Try a different workstream or filter."}</p>${button("clear","Show all tasks","secondary")}</div>`;
}

function fieldReport() {
  const scan=state.scanReport, trial=state.trainingReport;
  const transfer=state.transferReport, intent=state.intentReport, types=state.typeReport, geometry=state.geometryReport;
  if(!scan && !trial) return "";
  const n=value=>Number(value).toLocaleString();
  const metric=(value,label)=>`<span><b>${n(value)}</b> ${label}</span>`;
  const stamp=scan?new Date(scan.at*1000):null;
  const ratio=scan && scan.total ? Math.min(100,100*scan.processed/scan.total).toFixed(1) : 0;
  return `<div class="field-report">${scan?`<section>
    <div class="run-title"><strong>Library scan · metadata</strong><time>${esc(dateText(stamp))}</time></div>
    <div class="field-number">${n(scan.processed)} <small>of ${n(scan.total)} selected · ${ratio}%</small></div>
    <progress aria-label="Files processed" value="${Number(scan.processed)}" max="${Number(scan.total)}"></progress>
    <div class="field-facts">${metric(scan.inventory,"inventoried")}${metric(scan.tagged,"tagged")}${metric(scan.failed,"failed")}</div>
    <details><summary>Scan details and model checks</summary><p>Inventory includes hidden files. Processed totals include failures.</p>
    ${types && types.total===scan.inventory ? `<p>${n(types.metadata)} from names or extensions · ${n(types.headers)} header suggestions · ${n(types.unknown)} unclassified. File types are provisional.</p>` : ""}
    <p>${n(scan.sample)} review images · ${n(scan.captions)} captions · ${n(scan.disagree)} without a shared model tag</p>
    ${geometry?.rows?.length ? `<details><summary>Image width check · ${n(geometry.total)} samples</summary><p>Is the image wider than tall? Always answering yes gets ${n(geometry.yes)}/${n(geometry.total)}. Use file dimensions for exact answers.</p>
    ${geometry.rows.map(row=>`<p>${esc(displayName(row.model))} · ${n(row.correct)}/${n(geometry.total)} · ${n(row.blank)} blank · ${n(row.budget)} token limit</p>`).join("")}</details>` : ""}
    </details></section>`:""}
    ${trial?`<section><div class="run-title"><strong>FileID adapter</strong><span>Text pilot</span></div>
    <div class="field-number">${n(trial.adapted)} <small>of ${n(trial.total)} correct</small></div>
    <progress aria-label="Correct file choices" value="${Number(trial.adapted)}" max="${Number(trial.total)}"></progress>
    <div class="field-facts">${metric(trial.base,"base correct")}${metric(trial.train,"training examples")}</div>
    <details><summary>Training and validation results</summary><p>Generated file questions with four answer choices. No personal files in training.</p>
    ${transfer ? `<p>New wording and formats · adapter ${n(transfer.adapted)}/${n(transfer.total)}, base ${n(transfer.base)}/${n(transfer.total)}, rules given the task ${n(transfer.rules)}/${n(transfer.total)}.</p>` : ""}
    ${intent ? `<p>Search intent · adapter ${n(intent.adapted)}/${n(intent.total)}, base ${n(intent.base)}/${n(intent.total)}${Number.isInteger(intent.rust)?`, standalone Rust classifier ${n(intent.rust)}/${n(intent.total)}`:""}. Experimental only.</p>` : ""}
    ${state.embeddedReport?.verified ? `<p>Embedded CPU caption verified on Windows and Linux. The experimental embedded build omits ${n(state.embeddedReport.files)} external runtime files. Platform libraries and model weights remain.</p>` : ""}
    <a href="../shared/docs/FILEID_MODEL.md">Training plan ↗</a></details></section>`:""}</div>`;
}

function renderTasks() {
  area.innerHTML = `<div id="field-report">${fieldReport()}</div><div class="board">${sidebar()}<div class="main-list">
    <div class="toolbar">${search("Search tasks",query)}
      <select aria-label="Platform" id="platform">${options([["","All platforms"], ...["macOS","Windows","Linux","CLI & TUI"].map(p=>[p,p])],platform)}</select>
      <select aria-label="Priority" id="priority">${options([["","All priorities"], ...["Required","Important","Later"].map(p=>[p,p])],priority)}</select>
      ${button("next",state.mode==="pending"?"Review kickoff":"What's next?", "primary")}</div>
    <div id="tabs" role="group" aria-label="Filter by status"></div>
    ${group===2?dependencySummary():""}<div id="list"></div></div></div>`;
  taskBody();
}

function eventLine(event) {
  const task = taskById(event.task);
  return `<article class="event"><div><strong>${esc(event.by)}</strong> · ${labels[event.status]} <time>${dateText(event.at)}</time></div>
    ${task?`<button class="jump" data-detail="${task.id}">${task.title} ${icon("chevron-right",14)}</button>`:""}
    <p>${esc(event.note)}</p>${event.evidence?`<small>${esc(event.evidence)}</small>`:""}</article>`;
}

function activity() {
  area.innerHTML = `<div class="feed">${state.events.slice().reverse().map(eventLine).join("")}</div>`;
}

function showDetail(id) {
  currentDetail = id;
  const task = taskById(id);
  const close = button("close",icon("x",21), "close");
  let body;
  if (task) {
    const ref = task.source;
    const source = /^(https:|\.\.\/|media\/|facelift\.html)/.test(ref) ? ref : "https://github.com/WebWorldWide/FileID/tree/f1b24adc7/"+ref;
    const events = state.events.filter(event=>event.task===id).reverse();
    body = `<div class="eyebrow">${id} · ${task.priority}</div><h2 id="dialog-title">${task.title}</h2>
      <p class="inline">${statusIcon(statusOf(task))}${ready(task)?"Ready":labels[statusOf(task)]} · ${task.platform}</p>
      <h3>Completion criteria</h3><p>${task.check}</p>
      ${task.requires.length?`<h3>Prerequisites</h3>${task.requires.map(key=>`<button class="jump" data-detail="${key}">${statusIcon(statusOf(taskById(key)))}${taskById(key).title}</button>`).join("")}`:""}
      <h3>Reference</h3><a class="ref" href="${source}" target="_blank" rel="noopener">${ref.startsWith("https:")?"GitHub Actions":ref} ↗</a>
      ${events.length?"<h3>Activity</h3>"+events.map(eventLine).join(""):""}`;
  } else {
    const next = tasks.filter(ready);
    body = `<div class="eyebrow">${modeText[state.mode]}</div><h2 id="dialog-title">What happens next</h2>
      ${statusOf(taskById("BASE-01"))==="done" ? "<p>The workspace is ready. Choose a task below to review its acceptance criteria and references.</p>" : "<p>Check the current branch and local changes. Start from a clean clone or separate worktree so the original files stay intact.</p>"}
      <h3>Ready to start</h3>${next.map(t=>`<button class="jump" data-detail="${t.id}">${t.id} · ${t.title}${icon("chevron-right",16)}</button>`).join("")||"<p>Check active tasks and blockers in Activity.</p>"}
      <h3>How progress works</h3><p>Give the go-ahead in Codex. Agents record starts, blockers and checks in the local log. This page reads those updates automatically. Approving development does not publish a release or download models.</p>
      ${state.mode!=="active"?'<label>Suggested message<textarea readonly>Go ahead with the FileID production plan. Start with the clean workspace and baseline, keep the tracker updated, and leave model downloads and release publishing for separate approval.</textarea></label>':""}`;
  }
  modal.innerHTML = close + body;
  modal.querySelector(".close").setAttribute("aria-label","Close details");
  if (!modal.open) modal.showModal();
  modal.scrollTop=0;
  modal.querySelector("button").focus({preventScroll:true});
}

const candidates = new Map(catalog.map(m=>[m.id,m]));
const modelFilters = {role:"",format:"",scope:""};
const metrics = {
  probeAccuracy:["Probe accuracy",100,"%",-1], jsonValidRate:["Valid JSON",100,"%",-1],
  secondsPerImage:["Time per image",1," s",1], generatedTokensPerSecond:["Generation",1," tok/s",-1],
  peakResidentGB:["Peak memory",1," GB",1], loadSeconds:["Load time",1," s",1]
};
let modelQuery="", labTab="catalog", metric="probeAccuracy", selectedBatch="", limit=40;
let imported=[], picked=new Set(), perfectOnly=false;
try {
  picked = new Set(JSON.parse(localStorage.getItem("fileid.modelPlan")||"[]").filter(id=>candidates.has(id)));
} catch {}
function keepPicks() {
  try { localStorage.setItem("fileid.modelPlan",JSON.stringify([...picked])); }
  catch { notice("Selection stays in this tab. Export a plan to keep it."); }
}

function onHost(m) {
  const entry=state.inventory?.variants?.[m.id];
  return entry?.revision===m.revision ? entry : null;
}
function installation(m) {
  const local=onHost(m);
  if(!local) return m.runnable ? "Vision test" : "Plan only";
  const fit=!local.runnable ? "Unsupported" : !local.fits ? "Exceeds RAM" : !local.fitsNow ? "Low free RAM" : "Fits";
  return `${local.installed?"Installed":local.runnable?"Available":"Plan only"}<small>${fit} · ${Number(local.estimatedResidentGB).toFixed(1)} GB RAM</small>`;
}
function lastTest(m) {
  if(!onHost(m)?.installed) return "";
  const row=state.results.findLast(r=>r.model===m.id && r.revision===m.revision && r.suite==="fileid-vision-v1");
  if(!row) return "<small>Awaiting a local test</small>";
  if(row.error) return "<small>Last test failed · see Rankings</small>";
  const b=row.benchmark;
  const readings=[row.runtime,row.device].filter(Boolean);
  if(Number.isFinite(b.secondsPerImage)) readings.push(b.secondsPerImage+" s/image");
  if(Number.isFinite(b.probeAccuracy)) readings.push(Math.round(100*b.probeAccuracy)+"% probes");
  if(Number.isFinite(b.jsonValidRate)) readings.push(Math.round(100*b.jsonValidRate)+"% valid JSON");
  return readings.length ? `<small>Last test · ${esc(readings.join(" · "))}</small>` : "";
}
function models() {
  return catalog.filter(m=>
    (!modelFilters.role||m.role===modelFilters.role) &&
    (!modelFilters.format||m.format===modelFilters.format) &&
    (!modelFilters.scope || (modelFilters.scope==="installed"?onHost(m)?.installed:modelFilters.scope==="runner"?m.runnable:modelFilters.scope==="picked"?picked.has(m.id):m.source===modelFilters.scope)) &&
    [m.id,m.name,m.repo,m.license,m.role,m.quantization].join(" ").toLowerCase().includes(modelQuery.toLowerCase().trim()));
}

function modelList() {
  const rows=models();
  const selected=[...picked].filter(id=>candidates.get(id).runnable).length;
  $("#pick-summary").innerHTML = `<strong>${picked.size} selected</strong><span>${selected} vision test candidates</span>
    ${button("resetModels","Clear")}
    <button data-action="export" class="primary" ${!picked.size?"disabled":""}>Prepare tests</button>`;
  $("#candidates").innerHTML = `<div class="subhead">${rows.length} catalog entries <button class="link" data-action="selectAll">Select all matches</button></div>
    ${rows.slice(0,limit).map(m=>`<label class="model">
      <input type="checkbox" data-model="${esc(m.id)}" ${picked.has(m.id)?"checked":""}>
      <span class="subject">${esc(m.name)}<small>${esc(m.repo)} · ${m.source} · ${m.revision.slice(0,8)}</small>${lastTest(m)}</span>
      <span>${m.role}<small>${m.format.toUpperCase()} ${esc(m.quantization)}</small></span>
      <span>${m.terms?"Terms required":esc(m.license)}<small>${(m.size/1e9).toFixed(2)} GB</small></span>
      <span class="${onHost(m)?.installed?"ready":""}">${installation(m)}</span></label>`).join("")}
    ${rows.length>limit?button("more","Show more","secondary"):""}
    ${rows.length?"":'<p class="empty">No matches. Change your catalog filters.</p>'}`;
}

function displayName(id) {
  const model=candidates.get(id);
  return model ? model.name+" · "+model.quantization : id;
}

function localSummary() {
  const installed=catalog.filter(m=>onHost(m)?.installed);
  const latest=new Map();
  for(const row of state.results) {
    if(row.suite==="fileid-vision-v1" && candidates.get(row.model)?.revision===row.revision && row.benchmark
        && (!latest.has(row.model) || Date.parse(latest.get(row.model).measuredAt)<=Date.parse(row.benchmark.measuredAt)))
      latest.set(row.model,row.benchmark);
  }
  const measured=installed.map(m=>latest.get(m.id)).filter(Boolean);
  const clean=measured.filter(b=>b.probeAccuracy===1 && b.jsonValidRate===1).length;
  const run=state.benchRun;
  const job=state.labRun;
  const stat=(n,label)=>`<div><strong>${n}</strong><small>${label}</small></div>`;
  const summary=`<div class="lab-counts">${stat(installed.length,"Installed")}${stat(measured.length,"Benchmarked")}${stat(clean,"All probes + JSON")}</div>`;
  const comparison=state.accuracyRun;
  const compareLine=comparison ? `<div class="discovery">Vision accuracy · ${esc(comparison.device)} requested · ${comparison.finished}/${comparison.total} tests finished${comparison.testing?" · "+esc(displayName(comparison.testing)):""} · ${esc(new Date(comparison.at*1000).toLocaleTimeString())}</div>` : "";
  const runLine=compareLine+(run ? `<div class="discovery">${esc(run.runtime)} · ${esc(run.device)} requested · ${run.finished}/${run.total} tests finished · ${run.failed} failed${run.testing?" · "+esc(displayName(run.testing)):""} · ${esc(new Date(run.at*1000).toLocaleTimeString())}</div>` : "");
  if(!job) return summary+runLine;
  const download=candidates.get(job.download);
  const complete=job.installed+job.failed>=job.total && job.measured+job.errors>=job.installed;
  const stale=Date.now()/1000-job.at>90;
  const stamp=new Date(job.at*1000).toLocaleTimeString([], {hour:"numeric",minute:"2-digit"});
  const status=complete?"Batch complete":stale?"Last snapshot":state.mode!=="active"?"Tracking paused":"Current batch";
  const done=job.measured+job.errors;
  const progress=(n,max)=>`<progress aria-label="Batch tests finished" value="${n}" max="${max}"></progress>`;
  return `<div class="lab-overview">${summary}<div class="run-status">
    <div class="run-title"><strong>${status}</strong><time>${esc(stamp)}</time></div>
    ${progress(done+job.failed,job.total)}
    <div>${job.installed} of ${job.total} installed · ${done} tests finished · ${job.failed+job.errors} failed</div>
    ${download?`<small>Download · ${esc(displayName(job.download))} · ${(job.downloadBytes/1e9).toFixed(2)} / ${(download.size/1e9).toFixed(2)} GB</small>`:""}
    ${job.testing?`<small>Test · ${esc(displayName(job.testing))}</small>`:""}
  </div></div>
  <div class="discovery">Hugging Face · ${job.sources} publishers · ${job.listed} listings · ${job.reviewed} small-model candidates including alternate conversions</div>${runLine}`;
}

let accuracyMetric = "correct", memoryLimit = "";
const accuracyLabels = {correct:"All answers",exact:"Exact format",count:"Count",position:"Position",json:"JSON count",presence:"Presence",ocr:"Digits"};
function accuracyPanel() {
  const labels=accuracyLabels;
  function board(rows, suite, title, explanation) {
    const groups = new Map();
    const by = suite.startsWith("fileid-vision-v3")?accuracyMetric:"correct";
    const value = row => by==="correct" || by==="exact" ? [row[by],row.total] : row.groups?.[by] || [];
    for (const row of rows || []) {
      if (row.suite!==suite || candidates.get(row.model)?.revision!==row.revision || !Number.isInteger(row.correct)
          || row.correct<0 || row.correct>row.total || row.total!==(suite==="fileid-text-v1"?5:24)) continue;
      const estimate=candidates.get(row.model)?.estimatedResidentGB;
      if(memoryLimit && (!Number.isFinite(estimate) || estimate>Number(memoryLimit))) continue;
      const [hits,total]=value(row);
      if (!Number.isInteger(hits) || !Number.isInteger(total) || total<=0 || hits<0 || hits>total) continue;
      const key = [row.hardware,row.device,row.runtime,row.threads && row.threads+" threads"].filter(Boolean).join(" · ");
      if (!groups.has(key)) groups.set(key,new Map());
      const latest = groups.get(key);
      if (!latest.has(row.model) || Date.parse(latest.get(row.model).measuredAt)<=Date.parse(row.measuredAt))
        latest.set(row.model,row);
    }
    return `<section class="accuracy-board"><h3>${title}</h3><p>${explanation}</p>` +
      ([...groups].map(([key,models])=>{
        const sorted=[...models.values()].sort((a,b)=>value(b)[0]-value(a)[0] || displayName(a.model).localeCompare(displayName(b.model)));
        let rank=0;
        return `<div class="subhead">${esc(key)} · ${models.size} tested</div>` + sorted.map((row,i)=>{
          const [hits,total]=value(row);
          if (!i || value(sorted[i-1])[0]!==hits) rank=i+1;
          const ram=candidates.get(row.model)?.estimatedResidentGB;
          const memory=Number.isFinite(ram) ? ram.toFixed(2)+" GB est. · " : "";
          const detail=row.groups ? Object.entries(row.groups).map(([k,v])=>labels[k]+" "+v.join("/")).join(" · ") +
            (Number.isInteger(row.exact)?" · Exact "+row.exact+"/"+row.total:"") + (row.blank?" · "+row.blank+" blank":"")
            : row.medianSeconds+" s median including startup";
          return `<div class="rank"><b>#${rank}</b><span class="subject">${esc(displayName(row.model))}
            <small>${esc(memory+detail)}</small></span><div class="rank-readout"><strong>${hits}/${total}</strong>
            <div class="meter"><i style="width:${100*hits/total}%"></i></div></div></div>`;
        }).join("");
      }).join("") || (memoryLimit ? '<p>No measured models fit this estimate. Try a larger memory budget.</p>' : '<p>No completed tests for the current catalog.</p>')) + '</section>';
  }
  return '<p>Latest score per model revision and configuration. Ties share a rank. Model memory estimates exclude the OS and other apps. These are synthetic checks. Real photo and document quality still need independent evaluation.</p>' +
    board(state.accuracyResults,"fileid-vision-v3","Vision accuracy · "+labels[accuracyMetric],"24 questions on generated images with a 64-token limit. Word answers can end in a period. Correct JSON can have a code fence. Exact format allows neither.") +
    (state.accuracyResults?.some(r=>r.suite==="fileid-vision-v3-512") ?
      board(state.accuracyResults,"fileid-vision-v3-512","Extended vision test · "+labels[accuracyMetric],
        "Same 24 questions with a 512-token limit and minimum reasoning requested. Scores are separate from the 64-token test.") : "") +
    board(state.textResults,"fileid-text-v1","CPU file questions","Five exact filename or folder answers. Timing includes loading the model for each question.") +
    (state.accuracyResults?.some(r=>r.suite==="fileid-vision-v2") ?
      '<details class="earlier"><summary>Earlier vision scores · 32-token test</summary>' +
      board(state.accuracyResults,"fileid-vision-v2","Earlier vision test","Strict answers with default reasoning settings. Scores are separate from the revised 64-token test.") + '</details>' : "");
}

function modelLab() {
  const choices = (key,title,values) => `<select id="${key}" aria-label="${title}">${options([["",title], ...values],modelFilters[key])}</select>`;
  area.innerHTML = `<div class="lab">
    <div class="toolbar"><button data-lab="catalog" ${pressed(labTab==="catalog")}>Catalog · ${catalog.length}</button>
      <button data-lab="results" ${pressed(labTab==="results")}>Rankings</button>
      <button data-lab="accuracy" ${pressed(labTab==="accuracy")}>Accuracy</button></div>
    <section id="local-summary" aria-label="Installed vision models and current batch">${localSummary()}</section>
    ${labTab==="accuracy"?`<div class="toolbar"><label for="accuracy-metric">Rank vision models by</label>
    <select id="accuracy-metric">${options(Object.entries(accuracyLabels),accuracyMetric)}</select>
    <label for="memory-limit">Model memory budget</label>
    <select id="memory-limit">${options([["","Any size"],...[1,2,3,4,6,8,12,16,24].map(gb=>[String(gb),"Up to "+gb+" GB"])],memoryLimit)}</select></div><div id="accuracy">${accuracyPanel()}</div>`:labTab==="catalog"?`<p>${state.inventory ? `RAM estimates reflect the last ${esc(state.inventory.host==="win32"?"Windows":state.inventory.host)} inventory. <button class="link" data-action="installed">Show installed</button>` : "The local runner tests installed GGUF vision models with a projector."} Shared and Apple catalogs overlap.</p>
      <div class="toolbar">${search("Find a model or repository",modelQuery)}
      ${choices("role","All tasks",[...new Set(catalog.map(m=>m.role))].map(key=>[key,key]))}
      ${choices("format","All formats",[["gguf","GGUF"],["mlx","MLX"]])}
      ${choices("scope","Both catalogs",[["Apple","Apple"],["Shared","Shared"],["installed","Installed vision models"],["runner","Vision test candidates"],["picked","Selected only"]])}</div>
      <div id="pick-summary"></div><div id="candidates"></div>`:
      `<p>Compare one test batch on one machine. Accuracy covers synthetic color, counting and OCR questions. It cannot predict photo or Chat quality.</p>
      <div class="toolbar"><label class="secondary upload">Import benchmark JSONL<input type="file" id="import" accept=".jsonl,.json,.ndjson"></label>
      <select id="metric" aria-label="Rank by">${options(Object.entries(metrics).map(([id,[name]])=>[id,name]),metric)}</select>
      <select id="batch" aria-label="Run and hardware"></select></div>
      <label class="passed-filter"><input type="checkbox" id="perfect-only" ${perfectOnly?"checked":""}> Show only models with 5/5 probes and 2/2 valid JSON responses</label><div id="ranking"></div>`}
    </div>`;
  if(labTab==="catalog") modelList();
  else if(labTab==="results") rankings();
}

function exportPlan() {
  const selection=[...picked].map(key=>candidates.get(key));
  const runnable=selection.filter(m=>m.runnable);
  currentDetail="";
  modal.innerHTML=`<button class="close" data-action="close" aria-label="Close">${icon("x",21)}</button>
    <div class="eyebrow">Local benchmark</div><h2 id="dialog-title">Test plan</h2>
    <p>${selection.length} selected · ${runnable.length} GGUF vision candidates · ${selection.length-runnable.length} for future suites.</p>
    <p>Save your choices as a JSON file. The test runner only uses models already installed and verified by FileID. Each host must support the chosen entries. No downloads or license acceptance happen here.</p>
    ${runnable.length?`<h3>After approval</h3><p>Use the saved plan with FileID’s trusted model_bench executable. Results appear under Rankings as they arrive.</p>
      <code>python3 design-preview/production/track.py bench /path/to/fileid-tests.json --runner /path/to/model_bench</code>`:"<p>Choose a vision test candidate to enable the existing local benchmark.</p>"}
    <p><a href="production/README.md" class="ref">Runner setup and limitations ↗</a></p>
    ${button("download","Save test plan","primary")}`;
  modal.showModal();
}

function download() {
  const all=[...picked].map(key=>candidates.get(key));
  const plan={suite:"fileid-vision-v1",models:all.filter(m=>m.runnable),pending:all.filter(m=>!m.runnable)};
  const url=URL.createObjectURL(new Blob([JSON.stringify(plan,null,2)],{type:"application/json"}));
  const a=document.createElement("a");
  a.href=url; a.download="fileid-tests.json"; a.click();
  setTimeout(()=>URL.revokeObjectURL(url),5000);
  modal.close();
}

async function importRun(file) {
  if (!file) return;
  try {
    if(file.size>5000000) throw Error("File too large");
    const rows=(await file.text()).trim().split(/\r?\n/).map(line=>JSON.parse(line));
    const seen=new Set();
    for(const row of rows) {
      const b=row.benchmark;
      if(typeof row.model!=="string" || !row.model || seen.has(row.model)) throw Error("One result per model per run");
      seen.add(row.model);
      if(row.error && typeof row.error==="string" && !b) continue;
      if(row.error || !b || typeof b.hardware!=="string" || !b.hardware || !Number.isFinite(b.loadSeconds) ||
        !b.measuredAt || Object.keys(metrics).some(key=> b[key]!=null && (!Number.isFinite(b[key]) || b[key]<0 || (metrics[key][1]===100 && b[key]>1)))) throw Error("Invalid benchmark");
    }
    imported=rows.map(({model,benchmark,error})=>({model,benchmark,error,batch:"Imported run"}));
    selectedBatch="";
    rankings();
  } catch {
    notice("Import one valid model_bench JSONL run with one result per model.");
  }
}

function rankings() {
  const groups=new Map(), failures=[];
  for (const row of [...imported,...state.results.slice().reverse()]) {
    if(row.error) {failures.push(row); continue;}
    const key=[row.batch,row.runtime,row.device,row.suite,row.benchmark.hardware].filter(Boolean).join(" · ");
    if (!groups.has(key)) groups.set(key,[]);
    groups.get(key).push(row);
  }
  if(!groups.has(selectedBatch)) selectedBatch=groups.keys().next().value||"";
  $("#batch").innerHTML=options([...groups.keys()].map(key=>[key,key]),selectedBatch);
  $("#batch").hidden=!selectedBatch;
  const [title,factor,unit,direction]=metrics[metric];
  const list=groups.get(selectedBatch)||[];
  const matching=list.filter(row=>!perfectOnly || (row.benchmark.probeAccuracy===1 && row.benchmark.jsonValidRate===1));
  const valid=matching.filter(row=>Number.isFinite(row.benchmark[metric])).sort((a,b)=>(a.benchmark[metric]-b.benchmark[metric])*direction);
  let rank=0;
  $("#ranking").innerHTML=`<div class="subhead">${title} · ${direction===1?"lower":"higher"} is better</div>
    ${valid.map(({model,benchmark},i)=>{
      if(!i||valid[i-1].benchmark[metric]!==benchmark[metric]) rank=i+1;
      const pct=n=>Number.isFinite(n)?Math.round(n*100)+"%":"—";
      const score=benchmark[metric], maximum=valid.at(direction===1?-1:0).benchmark[metric];
      const width=factor===100?score*100:maximum>0?score/maximum*100:0;
      return `<div class="rank"><b>#${rank}</b><span class="subject">${esc(displayName(model))}
        <small>${pct(benchmark.probeAccuracy)} probes · ${pct(benchmark.jsonValidRate)} JSON · ${benchmark.secondsPerImage==null?"—":esc(benchmark.secondsPerImage)+" s/image"}</small></span>
        <div class="rank-readout"><strong>${+(score*factor).toFixed(4)}${unit}</strong><div class="meter"><i style="width:${width}%"></i></div></div></div>`;
    }).join("")||`<div class="empty"><h3>${perfectOnly&&list.length?"No matching measurements":list.length?"Metric unavailable":"No measurements yet"}</h3><p>Import one comparable GGUF vision run, or prepare a test plan from the catalog.</p>${button("catalog","Choose models","secondary")}</div>`}
    ${matching.filter(row=>row.benchmark[metric]==null).map(row=>`<p>${esc(row.model)} · No measurement</p>`).join("")}
    ${failures.length?"<h3>Failed tests across runs</h3>":""}
    ${failures.map(row=>`<p>${esc(row.batch)} · ${esc(row.model)} · ${esc(row.error)}</p>`).join("")}`;
}

function render() {
  page=Object.hasOwn(pages,location.hash.slice(1)) ? location.hash.slice(1) : "tasks";
  hero();
  if(page==="models") modelLab();
  else if(page==="activity") activity();
  else renderTasks();
}

function restore(control) {
  if(!control) return;
  const key=Object.keys(control.dataset)[0];
  const replacement=key? area.querySelector(`[data-${key}="${CSS.escape(control.dataset[key])}"]`):control.id?document.getElementById(control.id):null;
  replacement?.focus({preventScroll:true});
}

document.addEventListener("click",event=>{
  const el=event.target.closest("button");
  if(!el) return;
  const data=el.dataset;
  if(data.detail) return showDetail(data.detail);
  if(data.action==="close") return modal.close();
  if(data.action==="next") return showDetail("next");
  if(data.action==="export") return exportPlan();
  if(data.action==="download") return download();
  if(data.group || data.action==="clear") {
    group=Number(data.group??-1);
    query=platform=priority="";tab="all";renderTasks();
    if(data.group && matchMedia("(max-width:760px)").matches) $(".main-list").scrollIntoView({block:"start"});
  }
  if(data.tab){ tab=data.tab;taskBody(); }
  if(data.action==="installed"){
    modelFilters.scope="installed"; modelFilters.role=modelFilters.format=modelQuery=""; limit=40; modelLab();
  }
  if(data.lab || data.action==="catalog"){labTab=data.lab||"catalog";modelLab();}
  if(["selectAll","resetModels","more"].includes(data.action)){
    if(data.action==="more") limit+=60;
    if(data.action==="selectAll") models().forEach(m=>picked.add(m.id));
    if(data.action==="resetModels") picked.clear();
    keepPicks();modelList();
  }
  restore(el);
});
modal.addEventListener("click",event=>{
  if(event.target===modal) {
    const box=modal.getBoundingClientRect();
    if(event.clientX<box.left || event.clientX>box.right || event.clientY<box.top || event.clientY>box.bottom) modal.close();
  }
});
area.addEventListener("input",event=>{
  if(event.target.id!=="search") return;
  if(page==="models") {modelQuery=event.target.value;limit=40;modelList();}
  else {query=event.target.value;taskBody();}
});
area.addEventListener("change",({target})=>{
  const {id,value}=target;
  if(id==="platform"){platform=value;taskBody();}
  if(id==="priority"){priority=value;taskBody();}
  if(Object.hasOwn(modelFilters,id)){modelFilters[id]=value;limit=40;modelList();}
  if(target.dataset.model) {
    if(target.checked) picked.add(target.dataset.model);
    else picked.delete(target.dataset.model);
    keepPicks();modelList();restore(target);
  }
  if(id==="perfect-only"){perfectOnly=target.checked;rankings();}
  if(id==="memory-limit"){memoryLimit=value;$("#accuracy").innerHTML=accuracyPanel();}
  if(id==="accuracy-metric"){accuracyMetric=value;$("#accuracy").innerHTML=accuracyPanel();}
  if(id==="metric"){metric=value;rankings();}
  if(id==="batch"){selectedBatch=value;rankings();}
  if(id==="import") {importRun(target.files[0]);target.value="";}
});
window.addEventListener("hashchange",()=>{if(state){modal.close();render();window.scrollTo(0,0);}});
window.planUpdate = data => {
  $("#warning").hidden=true;
  if(state && state.version===data.version) {
    if(page==="tasks") scanProgress();
    if(page==="models" && state.labRun && Date.now()/1000-state.labRun.at>90) $("#local-summary").innerHTML=localSummary();
    return;
  }
  const initial=!state;
  const reportsChanged=["scanReport","trainingReport","intentReport","typeReport","geometryReport","transferReport","embeddedReport"]
    .some(key=>JSON.stringify(state?.[key])!==JSON.stringify(data[key]));
  const inventoryChanged=state?.inventory?.at!==data.inventory?.at;
  const testsChanged=state?.results?.length!==data.results.length;
  const logChanged=state?.events?.length!==data.events.length || state?.mode!==data.mode;
  const accuracyChanged=state?.accuracyResults?.length!==data.accuracyResults?.length || state?.textResults?.length!==data.textResults?.length;
  state=data;
  if(initial) {
    if (state.accuracyResults?.length || state.textResults?.length) labTab="accuracy";
    return render();
  }
  if(page==="tasks") scanProgress();
  if(page==="tasks" && reportsChanged && $("#field-report")) {
    const panel=$("#field-report");
    const expanded=Array.from(panel.querySelectorAll?.("details") || [],item=>item.open);
    panel.innerHTML=fieldReport();
    panel.querySelectorAll?.("details").forEach((item,i)=>{ item.open=!!expanded[i]; });
  }
  if(page==="models" && $("#local-summary")) $("#local-summary").innerHTML=localSummary();
  if(!logChanged && !inventoryChanged && !testsChanged && !accuracyChanged) return;
  hero();
  const control=document.activeElement;
  if(page==="tasks"){taskBody();$(".toolbar .primary").textContent=state.mode==="pending"?"Review kickoff":"What's next?";}
  if(page==="activity") activity();
  if(page==="models" && labTab==="results") rankings();
  if(page==="models" && labTab==="accuracy" && accuracyChanged) $("#accuracy").innerHTML=accuracyPanel();
  if(page==="models" && labTab==="catalog" && (inventoryChanged||testsChanged)) modelList();
  if(modal.open && currentDetail) showDetail(currentDetail);
  else if(!control.isConnected) restore(control);
  if(logChanged) notice(state.events.at(-1)?.note || "Plan updated");
};

// Script loading keeps live updates available to a directly opened file:// page.
function poll() {
  if(document.hidden || $("#refresh-log")) return;
  const script=document.createElement("script");
  script.id="refresh-log";
  script.src="production/progress.js?v="+Date.now();
  script.onload=()=>script.remove();
  script.onerror=()=>{ $("#warning").hidden=false; if(state && page==="tasks") scanProgress(); script.remove(); };
  document.head.append(script);
}
setInterval(poll,3500);
document.addEventListener("visibilitychange",poll);
const tile=document.createElement("canvas");
tile.width=tile.height=128;
const ctx=tile.getContext("2d");
if(ctx){
  const image=ctx.createImageData(128,128);
  for(let i=0;i<image.data.length;i+=4){
    const n=52.9829189*((.06711056*(i/4%128)+.00583715*Math.floor(i/512))%1)%1;
    image.data.fill(n>.5?255:0,i,i+3);
    image.data[i+3]=Math.abs(n-.5)*25;
  }
  ctx.putImageData(image,0,0);
  $("#lamp").style.setProperty("--grain","url("+tile.toDataURL()+")");
}
