const app = document.querySelector("#app");
const viewer = document.querySelector("#viewer");
const compact = matchMedia("(max-width: 760px)");
const requested = new URLSearchParams(location.search).get("platform");
const ui = {
  platform: Object.hasOwn(platformNames, requested) ? requested : "mac",
  page: "Library", query: "", kind: "All", folder: "All locations",
  sidebar: !compact.matches, view: "grid", zoom: 2, newest: true,
  favorites: new Set([0, 7, 11, 17]), glow: "Full", scan: false, phase: 1, scanned: collection.length, large: false, contrast: false,
  terminalPage: "Library", command: "--help", terminalFile: 0,
  preview: null, details: true, chat: "", keeper: 0,
};
const logo = '<img class="logo" src="../shared/docs/assets/readme/logo.png" alt="">';

// A stationary grain tile keeps the glass texture still while the light drifts behind it.
function frost() {
  const tile = document.querySelector("#frost");
  const ctx = tile.getContext("2d");
  if (!ctx) return;
  const grain = ctx.createImageData(tile.width, tile.height);
  for (let i = 0; i < grain.data.length; i += 4) {
    const x = (i / 4) % tile.width;
    const y = Math.floor(i / (4 * tile.width));
    const level = (52.9829189 * ((.06711056 * x + .00583715 * y) % 1)) % 1;
    grain.data.fill(level > .5 ? 255 : 0, i, i + 3);
    grain.data[i + 3] = Math.abs(level - .5) * 42;
  }
  ctx.putImageData(grain, 0, 0);
  document.querySelector("#lamp").style.setProperty("--dither", "url(" + tile.toDataURL() + ")");
}
frost();

const kinds = { All: "layout-grid", Images: "image", Videos: "video", Docs: "file-text", PDFs: "file", Audio: "music" };
const galleryPages = ["Library", "Favorites", "People", "Search & Moments"];
const isTerminal = () => ["tui", "cli"].includes(ui.platform);

function svg(name, size = 18) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" fill="none"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${glyphs[name]}</svg>`;
}

function button(action, label, symbol, size = 18) {
  return `<button data-do="${action}" class="square" title="${label}" aria-label="${label}">${svg(symbol, size)}</button>`;
}

function safe(string) {
  return String(string).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
}

function matches(file, query) {
  const text = [file.name, file.kind, file.folder, file.description, file.date, ...file.tags].join(" ").toLowerCase();
  return query.trim().toLowerCase().split(/\s+/).every(word => text.includes(word));
}

function visibleFiles() {
  const files = collection.filter(file =>
    (ui.folder === "All locations" || file.folder === ui.folder) &&
    (ui.page !== "Favorites" || ui.favorites.has(file.id)) &&
    (ui.page !== "People" || file.tags.includes("Portrait") && file.kind === "Images") &&
    (ui.kind === "All" || ui.kind === file.kind) && matches(file, ui.query));
  return files.sort((a, b) => (ui.newest ? -1 : 1) * (Number(a.date.slice(4)) - Number(b.date.slice(4))));
}

function review() {
  document.querySelector("#review").innerHTML = `
    <nav aria-label="Compare designs"><a href="index.html?platform=${ui.platform}">Current UI</a><span aria-current="page">Facelift</span></nav>
    <nav aria-label="Preview platform">${Object.entries(platformNames).map(([id, name]) =>
      `<button data-platform="${id}" aria-pressed="${id === ui.platform}">${name}</button>`).join("")}</nav>
    <span class="sample-note"><a href="production.html">Production plan</a><a href="research.html">Design notes ${svg("arrow-up", 13)}</a></span>`;
}

