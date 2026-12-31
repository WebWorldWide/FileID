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
const eta=vm.runInContext("analysisEta",context);
const start={at:100,captioned:0,total:3000};
assert.equal(eta({...start,at:110},null,110),"Estimating time remaining…");
assert.equal(eta({...start,at:220,captioned:2},start,220),"About 2 d 2 hr remaining");
assert.equal(eta({...start,at:220,captioned:2},start,600),"Waiting for an update");
assert.equal(eta({...start,at:220,captioned:3000},start,900),"Complete");
assert.equal(eta({at:160,total:12,captioned:10},{at:40,total:12,captioned:0},160),"About 1 min remaining");
assert.equal(eta({at:180,total:12,captioned:0},null,180),"Estimating time remaining…");
assert.match(element("#field-report").innerHTML,/19 without a description/);
assert.match(element("#field-report").innerHTML,/omits 12 external runtime files/);
assert.match(element("#current-scan").innerHTML,/1 of 20 saved .*5.00%/);
context.planUpdate({...first,version:4,events:[{task:"CORE-11",status:"running",note:"A & <B>",at:"2026-01-01"}]});
assert.match(element("#active-list").innerHTML,/CORE-11[\s\S]*A &amp; &lt;B&gt;/);
assert.equal(element("#current-scan").hidden,true);
console.log("Dashboard ranking, refresh, escaping, navigation and training tasks passed.");
