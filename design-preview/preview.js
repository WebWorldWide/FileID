const root = document.querySelector("#preview");
const initialPlatform = new URLSearchParams(location.search).get("platform");
const narrowPreview = matchMedia("(max-width: 720px)");
const imageRoot = "../shared/docs/assets/readme/";
const state = {
  platform: Object.hasOwn(platformNames, initialPlatform) ? initialPlatform : "mac",
  page: "Library",
  section: "Browse",
  sectionPages: { Browse: "Library", Analyze: "Describe Files", Act: "Duplicates" },
  filter: "All",
  query: "",
  view: "grid",
  sortNewest: true,
  selected: null,
  capture: false,
  sidebar: !narrowPreview.matches,
  subset: "all",
  terminalPage: "Library",
  cli: "--help",
  chatQuery: "",
  workMessage: "",
};
const desktop = () => ["mac", "windows", "linux"].includes(state.platform);
const resultFiles = () => {
  const query = state.query.toLowerCase().trim();
  const files = samples.filter(file =>
    (state.filter === "All" || file.kind === state.filter) &&
    (!query || [file.name, file.kind, file.text, ...file.tags].some(value => value.toLowerCase().includes(query))),
  );
  return state.sortNewest ? files : files.reverse();
};

function escapeText(value) {
  const symbols = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
  return String(value).replace(/[&<>"']/g, char => symbols[char]);
}

function icon(symbol) {
  return `<span class="icon" aria-hidden="true">${symbol}</span>`;
}

function chips(tags) {
  return tags.map(tag => `<span class="chip">${escapeText(tag)}</span>`).join("");
}

function kindLabel(kind) {
  return { Images: "Image", Videos: "Video", Docs: "Document", PDFs: "PDF", Audio: "Audio" }[kind];
}

function thumbnail(file) {
  if (!file.xy) {
    return `<div class="thumbnail document" data-kind="${file.kind}">
      <span class="paper"><strong>${escapeText(file.name.replace(/\.[^.]+$/, ""))}</strong>
      <span>${escapeText(file.text)}</span></span>
      <span class="kind-label">${kindLabel(file.kind)}</span>
    </div>`;
  }
  const [x, y] = file.xy;
  return `<div class="thumbnail photograph" style="--photo-x:${-x / 183 * 100}%;--photo-y:${-y / 116 * 100}%">
    <img src="${imageRoot}hero.jpg" alt="" draggable="false">
    <span class="kind-label">${kindLabel(file.kind)}</span>
    ${file.kind === "Videos" ? '<span class="video-mark" aria-hidden="true">▶</span>' : ""}
  </div>`;
}

function reviewBar() {
  return `<header class="review-bar">
    <div class="review-brand"><img src="${imageRoot}logo.png" width="24" height="24" alt=""> <strong>FileID</strong><span>Design review</span></div>
    <nav class="versions" aria-label="Design version">
      <a href="index.html?platform=${state.platform}" aria-current="page">Current UI</a>
      <a href="facelift.html?platform=${state.platform}">Facelift</a>
    </nav>
    <nav class="platforms" aria-label="Preview platform">
      ${Object.entries(platformNames).map(([id, name]) => `<button data-platform="${id}" aria-pressed="${state.platform === id}">${name}</button>`).join("")}
    </nav>
  </header>`;
}

function filePicker() {
  return `<label class="scope"><span>FileID</span><select id="subset" aria-label="Library location">
    <option value="all">All locations</option><option value="demo" ${state.subset === "demo" ? "selected" : ""}>Demo library</option>
  </select></label>`;
}

function desktopChrome() {
  return `<header class="window-chrome">
    ${state.platform === "mac" ? '<div class="traffic" aria-hidden="true"><i></i><i></i><i></i></div>' : ""}
    <button class="chrome-button toggle-sidebar" data-action="sidebar" title="Toggle sidebar" aria-label="Toggle sidebar" aria-expanded="${state.sidebar}">${icon("◫")}</button>
    ${filePicker()}
    <form class="global-search" id="global-form" role="search">
      ${icon("⌕")}<input id="global-query" aria-label="Search or ask" type="search" placeholder="${narrowPreview.matches ? "Search" : "Search or ask"}" autocomplete="off">
      <kbd>${state.platform === "mac" ? "⌘K" : "Ctrl K"}</kbd>
    </form>
    <div class="chrome-actions">
      <span class="activity"><span></span> Idle</span>
      <button class="chrome-button" data-page="Chat" title="Chat" aria-label="Chat">${icon(icons.Chat)}</button>
      <button class="chrome-button" data-page="Settings" title="Settings" aria-label="Settings">${icon(icons.Settings)}</button>
      ${state.platform === "mac" ? "" : '<span class="native-buttons" aria-hidden="true">−　□　×</span>'}
    </div>
  </header>`;
}

function desktopSidebar() {
  const pages = sections[state.section];
  return `<aside class="sidebar" ${state.sidebar ? "" : "hidden"}>
    <nav aria-label="FileID navigation">
      <div class="areas" aria-label="Sections">
        ${Object.keys(sections).map(section => `<button data-section="${section}" aria-pressed="${section === state.section}">${section}</button>`).join("")}
      </div>
      <div class="nav-pages">
        ${pages.map(page => `<button data-page="${page}" ${page === state.page ? 'aria-current="page"' : ""}>
          ${icon(icons[page])}<span>${page}</span>${page === "Library" ? `<small>${samples.length}</small>` : ""}
        </button>`).join("")}
      </div>
    </nav>
    <div class="scan-card">
      <div class="scan-title"><strong>Scan complete</strong><span>100%</span></div>
      <div class="scan-progress" aria-hidden="true"></div>
      <div class="scan-stages" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
      <p>4 of 4 steps finished</p><p class="muted">${samples.length} files ready to browse</p>
      <button class="scan-link" data-page="Describe Files">Optional: describe your files →</button>
      <button class="rescan" data-action="rescan">${icon("↻")} Rescan</button>
      <div id="scan-note" class="muted" aria-live="polite"></div>
    </div>
  </aside>`;
}

function currentDesktop() {
  const capture = captures[state.page];
  return `<main class="desktop-shell platform-${state.platform} ${state.sidebar ? "" : "sidebar-hidden"}">
    ${desktopChrome()}
    <div class="work-area">
      ${desktopSidebar()}
      <section class="workspace" aria-labelledby="page-title">
        <header class="current-heading">
          <span class="page-path">${state.section} / ${state.page}</span>
          <div class="heading-line">
            <h1 id="page-title">${state.page}</h1>
            ${state.page === "Library" ? `<span class="heading-count">${samples.length} files</span>` : ""}
            ${capture && state.platform === "mac" ? `<button class="capture-toggle" data-action="capture" aria-pressed="${state.capture}">${state.capture ? "Interactive view" : "App capture"}</button>` : ""}
          </div>
        </header>
        ${state.capture && capture ? captureView(capture) : workspaceBody()}
      </section>
    </div>
  </main>`;
}

function captureView(name) {
  return `<figure class="capture"><img src="${imageRoot}${name}.jpg" alt="Native macOS FileID capture for ${state.page}"><figcaption>FileID macOS app · demo library</figcaption></figure>`;
}

function libraryToolbar() {
  return `<div class="library-tools">
    <label class="filter-field">${icon("⌕")}<input id="filter-query" type="text" inputmode="search" placeholder="Filter files" aria-label="Filter files" value="${escapeText(state.query)}" autocomplete="off"></label>
    <div class="kind-filters" aria-label="File type">
      ${["All", "Images", "Videos", "Docs", "PDFs", "Audio"].map(kind =>
        `<button data-filter="${kind}" aria-pressed="${state.filter === kind}">${kind}</button>`).join("")}
    </div>
    <span id="result-count" class="muted" aria-live="polite"></span>
    <div class="view-tools">
      <button data-action="sort" title="Reverse date order">↕ Date taken ${state.sortNewest ? "↓" : "↑"}</button>
      <button data-view="grid" aria-pressed="${state.view === "grid"}" title="Grid view" aria-label="Grid view">▦</button>
      <button data-view="list" aria-pressed="${state.view === "list"}" title="List view" aria-label="List view">☷</button>
    </div>
  </div>`;
}

function fileGrid(files) {
  if (!files.length) {
    return `<div class="empty-result"><h2>No matching files</h2><p>Clear the search or choose another file type.</p><button data-action="clear">Clear filters</button></div>`;
  }
  return `<div class="library-files library-${state.view}">${files.map(file => `<button class="file" data-file="${samples.indexOf(file)}"
    aria-label="${escapeText(file.name)}" aria-pressed="${state.selected === file}">
    ${thumbnail(file)}
    <span class="file-main"><span class="file-name">${escapeText(file.name)}</span>
    <span class="file-tags">${chips(file.tags)}</span></span>
    <span class="file-meta"><span>${file.size}</span><span>${file.date}</span></span>
  </button>`).join("")}</div>`;
}

function inspector() {
  const file = state.selected;
  if (!file) return "";
  return `<aside class="inspector" aria-label="File details">
    <header><span>File details</span><button data-action="close-file" aria-label="Close file details">×</button></header>
    ${thumbnail(file)}
    <h2>${escapeText(file.name)}</h2>
    <p>${escapeText(file.text)}</p>
    <div class="file-tags">${chips(file.tags)}</div>
    <dl><div><dt>Kind</dt><dd>${kindLabel(file.kind)}</dd></div><div><dt>Size</dt><dd>${file.size}</dd></div><div><dt>Date</dt><dd>${file.date}</dd></div></dl>
  </aside>`;
}

function workspaceBody() {
  if (state.page === "Library") {
    return `${libraryToolbar()}<div class="library-body ${state.selected ? "has-inspector" : ""}">
      <div id="results" class="results" aria-label="Library files"></div>${inspector()}</div>`;
  }
  return workbench();
}

function workbench() {
  const page = state.page;
  const work = (title, text, action, label) => `<article class="work-card"><h2>${title}</h2><p>${text}</p>
    ${action ? `<button data-action="${action}">${label}</button>` : ""}</article>`;
  const content = {
    People: () => {
      const people = [["Abraham Lincoln", "8 photos"], ["Frederick Douglass", "6 photos"], ["Mark Twain", "5 photos"]];
      return `<div class="work-grid">${people.map(([name, count]) => work(name, count, "people", "Find photos")).join("")}</div>`;
    },
    "Search & Moments": () => `<form class="work-form" id="moment-form" role="search"><label for="moment-query">Find a file or a moment</label><input id="moment-query" placeholder="Try “snow”"><button>Search library</button></form>`,
    "Describe Files": () => work("Generate descriptions", "Descriptions make photos and videos easier to find by what’s inside them.", "describe", "Preview descriptions"),
    Chat: () => `<form class="work-form" id="chat-form"><label for="chat-query">Ask your library</label>
      <input id="chat-query" placeholder="Try “Which files show snow?”" value="${escapeText(state.chatQuery)}" required><button>Ask</button></form>
      ${state.chatQuery ? '<article class="work-card"><h2>Snow in the demo library</h2><p>There are 4 files with snow, a ski lift, or a mountain in their tags.</p><button data-action="snow">See files</button></article>' : ""}`,
    "Best Takes": () => work("Review similar shots", "Compare several near-identical takes before choosing a keeper.", "takes", "Preview takes"),
    Duplicates: () => work("Exact copies", "Review the keepers before clearing space. The demo has two example duplicate groups.", "duplicates", "Review groups"),
    "Organize Folders": () => work("Proposed folder layout", "Preview destinations before moving anything in the library.", "organize", "Preview plan"),
    "File Tools": () => work("Convert or export", "Start with a photo, video, or document from the library.", "library", "Choose a file"),
    Settings: () => `<div class="work-grid">${work("Privacy", "FileID works on this computer. Model downloads start only when you ask.")}${work("Models", "Tagging, semantic search, descriptions, and chat use local models.")}${work("Library", "Use a sample catalog to review the interface.", "library", "Open Library")}</div>`,
  };
  return `<div class="workbench">${content[page]()}<p class="work-message" aria-live="polite">${escapeText(state.workMessage)}</p></div>`;
}

function terminal() {
  return `<main class="terminal-shell">
    <header class="terminal-title"><span>${state.platform === "cli" ? "fileid" : "fileid-tui"}</span><span>${state.platform === "cli" ? "Command samples" : "80 × 24 · repository fixture"}</span></header>
    ${state.platform === "tui" ? `<nav class="terminal-pages" aria-label="Terminal screens">${Object.keys(terminalGoldens).map((page, index) =>
        `<button data-terminal="${page}" aria-pressed="${state.terminalPage === page}"><kbd>${index + 1}</kbd> ${page}</button>`).join("")}</nav>
      <pre class="terminal-screen" tabindex="0" aria-label="${state.terminalPage} terminal screen">${escapeText(terminalGoldens[state.terminalPage])}</pre>
      <p class="terminal-note">${terminalHelp[state.terminalPage]}</p>` :
      `<div class="terminal-pages" aria-label="Example commands">${Object.keys(cliExamples).map(command =>
        `<button data-command="${command}" aria-pressed="${state.cli === command}">fileid ${command}</button>`).join("")}</div>
        <pre class="terminal-screen" tabindex="0">$ fileid ${state.cli}\n\n${escapeText(cliExamples[state.cli])}</pre>
        <p class="terminal-note">Example output from a demo catalog.</p>`}
  </main>`;
}

function footer() {
  const description = {
    mac: "macOS source-based preview with native captures",
    windows: "Windows source-based browser reconstruction",
    linux: "Linux source-based browser reconstruction",
    tui: "Cross-platform terminal UI",
    cli: "Cross-platform command line",
  };
  return `<footer class="review-footer"><span>${description[state.platform]}</span>
    <a href="HANDOFF.md">Engineering handoff ↗</a></footer>`;
}

function refreshFiles() {
  const results = document.querySelector("#results");
  if (!results) return;
  const files = resultFiles();
  results.innerHTML = fileGrid(files);
  document.querySelector("#result-count").textContent = `${files.length} ${files.length === 1 ? "file" : "files"}`;
}

function render(focusSelector) {
  const workspace = document.querySelector(".workspace");
  const scroll = workspace?.scrollTop ?? 0;
  root.innerHTML = reviewBar() + (desktop() ? currentDesktop() : terminal()) + footer();
  refreshFiles();
  const nextWorkspace = document.querySelector(".workspace");
  if (nextWorkspace && focusSelector !== "#page-title") nextWorkspace.scrollTop = scroll;
  if (focusSelector) {
    const focus = document.querySelector(focusSelector);
    if (focus?.id === "page-title") focus.tabIndex = -1;
    focus?.focus({ preventScroll: focusSelector !== "#page-title" });
  }
}

function showPage(page) {
  const section = Object.keys(sections).find(name => sections[name].includes(page));
  if (section) {
    state.section = section;
    state.sectionPages[section] = page;
  }
  state.page = page;
  state.capture = false;
  state.workMessage = "";
  if (narrowPreview.matches) state.sidebar = false;
  render("#page-title");
}

function showLibrary(query) {
  state.query = query;
  state.filter = "All";
  state.selected = null;
  state.subset = "all";
  showPage("Library");
}

function action(name) {
  const messages = {
    people: "Face grouping is demonstrated in the native macOS People capture.",
    describe: "Example description: Snowy mountains and pine trees seen from a ski lift.",
    takes: "IMG_4184.JPG and IMG_4191.JPG are available for a sample comparison.",
    duplicates: "Group 1: Cocoa cake photos · Group 2: Ski lift video copies.",
    organize: "Proposed moves: 12 images to Photos, 3 PDFs to Documents, and 1 video to Video.",
  };
  if (Object.hasOwn(messages, name)) {
    state.workMessage = messages[name];
    const message = document.querySelector(".work-message");
    if (message) message.textContent = state.workMessage;
    return;
  }
  switch (name) {
    case "rescan": {
      const note = document.querySelector("#scan-note");
      if (note) note.textContent = "Sample library scan complete.";
      return;
    }
    case "sidebar":
      state.sidebar = !state.sidebar;
      render('[data-action="sidebar"]');
      return;
    case "capture":
      state.capture = !state.capture;
      render('[data-action="capture"]');
      return;
    case "sort":
      state.sortNewest = !state.sortNewest;
      render('[data-action="sort"]');
      return;
    case "clear":
      state.query = "";
      state.filter = "All";
      state.subset = "all";
      render("#filter-query");
      return;
    case "close-file": {
      const previous = samples.indexOf(state.selected);
      state.selected = null;
      render(`[data-file="${previous}"]`);
      return;
    }
    case "snow":
      showLibrary("snow");
      return;
    case "library":
      showLibrary("");
  }
}

root.addEventListener("click", event => {
  const button = event.target.closest("button");
  if (!button) return;
  const { platform, section, page, filter, view, file, terminal: screen, command, action: commandAction } = button.dataset;
  if (platform) {
    state.platform = platform;
    state.capture = false;
    state.sidebar = !narrowPreview.matches;
    const next = new URL(location.href);
    next.searchParams.set("platform", platform);
    try { history.replaceState(null, "", next); } catch {}
    render(`[data-platform="${platform}"]`);
  } else if (section) {
    showPage(state.sectionPages[section]);
  } else if (page) {
    showPage(page);
  } else if (filter) {
    state.filter = filter;
    state.selected = null;
    render(`[data-filter="${filter}"]`);
  } else if (view) {
    state.view = view;
    render(`[data-view="${view}"]`);
  } else if (file !== undefined) {
    state.selected = samples[Number(file)];
    render(state.platform === "tui" ? `[data-file="${file}"]` : '[data-action="close-file"]');
    if (narrowPreview.matches && desktop()) document.querySelector(".inspector")?.scrollIntoView({ block: "nearest" });
  } else if (screen) {
    state.terminalPage = screen;
    render(`[data-terminal="${screen}"]`);
  } else if (command) {
    state.cli = command;
    render(`[data-command="${command}"]`);
  } else if (commandAction) {
    action(commandAction);
  }
});

root.addEventListener("input", event => {
  if (event.target.id === "filter-query") {
    state.query = event.target.value;
    if (state.selected && !resultFiles().includes(state.selected)) {
      const caret = event.target.selectionStart;
      state.selected = null;
      render("#filter-query");
      if (caret !== null) document.querySelector("#filter-query").setSelectionRange(caret, caret);
    } else {
      refreshFiles();
    }
  }
});

root.addEventListener("change", event => {
  if (event.target.id === "subset") {
    state.subset = event.target.value;
    state.selected = null;
    if (state.page === "Library" && !state.capture) render("#subset");
    else showPage("Library");
  }
});

root.addEventListener("submit", event => {
  event.preventDefault();
  switch (event.target.id) {
    case "global-form":
      showLibrary(event.target.querySelector("input").value);
      break;
    case "moment-form":
      showLibrary(event.target.querySelector("input").value);
      break;
    case "chat-form":
      state.chatQuery = event.target.querySelector("input").value.trim();
      render("#chat-query");
  }
});

document.addEventListener("keydown", event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    const search = document.querySelector("#global-query");
    if (search) {
      event.preventDefault();
      search.focus();
    }
  } else if (event.key === "Escape" && state.selected && document.querySelector(".inspector")) {
    action("close-file");
  } else if (state.platform === "tui" && /^[1-6]$/.test(event.key) && !event.altKey && !event.ctrlKey && !event.metaKey) {
    state.terminalPage = Object.keys(terminalGoldens)[Number(event.key) - 1];
    render(`[data-terminal="${state.terminalPage}"]`);
  }
});

render();