function sidebar() {
  const groups = { ...sections, Analyze: ["Deep Analyze", "Chat", "Best Takes"], Browse: ["Library", "Favorites", "People", "Search & Moments"] };
  return `<aside id="side" ${ui.sidebar ? "" : "hidden"}>
    <header class="identity">
      <button data-page="Library" class="wordmark">${logo}FileID</button>
      ${button("sidebar", "Hide sidebar", "panel-left")}
    </header>
    <nav aria-label="FileID pages">${Object.entries(groups).map(([group, pages]) =>
      `<section><h2>${group}</h2>${pages.map(page => `<button data-page="${page}" ${page === ui.page ? 'aria-current="page"' : ""}>
        ${mark(page)}${page}${page === "Favorites" ? '<small id="favorite-count">' + ui.favorites.size + '</small>' : ""}
      </button>`).join("")}</section>`).join("")}
    </nav>
    <div class="side-bottom">
      <div class="scan">${scanStatus()}</div>
      <div class="preferences"><button data-page="Settings" ${ui.page === "Settings" ? 'aria-current="page"' : ""}>${mark("Settings")}Settings</button>
      </div>
    </div>
  </aside>`;
}

function toolbar() {
  const scoped = galleryPages.includes(ui.page) || ["Best Takes", "Chat"].includes(ui.page);
  const placeholder = compact.matches ? "Search" : ui.page === "Search & Moments" ? "Search by scene, tag, or file name" : "Search your library";
  return `<header class="topbar">
    <div class="scope">${!ui.sidebar || compact.matches ? '<button data-do="sidebar" aria-label="Show sidebar" class="open-side">' + logo + svg("panel-left", 18) + "</button>" : ""}
      <label ${scoped ? "" : "hidden"}>${svg("folder-open", 18)}<span>${ui.folder}</span>${svg("chevron-down", 14)}
      <select aria-label="Library location" id="location">${["All locations", "Camera roll", "Field notes", "Downloads"].map(folder =>
        `<option ${folder === ui.folder ? "selected" : ""}>${folder}</option>`).join("")}</select></label>
    </div>
    <form role="search" id="find">${svg("search", 17)}
      <input type="text" inputmode="search" autocomplete="off" id="query" aria-label="Search your library" placeholder="${placeholder}" value="${safe(ui.query)}">
      <kbd ${ui.query ? "hidden" : ""}>${ui.platform === "mac" ? "⌘ K" : "Ctrl K"}</kbd>
      <button type="button" data-do="clear-query" aria-label="Clear search" ${ui.query ? "" : "hidden"}>${svg("x", 16)}</button>
    </form>
    <div class="top-actions"><button data-page="Chat" class="chat-button">${mark("Chat")}Chat</button>
    ${ui.platform === "mac" ? "" : '<span class="window-buttons" aria-hidden="true">−　□　×</span>'}</div>
  </header>`;
}

function gallery() {
  return `<div class="head">
    <div class="title"><h1 tabindex="-1">${ui.page}</h1><span id="count" role="status"></span></div>
    <div class="display">
      <label class="zoom" title="Thumbnail size" ${ui.view === "list" ? "hidden" : ""}>${svg("image", 14)}
        <input type="range" aria-label="Thumbnail size" min="1" max="4" value="${ui.zoom}" id="zoom">${svg("image", 19)}</label>
      <button class="square cycle-size" data-do="size" aria-label="Cycle thumbnail size" ${ui.view === "list" ? "hidden" : ""}>${svg("image")}</button>
      <div class="modes">${["grid", "list"].map(view => `<button data-view="${view}" aria-label="${view === "grid" ? "Grid" : "List"} view" aria-pressed="${ui.view === view}">${svg(view === "grid" ? "grid-2x2" : "list", 17)}</button>`).join("")}</div>
    </div>
  </div>
  ${ui.page === "Search & Moments" ? `<div class="moments options"><span>Try a scene</span>
    ${["Sunrise","Camping","Mountain","Lake"].map(term => `<button data-scene="${term}">${term}</button>`).join("")}</div>` : ""}
  <div class="tools">
    <div class="filters" role="group" aria-label="File types">${Object.entries(kinds).map(([kind, name]) =>
      `<button data-kind="${kind}" aria-pressed="${ui.kind === kind}">${kind === "All" ? "All files" : svg(name, 15) + kind}</button>`).join("")}</div>
    <button data-do="sort" aria-label="Reverse date order">${svg(ui.newest ? "arrow-down-wide-narrow" : "arrow-up-narrow-wide", 17)}<span>${ui.newest ? "Newest first" : "Oldest first"}</span></button>
  </div>
  <div id="scroller"><div id="files"></div></div>`;
}

