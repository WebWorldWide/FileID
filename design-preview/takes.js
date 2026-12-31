// Demo scene matches, times in seconds since midnight and editorial suggestions.
// Production supplies groups and evidence from the catalog.
const capturesForReview = [
  [20, "Mountain lake", 32760],
  [21, "Mountain lake", 32762, "The cabin stands out against the mist."],
  [36, "Mountain lake", 32765],
  [27, "Morning hills", 22440, "Sunlight picks out the edge of the hill."],
  [28, "Morning hills", 22443],
  [33, "Sunset", 65880, "The longer clip captures more of the sunset."],
  [37, "Sunset", 65970],
].map(([id, scene, time, reason]) => ({...collection[id], scene, time, reason}));

function groupCaptures(files) {
  const groups = [];
  for (const file of [...files].sort((a,b) => a.time - b.time)) {
    const [gap, span, limit] = file.kind === "Images" ? [4, 30, 60] : [900, 3600, 24];
    const group = groups.find(({items}) => {
      const first = items[0];
      return ["folder", "date", "kind", "scene"].every(key => first[key] === file[key]) &&
        items.length < limit && file.time - first.time <= span && file.time - items.at(-1).time <= gap;
    });
    if (group) group.items.push(file);
    else groups.push({items:[file], name:file.scene});
  }
  return groups.filter(group => group.items.length > 1)
    .sort((a,b) => b.items[0].date.localeCompare(a.items[0].date));
}

const autoGroups = groupCaptures(capturesForReview);
const decisions = [];
let activeGroup, pickingFiles = false;
const manual = new Set();
const picks = new Set();

function resetComparison(group) {
  pickingFiles = false;
  manual.clear();
  activeGroup = group;
  picks.clear();
}

function inLocation(file) {
  return ui.folder === "All locations" || ui.folder === file.folder;
}

function picker(files) {
  const kind = collection[manual.values().next().value]?.kind;
  return `<p>Choose 2 to 4 photos or 2 to 4 clips. You can compare one type at a time.</p>
    <div class="take-actions">
      <strong role="status">${manual.size} selected</strong>
      <button data-take="cancel">Cancel</button>
      <button class="primary" data-take="compare" ${manual.size < 2 ? "disabled" : ""}>Compare</button>
    </div>
    <div class="pick-grid">${files.map(file => {
      const selected = manual.has(file.id);
      const disabled = !selected && (manual.size >= 4 || (kind && kind !== file.kind));
      return `<button data-take="choose" data-id="${file.id}" aria-pressed="${selected}" ${disabled ? "disabled" : ""}>
        <span class="art">${artwork(file)}${selected ? svg("circle-check", 26) : ""}</span>
        <span>${file.name}</span></button>`;
    }).join("")}</div>`;
}

function takeCard(file) {
  const selected = picks.has(file.id);
  const time = file.time === undefined ? file.date : new Date(file.time * 1000).toISOString().slice(11,19);
  return `<article>
    <button class="art" data-file="${file.id}" aria-label="Enlarge ${file.name}">${artwork(file)}
      <span class="duration">${svg("search", 15)}Enlarge</span></button>
    <strong>${file.name}</strong>
    <small>${time}${file.duration ? " · " + file.duration + " clip" : ""}${ui.favorites.has(file.id) ? " · In Favorites" : ""}</small>
    <p>${file.reason ? "<b>Suggested</b> · " + file.reason : file.description}</p>
    <button data-take="pick" data-id="${file.id}" aria-pressed="${selected}" aria-label="Pick ${file.name}">
      ${selected ? svg("check") + "Selected" : "Pick this " + (file.duration ? "clip" : "photo")}</button>
  </article>`;
}

