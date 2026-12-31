// The demo separates discovery and tagging so each step can be inspected.
// A native client should read the engine's counters, including partial failures.
const analysisSteps = [
  { name: "Scan", detail: "Find files in your folders.", total: collection.length },
  { name: "Analyze", detail: "Add tags so you can search for things like mountains or tents.", total: collection.length },
  { name: "Deep Analyze", detail: "Write a longer description of each photo and clip. This takes more time. You can use your library without it.",
    total: collection.filter(file => file.source).length },
];

function stepState(index) {
  if (index < ui.phase) return "Done";
  if (index > ui.phase) return index === 2 ? "Optional" : "Next";
  if (ui.scanned === analysisSteps[index].total) return "Done";
  return ui.scan ? "Running" : "Paused";
}

function scanStatus() {
  const step = analysisSteps[ui.phase];
  const done = stepState(ui.phase) === "Done";
  const rows = analysisSteps.map(({name}, index) => {
    const state = stepState(index);
    const badge = state === "Done" ? svg("circle-check", 17) : `<i>${index + 1}</i>`;
    return `<span class="step ${state}">${badge}<span>${name}</span>
      <small>${state === "Running" ? '<span id="percent">' + Math.round(100 * ui.scanned / step.total) + '%</span>' : state}${index === 2 ? svg("chevron-right",14) : ""}</small></span>`;
  }).join("");
  return `<button class="steps-link" data-page="Deep Analyze" title="Review steps and start Deep Analyze">
      <span>${rows}</span></button>
    <progress id="scan-meter" aria-label="${step.name}" max="${step.total}" value="${ui.scanned}"></progress>
    <div><span id="scanned">${done ? ui.phase === 2 ? ui.scanned + " described" : ui.scanned + " files ready" : ui.scanned + " of " + step.total + " files"}</span>
    <button data-do="rescan">${done ? svg("refresh-cw", 14) + "Rescan" : ui.scan ? "Pause" : "Resume"}</button></div>`;
}

function analysisPanel() {
  const step = analysisSteps[ui.phase];
  const done = stepState(ui.phase) === "Done";
  const deepDone = stepState(2) === "Done";
  return `<ol class="workflow">${analysisSteps.map(({name,detail,total}, index) =>
    `<li class="${stepState(index)}"><span>${stepState(index) === "Done" ? svg("circle-check",24) : index + 1}</span>
      <div><strong>${name}</strong><p>${detail}</p></div>
      <small>${stepState(index) === "Done" ? total + " files" : stepState(index)}</small></li>`).join("")}</ol>
    <div class="run-controls">${done ?
      deepDone ? `<strong>${step.total} descriptions ready</strong><button class="primary" data-page="Library">Open library</button>` :
        `<button class="primary" data-do="deep">Start Deep Analyze</button><span>${analysisSteps[2].total} sample photos and clips</span>` :
      `<div><strong>${step.name} · ${stepState(ui.phase)}</strong> <span id="run-count">${ui.scanned} of ${step.total} files</span>
      <progress id="run-meter" aria-label="${step.name}" max="${step.total}" value="${ui.scanned}"></progress></div>
      <button class="primary" data-do="rescan">${ui.scan ? "Pause" : "Resume"}</button>`}</div>`;
}

function analysisPage() {
  return `<p>FileID finds and tags your files automatically. You decide whether to add detailed descriptions.</p>
    <section class="analysis-panel">${analysisPanel()}</section>
    <h2>Sample descriptions</h2>${[0, 1, 6].map(id =>
      `<button class="description" data-file="${id}">${artwork(collection[id])}<span><strong>${collection[id].name}</strong>${collection[id].description}</span></button>`).join("")}`;
}

let scanTimer;
function refreshScan(message) {
  document.body.classList.toggle("scanning", ui.scan);
  announce(message);
  const status = document.querySelector(".scan");
  if (!status) return;
  const panel = document.querySelector(".analysis-panel");
  const active = document.activeElement;
  const focus = status.contains(active) ? status : panel?.contains(active) ? panel : null;
  status.innerHTML = scanStatus();
  if (panel) panel.innerHTML = analysisPanel();
  if (focus) {
    const button = focus.querySelector(active.matches(".steps-link") ? ".steps-link" : "[data-do],.primary");
    button?.focus({preventScroll:true});
  }
}

function scan(deep = false) {
  clearInterval(scanTimer);
  if (stepState(ui.phase) === "Done") {
    ui.phase = deep ? 2 : 0;
    ui.scanned = 0;
  }
  ui.scan = !ui.scan;
  refreshScan(analysisSteps[ui.phase].name + (ui.scan ? " started" : " paused"));
  if (!ui.scan) return;
  scanTimer = setInterval(() => {
    const current = analysisSteps[ui.phase];
    ui.scanned++;
    if (ui.scanned === current.total) {
      if (ui.phase === 0) {
        ui.phase = 1;
        ui.scanned = 0;
        refreshScan("Scan complete. Adding searchable tags.");
      } else {
        clearInterval(scanTimer);
        ui.scan = false;
        refreshScan(ui.phase === 1 ? "Library ready. Deep Analyze is optional." : "Deep Analyze complete");
      }
      return;
    }
    document.querySelectorAll("#scan-meter, #run-meter").forEach(meter => meter.value = ui.scanned);
    const percent = document.querySelector("#percent");
    if (percent) percent.textContent = Math.round(100 * ui.scanned / current.total) + "%";
    document.querySelectorAll("#scanned, #run-count").forEach(label => label.textContent = ui.scanned + " of " + current.total + " files");
  }, ui.phase === 2 ? 170 : 98);
}