function artwork(file) {
  if (file.source) return `<img src="${file.source}" alt="" draggable="false">`;
  if (file.kind === "Audio") return `<span class="audio-art">${svg("music", 32)}<strong>Field recording</strong></span>`;
  return `<span class="document-art"><span>${svg("file-text", 23)}<strong>${file.name.split(".")[0]}</strong>
    <small>${file.description.split(" — ")[1]}</small></span></span>`;
}

function favoriteButton(file) {
  const on = ui.favorites.has(file.id);
  const label = (on ? "Remove from favorites" : "Add to favorites") + " · " + file.name;
  return `<button class="favorite" data-favorite="${file.id}" aria-pressed="${on}" aria-label="${label}" title="${label}">${svg("heart", 17)}</button>`;
}

function card(file) {
  return `<article class="item">
    <button class="open" data-file="${file.id}" title="Preview ${file.name}">
      <span class="art">${artwork(file)}
        ${file.duration ? `<span class="duration">${svg(file.kind === "Videos" ? "play" : "music", 11)}${file.duration}</span>` : ""}
      </span>
      <span class="caption"><strong>${file.name}</strong><span class="keywords">${file.tags.join(" <b>·</b> ")}</span></span>
      <span class="date">${file.date}, 2026</span><span class="size">${file.size}</span>
    </button>${favoriteButton(file)}</article>`;
}

function renderFiles(reset = false) {
  const grid = document.querySelector("#files");
  if (!grid) return;
  const files = visibleFiles();
  document.querySelector("#count").textContent = files.length + (files.length === 1 ? " file" : " files");
  grid.className = ui.view;
  grid.dataset.zoom = ui.zoom;
  grid.innerHTML = files.length ? files.map(card).join("") :
    `<section class="empty">${svg("file-search", 38)}<h2>${ui.page === "Favorites" && !ui.favorites.size ? "No favorites yet" : "No files found"}</h2>
      ${ui.page === "Favorites" && !ui.favorites.size ? "<p>Open a file and select the heart to find it here.</p>" : ""}
      <button class="primary" data-do="reset">Show all files</button></section>`;
  if (reset) grid.parentElement.scrollTop = 0;
}

function render(focus) {
  const oldScroll = document.querySelector("#scroller")?.scrollTop || 0;
  const oldNav = document.querySelector("#side nav")?.scrollTop || 0;
  document.body.dataset.glow = ui.glow;
  document.body.classList.toggle("scanning", ui.scan);
  document.body.dataset.platform = ui.platform;
  document.body.classList.toggle("larger", ui.large);
  document.body.classList.toggle("contrast", ui.contrast);
  app.className = ui.sidebar ? "expanded" : "";
  review();
  document.querySelector("#review").inert = !isTerminal() && compact.matches && ui.sidebar;
  if (isTerminal()) {
    app.innerHTML = terminalView();
  } else {
    app.innerHTML = `${sidebar()}${compact.matches && ui.sidebar ? '<button data-do="sidebar" class="shade" aria-label="Close navigation"></button>' : ""}
      <main ${compact.matches && ui.sidebar ? "inert" : ""}>${toolbar()}<div class="content">${galleryPages.includes(ui.page) ? gallery() : workbench()}</div></main>`;
    renderFiles();
    document.querySelector("#side nav").scrollTop = oldNav;
    const scroller = document.querySelector("#scroller");
    if (scroller && focus !== "h1") scroller.scrollTop = oldScroll;
  }
  document.title = "FileID · " + (isTerminal() ? platformNames[ui.platform] : ui.page);
  if (focus) document.querySelector(focus)?.focus({ preventScroll: true });
}

