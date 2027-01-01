// Exercise the offline dashboard without a browser, server or real progress log.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");

const elements = new Map();
function element(key) {
  if (!elements.has(key)) elements.set(key, {
    classList: { toggle() {} }, addEventListener() {}, getContext() { return null; }
  });
  return elements.get(key);
}
const context = vm.createContext({
  document: {
    querySelector: element, querySelectorAll: () => [], addEventListener() {},
    createElement: element, activeElement: { isConnected:true }
  },
  addEventListener() {}, setInterval() {}, clearTimeout() {}, setTimeout() {},
  location: { hash:"#models" }, localStorage: { getItem: () => null }
});
context.window = context;
for (const file of ["../glyphs.js","backlog.js","catalog.js","plan.js"]) {
  vm.runInContext(readFileSync(join(__dirname,file), "utf8"),context,{filename:file});
}
const models = context.catalog.filter(m => m.runnable).slice(0,4);
const row = (i,correct,hardware="A") => ({
  model:models[i].id, revision:models[i].revision, suite:"fileid-vision-v3", total:24,
  correct, hardware, runtime:"llama.cpp", device:"GPU", measuredAt:"2026-11-01T12:00:00Z",
  exact:correct-1, groups:{count:[1,4]}
});
const first = {
  version:1, mode:"active", events:[], results:[],
  accuracyResults:[row(0,10),row(1,15),row(2,15),row(1,8,"<B>"),
    {...row(2,24),measuredAt:"2026-09-01T12:00:00Z"}, {...row(3,23),revision:"obsolete"}]
};
context.planUpdate(first);
const html = element("#workspace").innerHTML;
assert.match(html,/Vision accuracy/);
assert.match(html,/&lt;B&gt;/);
assert.equal((html.match(/#1</g)||[]).length,3);
assert.match(html,/#3</);
assert.doesNotMatch(html,/24\/24|23\/24/);
assert.ok(html.indexOf("15/24") < html.indexOf("10/24"));
assert.match(vm.runInContext('accuracyMetric="count"; accuracyPanel()',context),/1\/4/);
assert.match(vm.runInContext('accuracyMetric="exact"; accuracyPanel()',context),/14\/24/);
vm.runInContext('accuracyMetric="correct"',context);
models[0].estimatedResidentGB = 2;
models[1].estimatedResidentGB = 3;
models[2].estimatedResidentGB = null;
const small=vm.runInContext('memoryLimit="2"; accuracyPanel()',context);
assert.match(small,/2\.00 GB est/);
assert.match(small,/10\/24/);
assert.doesNotMatch(small,/15\/24/);
vm.runInContext('memoryLimit=""',context);
context.planUpdate({...first,version:2,events:[{note:"Complete"}],accuracyResults:[row(2,20),{...row(2,22),suite:"fileid-vision-v3-512"}]});
assert.match(element("#accuracy").innerHTML,/20\/24/);
assert.match(element("#accuracy").innerHTML,/20\/24[\s\S]*Extended vision test[\s\S]*22\/24/);
vm.runInContext('labTab="results"; modelLab()',context);
assert.match(element("#ranking").innerHTML,/No measurements yet/);
vm.runInContext('labTab="catalog"; modelLab()',context);
assert.match(element("#candidates").innerHTML,/data-/);
context.location.hash = "#tasks";
vm.runInContext("render()",context);
assert.match(element("#workspace").innerHTML,/Train a FileID model/);
context.planUpdate({...first,version:3,scanReport:{inventory:12,processed:7,total:10,tagged:5,failed:1,
  sample:4,captions:12,disagree:2,at:100},trainingReport:{base:3,adapted:7,total:8,train:16},
  typeReport:{total:12,metadata:8,headers:3,unknown:1},
  geometryReport:{total:4,yes:3,rows:[{model:models[1].id,budget:512,correct:2,blank:1}]},
  transferReport:{base:4,adapted:3,total:6,rules:6},intentReport:{base:2,adapted:4,total:5,rust:3},
  libraryAnalysis:{captioned:1,total:20,at:110},embeddedReport:{verified:true,files:12}});
assert.match(element("#field-report").innerHTML,/70.0%/);
assert.match(element("#field-report").innerHTML,/FileID adapter/);
assert.match(element("#field-report").innerHTML,/3 header suggestions/);
assert.match(element("#field-report").innerHTML,/2\/4 .*1 blank .*512 token limit/);
assert.match(element("#field-report").innerHTML,/rules given the task 6\/6/);
assert.match(element("#field-report").innerHTML,/Search intent .*4\/5/);
assert.match(element("#field-report").innerHTML,/standalone Rust classifier 3\/5/);
assert.match(element("#current-scan").innerHTML,/Waiting for an update/);
const forecast=vm.runInContext("analysisForecast",context);
const eta=(...args)=>forecast(...args).label;
const start={at:100,captioned:0,total:3000};
assert.equal(eta({...start,at:110},null,110),"Estimating time remaining…");
assert.equal(eta({...start,at:220,captioned:2},start,220),"About 2 d 1 hr 58 min remaining");
assert.equal(eta({...start,at:220,captioned:2},start,600),"Waiting for an update");
assert.equal(eta({...start,at:220,captioned:3000},start,900),"Complete");
assert.equal(eta({at:160,total:12,captioned:10},{at:40,total:12,captioned:0},160),"About 1 min remaining");
assert.equal(eta({at:180,total:12,captioned:0},null,180),"Estimating time remaining…");
assert.match(element("#current-scan").innerHTML,/19 without a description/);
assert.match(element("#field-report").innerHTML,/omits 12 external runtime files/);
assert.match(element("#current-scan").innerHTML,/1 of 20 saved .*5.00%/);
context.planUpdate({...first,version:4,events:[{task:"CORE-11",status:"running",note:"A & <B>",at:"2026-01-01"}]});
assert.match(element("#active-list").innerHTML,/CORE-11[\s\S]*A &amp; &lt;B&gt;/);
assert.equal(element("#current-scan").hidden,true);
// ETA stays anchored to the report, even when polling the same data again.
const now=Math.floor(Date.now()/1000);
const analysisStart={at:now-600,captioned:10,total:50};
const libraryAnalysis={at:now,captioned:20,total:50};
const live={...first,version:5,events:[],analysisStart,libraryAnalysis,mode:"active"};
context.planUpdate(live);
assert.equal(element("#active-work").hidden,false);
assert.match(element("#current-scan").innerHTML,/60 saved\/hr/);
assert.match(element("#current-scan").innerHTML,/ETA <time datetime=/);
assert.match(element("#current-scan").innerHTML,/10 min elapsed/);
const estimate=forecast(libraryAnalysis,analysisStart,now+60);
assert.equal(estimate.finish,now+1800);
assert.equal(estimate.label,"About 29 min remaining");
context.planUpdate({...live,version:6,mode:"paused"});
assert.match(element("#current-scan").innerHTML,/Paused/);
assert.doesNotMatch(element("#current-scan").innerHTML,/ETA |saved\/hr/);
context.planUpdate({...live,version:7,libraryAnalysis:{...libraryAnalysis,at:now-300}});
assert.match(element("#current-scan").innerHTML,/Waiting for an update/);
assert.doesNotMatch(element("#current-scan").innerHTML,/ETA /);
context.planUpdate({...live,version:8,libraryAnalysis:{...libraryAnalysis,captioned:50}});
assert.match(element("#current-scan").innerHTML,/Complete/);
assert.doesNotMatch(element("#current-scan").innerHTML,/ETA /);
context.planUpdate({...live,version:9,libraryAnalysis:{...libraryAnalysis,captioned:-1}});
assert.equal(element("#current-scan").hidden,true);
for(let step=0;step<=600;step+=120) {
  const result=forecast({at:now+step,captioned:20,total:50},analysisStart,now+step);
  if(step===600) assert.equal(result.label,"Waiting for progress");
}
const rolling=forecast({at:now+720,captioned:40,total:50},analysisStart,now+720);
assert.equal(rolling.basis,"recent pace");
assert.equal(rolling.perHour,100);
assert.equal(rolling.finish,now+1080);
// The same pass resumed since the last poll. Discard pre-pause speeds.
const resumed={at:now+730,captioned:40,total:50};
assert.equal(forecast({...resumed,at:now+740},resumed,now+740).finish,undefined);
assert.equal(forecast({...resumed,at:now+850,captioned:42},resumed,now+850).perHour,60);
assert.equal(eta({at:now+721,captioned:1,total:50},null,now+721),"Estimating time remaining…");
const pair={...libraryAnalysis,started:now-100,primary:"inkling_2_mini_gguf_ud_iq3_xxs",
  fallback:"qwen2_5_vl_7b_instruct_gguf_q4_k_m",preserved:16,primarySaved:3,fallbackSaved:1};
const report=(version,phase,extra={})=> {
  context.planUpdate({...live,version,libraryAnalysis:{...pair,phase,...extra}});
  return element("#current-scan").innerHTML;
};
const slow=forecast(pair,{...pair,at:now-100,captioned:16,total:50},now);
assert.equal(slow.early,true);
const rough=forecast({...pair,total:90000},{...pair,at:now-100,captioned:16,total:90000},now);
assert.equal(rough.rough,true);
assert.match(rough.label,/days remaining/);
const primary=report(10,"primary");
assert.match(primary,/Primary · <b>Inkling 2 Mini<\/b> · 3 saved · Running/);
assert.match(primary,/16 earlier captions kept/);
assert.doesNotMatch(primary,/ETA /); // The previous model's speed does not apply.
assert.match(report(11,"fallback"),/Fallback · <b>Qwen2.5-VL 7B<\/b> · 1 saved · Running/);
assert.doesNotMatch(report(12,"primary",{at:now-500}),/Running|ETA /);
assert.match(report(13,"verifying",{captioned:50}),/Verifying export/);
assert.match(report(14,"review",{unresolved:2}),/2 still blank after both models/);
assert.match(report(15,"error"),/Stopped/);
assert.doesNotMatch(report(16,"paused"),/Running|ETA /);
assert.match(report(17,"complete",{captioned:50}),/Complete/);
const hybrid={...pair,primary:pair.fallback,fallback:pair.primary,stageDone:4,stageTotal:34,
  checked:0,checks:0,samples:0,missed:0,blanks:0};
const hybridReport=(version,phase,extra={})=>{
  const scan={...hybrid,phase,...extra};
  context.planUpdate({...live,version,libraryAnalysis:scan,analysisStart:{...scan,at:now-120,stageDone:0}});
  return element("#current-scan").innerHTML;
};
assert.match(hybridReport(18,"primary"),/First pass early ETA[\s\S]*Inkling review time excluded/);
assert.match(hybridReport(19,"fallback",{blanks:5,stageTotal:5}),/Blank retries[\s\S]*4 of 5 checked/);
assert.match(hybridReport(20,"copy"),/Preparing Inkling checks/);
const checking=hybridReport(21,"checks",{captioned:50,checked:4,checks:10,samples:2,stageTotal:10});
assert.match(checking,/4 of 10 checked[\s\S]*Quality checks early ETA/);
assert.match(checking,/Inkling 2 Mini[\s\S]*8 flagged \+ 2 spot checks[\s\S]*Running/);
assert.doesNotMatch(checking,/Verifying export/);
assert.match(hybridReport(22,"review",{checked:10,checks:10,missed:2}),/2 checks unavailable/);
assert.doesNotMatch(hybridReport(23,"paused"),/Running|ETA /);
const waitingForRam=hybridReport(24,"primary",{guard:"memory",retry:1});
assert.match(waitingForRam,/Waiting for available memory[\s\S]*automatic resume[\s\S]*retry 1/);
assert.doesNotMatch(waitingForRam,/Running|ETA |files\/hr/);
assert.match(hybridReport(25,"checks",{guard:"stall"}),/Restarting stalled analysis/);
assert.match(hybridReport(26,"primary",{guard:"worker"}),/Retrying analysis/);
assert.match(hybridReport(27,"primary",{guard:"memory",at:now-600}),/Waiting for an update/);
assert.match(hybridReport(28,"primary"),/Running/);
console.log("Dashboard ranking, refresh, escaping, navigation and training tasks passed.");