function bestTakes() {
  const files = collection.filter(file => file.source && inLocation(file));
  const available = ["Images","Videos"].some(kind => files.filter(file => file.kind === kind).length >= 2);
  const groups = autoGroups.filter(group => inLocation(group.items[0]));
  const queue = groups.filter(group => !decisions.some(entry => entry.group === group));
  if (activeGroup && !activeGroup.items.every(inLocation)) resetComparison();
  if (!activeGroup && !pickingFiles) resetComparison(queue[0]);
  const group = activeGroup;
  const last = decisions.findLast(entry => entry.group.items.every(inLocation));
  const header = `<header><h1 tabindex="-1">Best Takes</h1>
    ${available && !pickingFiles && !group?.manual ? '<button data-take="manual">Choose files</button>' : ""}</header>`;
  let body;
  if (pickingFiles) {
    body = picker(files);
  } else {
    body = '<p>Pick one or more favorites. All the originals stay in your library.</p>';
    if (last && !group?.manual) body += `<div class="result" role="status">${last.group.name} · ${last.skipped ? "Skipped" :
      last.savedCount ? last.savedCount + " added to Favorites" : "Already in Favorites"}
      <button data-take="undo">Undo</button></div>`;
    if (!group) {
      body += groups.length ? `<h2>All groups reviewed</h2><div class="options">
        <button data-page="Favorites">Open Favorites</button><button data-take="again">Review again</button></div>`
        : `<h2>No similar shots here</h2><p>Look in another location for photos or clips taken close together.</p>
          <button class="primary" data-take="all">Check all locations</button>`;
    } else {
      const first = group.items[0];
      const span = group.items.at(-1).time - first.time;
      const type = first.kind === "Images" ? "photos" : "clips";
      if (!group.manual) body += `<div class="options" role="group" aria-label="Groups to review">
        ${queue.map(item => `<button data-take="group" data-id="${autoGroups.indexOf(item)}" aria-pressed="${item === group}">${item.name} · ${item.items.length} ${item.items[0].duration ? "clips" : "photos"}</button>`).join("")}
        </div>`;
      body += `<p class="evidence">${group.manual ? "You chose these " + type + "." :
        `${first.folder} · ${first.date} · Similar ${type} taken within ${span} seconds.`}
        ${type === "clips" ? "This preview shows still frames." : ""}</p>
        <div class="take-grid">${group.items.map(takeCard).join("")}</div>
        <div class="take-actions ${picks.size ? "has-picks" : ""}">
          <strong role="status">${picks.size} selected</strong>
          ${group.manual ? '<button data-take="cancel">Cancel</button>' : '<button data-take="skip">Skip group</button>'}
          <button class="primary" data-take="save" ${picks.size ? "" : "disabled"}>${svg("heart")}Save to Favorites</button>
        </div>`;
    }
  }
  return `<section class="bench takes">${header}${body}</section>`;
}

function takeAction(control) {
  const action = control.dataset.take;
  const id = Number(control.dataset.id);
  const group = activeGroup;
  const toggle = action === "choose" || action === "pick";
  if (toggle) {
    const selection = action === "pick" ? picks : manual;
    if (selection.has(id)) selection.delete(id);
    else selection.add(id);
  } else if (action === "manual") {
    pickingFiles = true;
    manual.clear();
  } else if (action === "compare") {
    resetComparison({manual:true, name:"Your selection", items:Array.from(manual, index => collection[index])});
  } else if (action === "group") {
    resetComparison(autoGroups[id]);
  } else if (action === "undo") {
    const index = decisions.findLastIndex(entry => entry.group.items.every(inLocation));
    const [entry] = decisions.splice(index, 1);
    entry.added.forEach(fileId => ui.favorites.delete(fileId));
    resetComparison(entry.group);
    picks.clear();
    entry.picks.forEach(fileId => picks.add(fileId));
    announce("Decision undone");
  } else if (action === "save" || action === "skip") {
    const skipped = action === "skip";
    const added = skipped ? [] : [...picks].filter(fileId => !ui.favorites.has(fileId));
    added.forEach(fileId => ui.favorites.add(fileId));
    decisions.push({group, picks:[...picks], added, savedCount:added.length, skipped});
    resetComparison();
  } else {
    if (action === "again") {
      for (let i = decisions.length - 1; i >= 0; i--) {
        if (decisions[i].group.items.every(inLocation)) decisions.splice(i,1);
      }
    }
    if (action === "all") ui.folder = "All locations";
    resetComparison(action === "cancel" && pickingFiles ? group : undefined);
  }
  const scroll = document.querySelector(".takes").scrollTop;
  render(toggle ? `[data-take="${action}"][data-id="${id}"]` : "h1");
  if (toggle) {
    document.querySelector(".takes").scrollTop = scroll;
    document.activeElement.scrollIntoView({block:"nearest"});
  }
}