function navigate(page, query = "") {
  ui.page = page;
  ui.kind = "All";
  ui.query = query;
  if (compact.matches) ui.sidebar = false;
  render(page === "Search & Moments" ? "#query" : "h1");
}

function previewFile(id, ids) {
  if (!viewer.open) {
    ui.preview = { ids, first: id };
    viewer.showModal();
  }
  const file = collection[id];
  ui.preview.id = id;
  const list = ui.preview.ids;
  const position = list.indexOf(id);
  const focused = viewer.querySelector(":focus")?.dataset.do;
  viewer.innerHTML = `<header><strong>${file.name}</strong><span>${position + 1} / ${list.length}</span>
    ${favoriteButton(file)}${button("info", "Toggle file details", "info")}${button("close", "Close preview", "x")}</header>
    <div class="stage">
      <div class="large">${artwork(file)}
        ${list.length > 1 ? button("prev", "Previous file", "chevron-left", 22) + button("next", "Next file", "chevron-right", 22) : ""}
      </div>
      ${ui.details ? `<section class="details"><h2>File details</h2><p>${file.description}</p>
        ${file.duration ? '<p>Sample preview · ' + file.duration + '</p>' : ""}
        <div class="tags">${file.tags.map(tag => `<button data-tag="${tag}">${tag}</button>`).join("")}</div>
        <dl>${[["Location", file.folder], ["Date", file.date + ", 2026"], ["Size", file.size]].map(([label, value]) =>
          `<div><dt>${label}</dt><dd>${value}</dd></div>`).join("")}</dl></section>` : ""}
    </div>
    <div class="strip">${list.map(index =>
      `<button data-file="${index}" aria-label="Preview ${collection[index].name}" aria-pressed="${index === id}">${artwork(collection[index])}</button>`).join("")}</div>`;
  viewer.querySelector('[aria-pressed="true"][data-file]').scrollIntoView({ block: "nearest", inline: "center" });
  viewer.querySelector(`[data-do="${focused || "close"}"]`)?.focus({ preventScroll: true });
}

function step(amount) {
  const { ids, id } = ui.preview;
  previewFile(ids[(ids.indexOf(id) + amount + ids.length) % ids.length]);
}

function closeViewer() {
  const { first, id } = ui.preview;
  viewer.close();
  ui.preview = null;
  if (ui.page === "Best Takes") {
    const takes = app.querySelector(".takes");
    const scroll = takes.scrollTop;
    takes.outerHTML = bestTakes();
    app.querySelector(".takes").scrollTop = scroll;
  }
  const item = app.querySelector(`[data-file="${id}"]`) || app.querySelector(`[data-file="${first}"]`);
  (item || app.querySelector("h1"))?.focus({ preventScroll: true });
  item?.scrollIntoView({ block: "nearest" });
}

