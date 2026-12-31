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

function hero() {
  const verified = tasks.filter(t => statusOf(t)==="done").length;
  const running = tasks.filter(t => statusOf(t)==="running").length;
  $("#mode").innerHTML = `<i class="${state.mode}"></i>${modeText[state.mode]}${running ? " · " + running + " in progress" : ""}`;
  $("h1").textContent = pages[page];
  $("#hero").classList.toggle("compact",page!=="tasks");
  $("#completion").innerHTML = page==="tasks" ?
    `<progress aria-label="Verified tasks" max="${tasks.length}" value="${verified}"></progress><span><b>${verified}</b> of ${tasks.length} verified</span>`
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

function renderTasks() {
  area.innerHTML = `<div class="board">${sidebar()}<div class="main-list">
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
let imported=[], picked=new Set();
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
  const readings=[];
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

function modelLab() {
  const choices = (key,title,values) => `<select id="${key}" aria-label="${title}">${options([["",title], ...values],modelFilters[key])}</select>`;
  area.innerHTML = `<div class="lab">
    <div class="toolbar"><button data-lab="catalog" ${pressed(labTab==="catalog")}>Catalog · ${catalog.length}</button>
      <button data-lab="results" ${pressed(labTab==="results")}>Rankings</button></div>
    ${labTab==="catalog"?`<p>${state.inventory ? `<strong>${catalog.filter(m=>onHost(m)?.installed).length} installed vision variants</strong> · ${esc(state.inventory.host==="win32"?"Windows":state.inventory.host)} · Checked ${esc(new Date(state.inventory.at).toLocaleString())}. RAM estimates reflect that check. <button class="link" data-action="installed">Show installed</button>` : "The local runner tests installed GGUF vision models with a projector."} Shared and Apple catalogs overlap.</p>
      <div class="toolbar">${search("Find a model or repository",modelQuery)}
      ${choices("role","All tasks",[...new Set(catalog.map(m=>m.role))].map(key=>[key,key]))}
      ${choices("format","All formats",[["gguf","GGUF"],["mlx","MLX"]])}
      ${choices("scope","Both catalogs",[["Apple","Apple"],["Shared","Shared"],["installed","Installed vision models"],["runner","Vision test candidates"],["picked","Selected only"]])}</div>
      <div id="pick-summary"></div><div id="candidates"></div>`:
      `<p>Compare one test batch on one machine. Accuracy covers synthetic color, counting and OCR questions. It cannot predict photo or Chat quality.</p>
      <div class="toolbar"><label class="secondary upload">Import benchmark JSONL<input type="file" id="import" accept=".jsonl,.json,.ndjson"></label>
      <select id="metric" aria-label="Rank by">${options(Object.entries(metrics).map(([id,[name]])=>[id,name]),metric)}</select>
      <select id="batch" aria-label="Run and hardware"></select></div><div id="ranking"></div>`}
    </div>`;
  if(labTab==="catalog") modelList();
  else rankings();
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
    const key=row.batch+" · "+row.benchmark.hardware;
    if (!groups.has(key)) groups.set(key,[]);
    groups.get(key).push(row);
  }
  if(!groups.has(selectedBatch)) selectedBatch=groups.keys().next().value||"";
  $("#batch").innerHTML=options([...groups.keys()].map(key=>[key,key]),selectedBatch);
  $("#batch").hidden=!selectedBatch;
  const [title,factor,unit,direction]=metrics[metric];
  const list=groups.get(selectedBatch)||[];
  const valid=list.filter(row=>Number.isFinite(row.benchmark[metric])).sort((a,b)=>(a.benchmark[metric]-b.benchmark[metric])*direction);
  let rank=0;
  $("#ranking").innerHTML=`<div class="subhead">${title} · ${direction===1?"lower":"higher"} is better</div>
    ${valid.map(({model,benchmark},i)=>{
      if(!i||valid[i-1].benchmark[metric]!==benchmark[metric]) rank=i+1;
      return `<div class="rank"><b>#${rank}</b><span>${esc(model)}</span><strong>${+(benchmark[metric]*factor).toFixed(4)}${unit}</strong></div>`;
    }).join("")||`<div class="empty"><h3>${list.length?"Metric unavailable":"No measurements yet"}</h3><p>Import one comparable GGUF vision run, or prepare a test plan from the catalog.</p>${button("catalog","Choose models","secondary")}</div>`}
    ${list.filter(row=>row.benchmark[metric]==null).map(row=>`<p>${esc(row.model)} · No measurement</p>`).join("")}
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
  if(id==="metric"){metric=value;rankings();}
  if(id==="batch"){selectedBatch=value;rankings();}
  if(id==="import") {importRun(target.files[0]);target.value="";}
});
window.addEventListener("hashchange",()=>{if(state){modal.close();render();window.scrollTo(0,0);}});
window.planUpdate = data => {
  $("#warning").hidden=true;
  if(state && state.version===data.version) return;
  const initial=!state;
  const inventoryChanged=state?.inventory?.at!==data.inventory?.at;
  const testsChanged=state?.results?.length!==data.results.length;
  state=data;
  if(initial) return render();
  hero();
  const control=document.activeElement;
  if(page==="tasks"){taskBody();$(".toolbar .primary").textContent=state.mode==="pending"?"Review kickoff":"What's next?";}
  if(page==="activity") activity();
  if(page==="models" && labTab==="results") rankings();
  if(page==="models" && labTab==="catalog" && inventoryChanged) modelLab();
  else if(page==="models" && labTab==="catalog" && testsChanged) modelList();
  if(modal.open && currentDetail) showDetail(currentDetail);
  else if(!control.isConnected) restore(control);
  notice(state.events.at(-1)?.note || "Plan updated");
};

// Script loading keeps live updates available to a directly opened file:// page.
function poll() {
  if(document.hidden || $("#refresh-log")) return;
  const script=document.createElement("script");
  script.id="refresh-log";
  script.src="production/progress.js?v="+Date.now();
  script.onload=()=>script.remove();
  script.onerror=()=>{ $("#warning").hidden=false;script.remove(); };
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