function workbench() {
  if (ui.page === "Best Takes") return bestTakes();
  const choices = (ids) => `<div class="examples">${ids.map(id => card(collection[id])).join("")}</div>`;
  const pages = {
    "Deep Analyze": analysisPage,
    Chat: () => {
      const requestedKind = /\b(video|clip|movie)s?\b/i.test(ui.chat) ? "Videos" : /\b(photo|picture|image)s?\b/i.test(ui.chat) ? "Images" : null;
      const words = ui.chat.toLowerCase().match(/[a-z]{3,}/g)?.filter(word => !["find","show","the","with","files","photos","pictures","images","picture","image","photo","videos","clips","movies","video","clip","movie","which","have","some","from","are"].includes(word)) || [];
      const hits = collection.filter(file => (ui.folder === "All locations" || file.folder === ui.folder) &&
        (!requestedKind || file.kind === requestedKind) && (words.some(word => matches(file, word)) || requestedKind && !words.length)).map(file => file.id);
      return `<p>What do you remember about the file? Try a place, color or object.</p><form id="chat"><input aria-label="Message" value="${safe(ui.chat)}" placeholder="Show me mountain photos" required><button class="primary">Send</button></form>
        <div class="options">${["Lake", "Sunset", "Forest"].map(term => `<button data-prompt="${term}">${term}</button>`).join("")}</div>
        ${ui.chat ? `<p>${hits.length ? hits.length === 1 ? "1 match" : hits.length + " matches" : "No matches here. Try another word or location."}</p>${choices(hits)}` : ""}`;
    },
    Duplicates: () => `<p>These files match. Choose the copy to keep. Both files stay in this preview.</p>
      <div class="duplicate-grid">${[0, 35].map(id => `<div>${card(collection[id])}
        <p>${collection[id].folder} · ${collection[id].size}</p>
        <div class="options"><button data-keep="${id}" aria-pressed="${ui.keeper === id}" aria-label="Keep ${collection[id].name}">
        ${ui.keeper === id ? svg("check") + "Keeping this copy" : "Keep this copy"}</button></div></div>`).join("")}</div>`,
    "Organize Folders": () => `<p>See how your library would look grouped by file type. Choose a group to see its files.</p>${Object.keys(kinds).slice(1).map(kind =>
      `<button class="description" data-group="${kind}">${svg(kinds[kind])}${kind}<small>${collection.filter(file => file.kind === kind).length} files</small>${svg("chevron-right")}</button>`).join("")}`,
    "File Tools": () => `<p>Open a sample file to check its size, location and details.</p>${choices([0, 2, 12, 22])}`,
    Settings: () => `<h2>Lava lamp</h2><p>Adjust the movement and brightness of the glow. Off gives you a plain black background.</p>
      <div class="options">${["Full","Calm","Off"].map(mode => `<button data-glow="${mode}" aria-pressed="${mode === ui.glow}">${mode}</button>`).join("")}</div>
      <h2>Reading</h2>
      <div class="options">${[["large", "Larger text"], ["contrast", "Higher contrast"]].map(([key,label]) =>
        `<button data-reading="${key}" aria-pressed="${ui[key]}">${ui[key] ? svg("check") : ""}${label}</button>`).join("")}</div>
      <h2>Keyboard shortcuts</h2><p>⌘ / Ctrl K to search · Space to preview a focused file · Arrow keys to browse · Esc to close</p>`,
  };
  return `<section class="bench"><h1 tabindex="-1">${ui.page}</h1>${pages[ui.page]()}</section>`;
}

function terminalView() {
  const tui = ui.platform === "tui";
  const labels = Object.keys(tui ? terminalGoldens : cliExamples);
  const selected = tui ? ui.terminalPage : ui.command;
  const file = collection[ui.terminalFile];
  return `<section class="console"><h1>${tui ? "fileid-tui" : "fileid"}</h1><nav>${labels.map((label, i) =>
    `<button data-screen="${label}" aria-pressed="${label === selected}">${tui ? (i+1)+" " : "fileid "}${label}</button>`).join("")}</nav>
    ${tui && selected === "Library" ? `<div class="term-files"><div>${collection.slice(0, 12).map(item =>
      `<button data-terminal-file="${item.id}" aria-pressed="${file === item}">${item.name}<span>${item.size}</span></button>`).join("")}</div>
      <article>${file.name}<p>${file.description}</p>${file.tags.join(" · ")}</article></div>` :
      `<pre tabindex="0">${safe(tui ? terminalGoldens[selected] : "$ fileid " + selected + "\n\n" + cliExamples[selected])}</pre>`}</section>`;
}

let noticeTimer;
function announce(message) {
  const notice = document.querySelector("#notice");
  notice.textContent = message;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => notice.textContent = "", 2400);
}

function favorite(id) {
  const file = collection[id];
  if (ui.favorites.has(id)) {
    ui.favorites.delete(id);
    // A later heart action belongs to the user, outside the undo for a previous comparison.
    decisions.forEach(entry => { entry.added = entry.added.filter(index => index !== id); });
  }
  else ui.favorites.add(id);
  const focus = document.activeElement?.dataset.favorite;
  if (ui.page === "Favorites") renderFiles();
  document.querySelectorAll(`[data-favorite="${id}"]`).forEach(el => el.outerHTML = favoriteButton(file));
  if (ui.favorites.has(id)) {
    (viewer.open ? viewer : app).querySelector(`[data-favorite="${id}"]`)?.classList.add("just-saved");
  }
  document.querySelector("#favorite-count").textContent = ui.favorites.size;
  if (focus) {
    const current = viewer.open ? viewer : app;
    const target = current.querySelector(`[data-favorite="${id}"]`) || current.querySelector("[data-favorite], [data-do=reset]");
    target?.focus({ preventScroll: true });
  }
}

function setGlow(mode) {
  ui.glow = mode;
  document.body.dataset.glow = mode;
  render(`button[data-glow="${mode}"]`);
  announce("Lava lamp · " + mode);
}

function updateQuery(value) {
  ui.query = value;
  if (!galleryPages.includes(ui.page)) {
    navigate("Library", value);
    document.querySelector("#query").focus();
    return;
  }
  document.querySelector("#find kbd").hidden = Boolean(value);
  document.querySelector('[data-do="clear-query"]').hidden = !value;
  renderFiles(true);
}

const commands = {
  sidebar: () => {
    ui.sidebar = !ui.sidebar;
    render(ui.sidebar ? "#side [data-do=sidebar]" : ".topbar [data-do=sidebar]");
  },
  rescan: scan,
  deep: () => scan(true),
  size: () => {
    ui.zoom = ui.zoom % 4 + 1;
    document.querySelector("#zoom").value = ui.zoom;
    document.querySelector("#files").dataset.zoom = ui.zoom;
    announce("Thumbnail size · " + ui.zoom + " of 4");
  },
  sort: () => {
    ui.newest = !ui.newest;
    render('[data-do="sort"]');
    document.querySelector("#scroller").scrollTop = 0;
  },
  reset: () => { resetComparison(); ui.folder = "All locations"; navigate("Library"); },
  "clear-query": () => {
    const input = document.querySelector("#query");
    input.value = "";
    updateQuery("");
    input.focus();
  },
  prev: () => step(-1),
  next: () => step(1),
  info: () => { ui.details = !ui.details; previewFile(ui.preview.id); },
  close: closeViewer,
};

document.addEventListener("error", event => {
  const image = event.target;
  if (!image.matches?.("img:not(.logo)")) return;
  const fallback = document.createElement("span");
  fallback.className = "missing";
  fallback.textContent = "Preview unavailable";
  image.replaceWith(fallback);
}, true);

document.addEventListener("click", event => {
  if (event.target === viewer) {
    const box = viewer.getBoundingClientRect();
    if (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom) closeViewer();
    return;
  }
  const control = event.target.closest("button");
  if (!control) return;
  const data = control.dataset;
  if (data.take) return takeAction(control);
  if (data.reading) {
    ui[data.reading] = !ui[data.reading];
    render(`[data-reading="${data.reading}"]`);
    document.activeElement.scrollIntoView({block:"nearest"});
  }
  if (data.scene) {
    document.querySelector("#query").value = data.scene;
    updateQuery(data.scene);
  }
  if (data.prompt) {
    ui.chat = data.prompt;
    render("#chat input");
  }
  if (data.do) commands[data.do]();
  if (data.platform) {
    if (compact.matches) ui.sidebar = false;
    ui.platform = data.platform;
    const url = new URL(location.href);
    url.searchParams.set("platform", ui.platform);
    history.replaceState(null, "", url);
    render(`[data-platform="${ui.platform}"]`);
  }
  if (data.page) navigate(data.page);
  if (data.kind) {
    ui.kind = data.kind;
    document.querySelectorAll("[data-kind]").forEach(el => el.setAttribute("aria-pressed", el === control));
    renderFiles(true);
  }
  if (data.view) {
    const screen = document.querySelector("#scroller");
    const first = [...screen.querySelectorAll(".open")].find(el => el.getBoundingClientRect().bottom > screen.getBoundingClientRect().top);
    ui.view = data.view;
    render(`[data-view="${ui.view}"]`);
    if (first) app.querySelector(`[data-file="${first.dataset.file}"]`).scrollIntoView({block: "start"});
  }
  if (data.favorite) favorite(Number(data.favorite));
  if (data.file) {
    const ids = Array.from(app.querySelectorAll("[data-file]"), el => Number(el.dataset.file));
    previewFile(Number(data.file), ids);
  }
  if (data.tag) {
    closeViewer();
    resetComparison();
    ui.folder = "All locations";
    navigate("Library", data.tag);
  }
  if (data.glow) setGlow(data.glow);
  if (data.keep) {
    ui.keeper = Number(data.keep);
    render(`[data-keep="${ui.keeper}"]`);
    document.activeElement.scrollIntoView({block:"nearest"});
  }
  if (data.group) {
    resetComparison();
    ui.folder = "All locations";
    navigate("Library");
    document.querySelector(`[data-kind="${data.group}"]`).click();
  }
  if (data.screen) {
    if (ui.platform === "tui") ui.terminalPage = data.screen;
    else ui.command = data.screen;
    render(`[data-screen="${data.screen}"]`);
  }
  if (data.terminalFile) {
    ui.terminalFile = Number(data.terminalFile);
    render(`[data-terminal-file="${ui.terminalFile}"]`);
  }
});

app.addEventListener("input", ({target}) => {
  if (target.id === "query") updateQuery(target.value);
  if (target.id === "zoom") {
    ui.zoom = Number(target.value);
    document.querySelector("#files").dataset.zoom = ui.zoom;
  }
});
app.addEventListener("change", ({target}) => {
  if (target.id !== "location") return;
  ui.folder = target.value;
  resetComparison();
  navigate(["Best Takes", "Chat", "Favorites", "People", "Search & Moments"].includes(ui.page) ? ui.page : "Library");
});
app.addEventListener("submit", event => {
  event.preventDefault();
  if (event.target.id === "chat") {
    ui.chat = event.target.querySelector("input").value.trim();
    render("#chat input");
  } else {
    app.querySelector("[data-file]")?.focus();
  }
});
viewer.addEventListener("cancel", event => {
  event.preventDefault();
  closeViewer();
});
document.addEventListener("keydown", event => {
  if (viewer.open) {
    if (event.key === "ArrowRight") step(1);
    if (event.key === "ArrowLeft") step(-1);
    return;
  }
  if (event.ctrlKey || event.metaKey) {
    if (!isTerminal() && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (compact.matches && ui.sidebar) commands.sidebar();
      document.querySelector("#query").select();
    }
    return;
  }
  if (event.key === "Escape" && !isTerminal()) {
    if (compact.matches && ui.sidebar) commands.sidebar();
    else if (ui.page === "Best Takes" && (pickingFiles || activeGroup?.manual)) app.querySelector('[data-take="cancel"]').click();
    else if (ui.query) commands["clear-query"]();
  }
  if (ui.platform === "tui" && /^[1-6]$/.test(event.key)) {
    document.querySelectorAll("[data-screen]")[Number(event.key) - 1]?.click();
  }
  if (event.target.matches(".open") && ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) {
    event.preventDefault();
    const files = Array.from(app.querySelectorAll(".open"));
    const columns = getComputedStyle(event.target.closest(".item").parentElement).gridTemplateColumns.split(" ").length;
    const delta = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns }[event.key];
    files[files.indexOf(event.target) + delta]?.focus();
  }
});
compact.addEventListener("change", () => {
  ui.sidebar = !compact.matches;
  render();
});
render();
