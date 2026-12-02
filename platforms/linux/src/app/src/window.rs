// Main window: the LavaLamp at the bottom, a muted scrim, then the UI (title bar, sidebar,
// page) in a gtk::Overlay stack.

use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use crate::engine_client::{EngineClient, EngineState};
use crate::shell::page_header::{self, PageHeader};
use crate::shell::sidebar::Sidebar;
use crate::shell::status::Status;
use crate::shell::title_bar::TitleBar;
use crate::shell::{self, Action};
use fileid_engine::ipc::{CommandPayload, Empty, ScanPhase};

const LIBRARY_SEARCH_HINT: &str = "Search by name, tag or text in files";

#[derive(Clone)]
struct ActiveWindow {
    window: adw::ApplicationWindow,
    shell: Weak<Shell>,
}

thread_local! {
    static ACTIVE_WINDOW: RefCell<Option<ActiveWindow>> = const { RefCell::new(None) };
}

static LAUNCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

pub fn note_launch() {
    let _ = LAUNCH.set(std::time::Instant::now());
}

/// Dev-only: `FILEID_LAUNCH_TRACE=1` prints how long startup took so far.
fn trace_launch(what: &str) {
    if std::env::var_os("FILEID_LAUNCH_TRACE").is_some()
        && let Some(start) = LAUNCH.get()
    {
        eprintln!("[launch] {what} {} ms", start.elapsed().as_millis());
    }
}

pub fn on_activate(app: &adw::Application) {
    if !present_existing(None) {
        build_window(app, None);
    }
}

pub fn on_open(app: &adw::Application, files: &[gtk::gio::File]) {
    let folder = files
        .iter()
        .filter_map(gtk::gio::File::path)
        .find(|path| path.is_dir());
    if !present_existing(folder.clone()) {
        build_window(app, folder);
    }
}

fn present_existing(folder: Option<PathBuf>) -> bool {
    let active = ACTIVE_WINDOW.with_borrow(Clone::clone);
    let Some(active) = active else { return false };
    if let (Some(path), Some(shell)) = (folder, active.shell.upgrade()) {
        shell.set_folder(&path);
    }
    active.window.present();
    true
}

struct Shell {
    window: adw::ApplicationWindow,
    engine: Rc<RefCell<EngineClient>>,
    stack: adw::ViewStack,
    detail: gtk::Stack,
    split: adw::OverlaySplitView,
    title_bar: Rc<TitleBar>,
    sidebar: Rc<Sidebar>,
    pages: RefCell<BuiltPages<Built>>,
    act: Rc<dyn Fn(Action)>,
    inspector_built: Cell<bool>,
    status: RefCell<Status>,
    folder_path: RefCell<Option<PathBuf>>,
    note: RefCell<Option<String>>,
    current: Cell<&'static str>,
    counting: Cell<bool>,
    scan_when_ready: Cell<bool>,
    /// Settings was opened on purpose, so it shows even with no folder yet.
    settings_requested: Cell<bool>,
    last_refresh: Cell<Option<std::time::Instant>>,
    refresh_pending: Cell<bool>,
    inspector: crate::motion::SpringRevealer,
}

#[derive(Clone)]
struct Built {
    content: gtk::Widget,
    header: PageHeader,
}

/// The pages built so far, in the order they were first shown.
struct BuiltPages<T> {
    items: Vec<(&'static str, T)>,
}

impl<T> Default for BuiltPages<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> BuiltPages<T> {
    fn get(&self, id: &str) -> Option<&T> {
        self.items
            .iter()
            .find(|(built, _)| *built == id)
            .map(|(_, item)| item)
    }

    fn insert(&mut self, id: &'static str, item: T) {
        if self.get(id).is_none() {
            self.items.push((id, item));
        }
    }
}

/// The page, built first when it is not there yet. `build` runs with nothing
/// borrowed: a page being built may call back into the window.
fn ensure_built<T: Clone>(
    pages: &RefCell<BuiltPages<T>>,
    id: &'static str,
    build: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if let Some(built) = pages.borrow().get(id) {
        return Some(built.clone());
    }
    let item = build()?;
    pages.borrow_mut().insert(id, item.clone());
    Some(item)
}

/// The page the window opens on: the remembered one, else Library.
fn launch_page(remembered: Option<&str>) -> &'static str {
    remembered
        .and_then(shell::page)
        .map_or("library", |page| page.id)
}

fn build_page(id: &str, engine: &Rc<RefCell<EngineClient>>) -> Option<gtk::Widget> {
    let engine = engine.clone();
    Some(match id {
        "library" => crate::tabs::library::build(engine),
        "people" => crate::tabs::people::build(engine),
        "moments" => crate::tabs::moments::catalog(engine),
        "deep-analyze" => crate::tabs::deep_analyze::build_deep_analyze_tab(engine),
        "chat" => crate::tabs::chat::chat(engine),
        "takes" => crate::tabs::takes::takes(engine),
        "cleanup" => crate::tabs::cleanup::build_cleanup_tab(engine),
        "restructure" => crate::tabs::restructure::build_restructure_tab(engine),
        "tools" => crate::tabs::file_tools::tools(engine),
        "settings" => crate::tabs::settings::build(engine),
        _ => return None,
    })
}

/// Progress events repaint the title bar and sidebar at most this often.
const PROGRESS_REFRESH: std::time::Duration = std::time::Duration::from_millis(200);

/// How long a progress repaint waits so repaints stay `interval` apart.
fn throttle_wait(
    since_last: Option<std::time::Duration>,
    interval: std::time::Duration,
) -> std::time::Duration {
    since_last.map_or(std::time::Duration::ZERO, |elapsed| {
        interval.saturating_sub(elapsed)
    })
}

fn detail_page(has_folder: bool, total_files: u64, settings_requested: bool) -> &'static str {
    if !has_folder && total_files == 0 && !settings_requested {
        "first-run"
    } else {
        "pages"
    }
}

/// Pages report their width one at a time. A homogeneous stack would size the
/// whole window for the widest page ever built and clip the page being shown.
fn pages_stack() -> adw::ViewStack {
    let stack = adw::ViewStack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_hhomogeneous(false);
    stack
}

fn build_window(app: &adw::Application, initial_folder: Option<PathBuf>) {
    let (width, height) = std::env::var("FILEID_WIN_SIZE")
        .ok()
        .and_then(|size| {
            let mut parts = size.split('x');
            Some((
                parts.next()?.trim().parse().ok()?,
                parts.next()?.trim().parse().ok()?,
            ))
        })
        .unwrap_or((1320, 860));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("FileID")
        .default_width(width)
        .default_height(height)
        .build();
    window.set_size_request(360, 320);

    let engine = Rc::new(RefCell::new(EngineClient::new()));
    let slot: Rc<OnceCell<Weak<Shell>>> = Rc::new(OnceCell::new());
    let act: Rc<dyn Fn(Action)> = {
        let slot = slot.clone();
        Rc::new(move |action| {
            if let Some(shell) = slot.get().and_then(Weak::upgrade) {
                shell.handle(action);
            }
        })
    };

    let stack = pages_stack();
    let title_bar = TitleBar::new(act.clone());
    let sidebar = Sidebar::new(act.clone());

    let split = adw::OverlaySplitView::builder()
        .min_sidebar_width(232.0)
        .max_sidebar_width(232.0)
        .sidebar_width_fraction(0.2)
        .show_sidebar(crate::app_settings::sidebar_visible())
        .build();
    split.set_sidebar(Some(&sidebar.root));
    let inspector = crate::motion::SpringRevealer::new(crate::motion::Slide::Left);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.add_css_class("fileid-pages");
    content.append(&stack);
    content.append(&inspector);
    let detail = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    detail.add_named(&first_run(&act), Some("first-run"));
    detail.add_named(&content, Some("pages"));
    split.set_content(Some(&detail));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&title_bar.header);
    toolbar.set_content(Some(&split));
    toolbar.set_hexpand(true);
    toolbar.set_vexpand(true);
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        720.0,
        adw::LengthUnit::Px,
    ));
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(breakpoint);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&crate::lavalamp::build()));
    let scrim = gtk::Box::builder()
        .css_classes(["fileid-scrim"])
        .hexpand(true)
        .vexpand(true)
        .build();
    scrim.set_can_target(false);
    overlay.add_overlay(&scrim);
    overlay.add_overlay(&toolbar);
    let drop_hint = drop_hint();
    overlay.add_overlay(&drop_hint);
    window.set_content(Some(&overlay));

    let shell = Rc::new(Shell {
        window: window.clone(),
        engine: engine.clone(),
        stack,
        detail,
        split,
        title_bar,
        sidebar,
        pages: RefCell::default(),
        act: act.clone(),
        inspector_built: Cell::new(false),
        status: RefCell::new(Status::default()),
        folder_path: RefCell::new(None),
        note: RefCell::new(None),
        current: Cell::new("library"),
        counting: Cell::new(false),
        scan_when_ready: Cell::new(false),
        settings_requested: Cell::new(false),
        last_refresh: Cell::new(None),
        refresh_pending: Cell::new(false),
        inspector,
    });
    let _ = slot.set(Rc::downgrade(&shell));

    install_shortcuts(&window, &act);
    install_drop_target(&overlay, &drop_hint, &shell);

    if let Some(path) = initial_folder.or_else(crate::app_settings::last_folder) {
        shell.set_folder(&path);
    }
    let initial = launch_page(crate::app_settings::active_tab().as_deref());
    shell.navigate(initial);
    // Organize Folders learns of a move applied from a Chat card only from that
    // apply's own replies, which are not replayed to a page built later; built
    // here, it always has its Undo move button.
    let _ = shell.page_content("restructure");
    shell.settings_requested.set(false);
    shell.refresh();
    shell.count_files();
    let weak = Rc::downgrade(&shell);
    crate::tabs::library_scope::subscribe(Rc::new(move || {
        if let Some(shell) = weak.upgrade() {
            shell.refresh();
        }
    }));
    crate::tabs::library_scope::refresh();

    ACTIVE_WINDOW.with_borrow_mut(|active| {
        *active = Some(ActiveWindow {
            window: window.clone(),
            shell: Rc::downgrade(&shell),
        });
    });
    let shell_for_close = shell.clone();
    window.connect_close_request(move |_| {
        ACTIVE_WINDOW.with_borrow_mut(|active| *active = None);
        shell_for_close.engine.borrow_mut().shutdown();
        glib::Propagation::Proceed
    });

    let status_rx = engine.borrow_mut().subscribe();
    let weak = Rc::downgrade(&shell);
    glib::MainContext::default().spawn_local(async move {
        while let Ok(state) = status_rx.recv().await {
            let Some(shell) = weak.upgrade() else { break };
            shell.on_engine(&state);
        }
    });

    EngineClient::start(&engine);
    window.present();
    trace_launch("presented");
    window.add_tick_callback(|_, _| {
        trace_launch("first frame");
        glib::ControlFlow::Break
    });
    // GTK focuses the first focusable widget on map; the search field should
    // only light up when asked for (click or Ctrl+K), as on macOS.
    let unfocus = window.clone();
    glib::idle_add_local_once(move || GtkWindowExt::set_focus(&unfocus, gtk::Widget::NONE));

    // First-launch onboarding re-shows while any core model is missing.
    if crate::welcome::should_show() && std::env::var("FILEID_SELF_SHOT").is_err() {
        crate::welcome::present(&window, engine.clone());
    }
    if std::env::var("FILEID_SELF_SHOT").is_err() {
        crate::face_grouping::ask_existing_users(&window, &engine);
    }

    // Dev-only self-capture for compositors without a screenshot API. Gated by
    // `FILEID_SELF_SHOT=<path>`; `FILEID_SELF_SHOT_TAB=<name>` selects a tab.
    if let Ok(path) = std::env::var("FILEID_SELF_SHOT") {
        // `FILEID_SELF_SHOT_TAB_DELAY_MS` opens the page that long after launch,
        // to see a page built in the middle of a running job.
        let delay = std::env::var("FILEID_SELF_SHOT_TAB_DELAY_MS")
            .ok()
            .and_then(|ms| ms.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if let Some(page) = std::env::var("FILEID_SELF_SHOT_TAB")
            .ok()
            .and_then(|tab| shell::page(&tab))
        {
            if delay == 0 {
                shell.navigate(page.id);
            } else {
                let shell = shell.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
                    shell.navigate(page.id);
                });
            }
        }
        let window = window.clone();
        let settle = std::env::var("FILEID_SELF_SHOT_SETTLE_MS")
            .ok()
            .and_then(|ms| ms.trim().parse::<u64>().ok())
            .unwrap_or(2200);
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(delay + settle),
            move || {
                self_capture(&window, &path, 6);
            },
        );
    }
    // Dev-only: `FILEID_SELF_SCAN=<folder>` starts a scan as soon as the engine is ready.
    if let Some(folder) = std::env::var_os("FILEID_SELF_SCAN") {
        shell.choose(Path::new(&folder));
    }
}

impl Shell {
    fn handle(self: &Rc<Self>, action: Action) {
        match action {
            Action::Navigate(id) => self.navigate(id),
            Action::SelectArea(area) => {
                let stored = crate::app_settings::area_page(area.name());
                let page = area.remembered(self.current.get(), stored.as_deref());
                self.navigate(page.id);
            }
            Action::ToggleSidebar => {
                let show = !self.split.shows_sidebar();
                self.split.set_show_sidebar(show);
                crate::app_settings::remember_sidebar_visible(show);
            }
            Action::PickFolder => self.pick_folder(),
            Action::StartScan => self.start_scan(),
            Action::PauseScan | Action::ResumeScan => {
                let resume = action == Action::ResumeScan;
                let payload = if resume {
                    CommandPayload::ResumeScan(Empty {})
                } else {
                    CommandPayload::PauseScan(Empty {})
                };
                let sent = self.engine.borrow_mut().send(payload);
                match sent {
                    Ok(()) => self.status.borrow_mut().paused = !resume,
                    Err(_) => self.set_note(Some(NOT_READY.to_owned())),
                }
            }
            Action::CancelScan => self.send(CommandPayload::CancelScan(Empty {})),
            Action::CancelDeep => self.send(CommandPayload::DeepAnalyzeCancel(Empty {})),
            Action::ClearFolder => self.clear_folder(),
            Action::WipeAndRescan => self.confirm_wipe(),
            Action::AskChat(text) => {
                self.navigate("chat");
                if let Some(page) = self.page_content("chat") {
                    let _ = page.activate_action("chat.ask", Some(&text.to_variant()));
                }
            }
            Action::LibraryQuery(text) => {
                self.navigate("library");
                let _ = self.hand_off("library", LIBRARY_SEARCH_HINT, &text);
            }
            Action::MomentsQuery(text) => {
                self.navigate("moments");
                if let Some(entry) = self
                    .hand_off("moments", crate::tabs::moments::SEARCH_HINT, &text)
                    .and_then(|editable| editable.downcast::<gtk::Entry>().ok())
                {
                    entry.emit_activate();
                }
            }
            Action::ScanFolder(path) => self.choose(Path::new(&path)),
            Action::FocusSearch => self.title_bar.focus_search(),
            Action::FocusLibrarySearch => {
                self.navigate("library");
                if let Some(editable) = self
                    .page_content("library")
                    .and_then(|root| find_editable(&root, LIBRARY_SEARCH_HINT))
                {
                    editable.grab_focus();
                    editable.select_region(0, -1);
                }
            }
            Action::SelectAll => match self.current.get() {
                "cleanup" => self.page_action("cleanup", "cleanup.select-all"),
                "library" => {
                    if let Some(button) = self
                        .page_content("library")
                        .and_then(|root| find_button(&root, "Select all"))
                    {
                        button.emit_clicked();
                    }
                }
                _ => {}
            },
            Action::TrashSelected => {
                if self.current.get() == "cleanup" {
                    self.page_action("cleanup", "cleanup.trash-selected");
                }
            }
            Action::Undo => {
                crate::changes::undo_latest();
            }
            Action::ToggleChat => {
                let open = !self.inspector.reveals_child() && self.current.get() != "chat";
                if open {
                    self.build_inspector();
                }
                self.inspector.set_reveal_child(open);
                self.title_bar
                    .set_chat_state(open, self.current.get() == "chat");
            }
            Action::DismissNote => self.set_note(None),
            Action::ChooseScope(root_id) => crate::tabs::library_scope::choose(root_id),
        }
        self.refresh();
    }

    fn navigate(&self, id: &'static str) {
        let Some(page) = shell::page(id) else { return };
        self.page_content(page.id);
        let changed = self.current.replace(page.id) != page.id;
        self.settings_requested.set(page.id == "settings");
        self.stack.set_visible_child_name(page.id);
        crate::app_settings::remember_active_tab(page.id);
        if let Some(area) = page.area {
            crate::app_settings::remember_area_page(area.name(), page.id);
        }
        self.sidebar.show_page(page.id);
        self.title_bar.set_settings_active(page.id == "settings");
        if page.id == "chat" {
            self.inspector.set_reveal_child(false);
        }
        self.title_bar
            .set_chat_state(self.inspector.reveals_child(), page.id == "chat");
        if self.split.is_collapsed() {
            self.split.set_show_sidebar(false);
        }
        if changed && let Some(child) = self.stack.visible_child() {
            let target = child.clone();
            let _ = crate::spring::animate(&child, 0.0, 1.0, move |v| {
                target.set_opacity(v.clamp(0.0, 1.0))
            });
        }
    }

    /// The page's content, built first if this is the first time it is needed.
    fn page_content(&self, page: &str) -> Option<gtk::Widget> {
        let page = shell::page(page)?;
        ensure_built(&self.pages, page.id, || {
            self.engine.borrow_mut().replay_to_new_subscribers(true);
            let content = build_page(page.id, &self.engine);
            self.engine.borrow_mut().replay_to_new_subscribers(false);
            let content = content?;
            let (column, header) = page_header::wrap(page, &content);
            self.stack
                .add_titled_with_icon(&column, Some(page.id), page.title, page.icon);
            header.set_meta(&self.status.borrow().page_meta(page.id));
            Some(Built { content, header })
        })
        .map(|built| built.content)
    }

    fn page_action(&self, page: &str, action: &str) {
        if let Some(root) = self.page_content(page) {
            let _ = root.activate_action(action, None);
        }
    }

    fn build_inspector(&self) {
        if self.inspector_built.replace(true) {
            return;
        }
        let act = self.act.clone();
        self.engine.borrow_mut().replay_to_new_subscribers(true);
        let chat = crate::tabs::chat::inspector(
            self.engine.clone(),
            Rc::new(move || act(Action::ToggleChat)),
        );
        self.engine.borrow_mut().replay_to_new_subscribers(false);
        self.inspector.set_child(Some(&chat));
    }

    /// A local desktop notification (GNOME/KDE notification daemon over
    /// D-Bus); nothing leaves the machine.
    fn notify_scan_complete(&self, processed: u64) {
        let Some(app) = self.window.application() else {
            return;
        };
        let notification = gtk::gio::Notification::new("Scan complete");
        notification.set_body(Some(&scan_complete_body(processed)));
        notification.set_default_action("app.raise");
        app.send_notification(Some("scan-complete"), &notification);
    }

    fn hand_off(&self, page: &str, placeholder: &str, text: &str) -> Option<gtk::Editable> {
        let root = self.page_content(page)?;
        let editable = find_editable(&root, placeholder)?;
        editable.set_text(text);
        editable.grab_focus();
        editable.set_position(-1);
        Some(editable)
    }

    fn send(&self, payload: CommandPayload) {
        let sent = self.engine.borrow_mut().send(payload);
        if sent.is_err() {
            self.set_note(Some(NOT_READY.to_owned()));
        }
    }

    fn set_note(&self, note: Option<String>) {
        self.sidebar.set_note(note.as_deref());
        self.note.replace(note);
    }

    fn set_folder(&self, path: &Path) {
        let display = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        self.window.set_title(Some(&format!("FileID — {display}")));
        let changed = self.folder_path.borrow().as_deref() != Some(path);
        {
            let mut status = self.status.borrow_mut();
            if changed && !status.scan_running() {
                status.progress = None;
                status.phase = None;
            }
            status.folder = Some(display);
        }
        self.folder_path.replace(Some(path.to_path_buf()));
        crate::app_settings::remember_folder(path);
        self.refresh();
    }

    fn clear_folder(&self) {
        if self.status.borrow().scan_running() {
            self.send(CommandPayload::CancelScan(Empty {}));
        }
        self.folder_path.replace(None);
        {
            let mut status = self.status.borrow_mut();
            status.folder = None;
            status.progress = None;
            status.phase = None;
            status.start_requested = false;
        }
        self.scan_when_ready.set(false);
        self.window.set_title(Some("FileID"));
        crate::app_settings::forget_folder();
    }

    fn pick_folder(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Choose a folder for FileID to scan. Nothing in it is moved or changed.")
            .accept_label("Scan This Folder")
            .modal(true)
            .build();
        let weak = Rc::downgrade(self);
        dialog.select_folder(
            Some(&self.window),
            gtk::gio::Cancellable::NONE,
            move |result| {
                let (Some(shell), Some(path)) =
                    (weak.upgrade(), result.ok().and_then(|file| file.path()))
                else {
                    return;
                };
                shell.choose(&path);
            },
        );
    }

    fn choose(&self, path: &Path) {
        if self.status.borrow().scan_running() {
            if self.folder_path.borrow().as_deref() != Some(path) {
                self.set_note(Some(
                    "A scan is running. Cancel it first, then choose the other folder.".to_owned(),
                ));
            }
            return;
        }
        self.set_folder(path);
        if self.status.borrow().engine_ready {
            self.start_scan();
        } else {
            self.scan_when_ready.set(true);
        }
        self.refresh();
    }

    fn start_scan(&self) {
        let folder = self.folder_path.borrow().clone();
        let Some(folder) = folder else {
            return;
        };
        self.scan_when_ready.set(false);
        if !self.status.borrow().can_start() {
            return;
        }
        let started = self
            .engine
            .borrow_mut()
            .start_scan(&folder.to_string_lossy());
        match started {
            Ok(()) => {
                self.status.borrow_mut().start_requested = true;
                self.set_note(None);
            }
            Err(_) => self.set_note(Some(NOT_READY.to_owned())),
        }
    }

    fn confirm_wipe(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::new(
            Some("Start over with this folder?"),
            Some(
                "Forgets everything FileID learned about this folder (tags, descriptions, people and search data), then scans it again from the start. Your files are not changed.",
            ),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("wipe", "Start over")]);
        dialog.set_response_appearance("wipe", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if response != "wipe" {
                return;
            }
            let Some(shell) = weak.upgrade() else { return };
            let wiped = shell
                .engine
                .borrow_mut()
                .send(CommandPayload::WipeLibrary(Empty {}));
            if wiped.is_err() {
                shell.set_note(Some(NOT_READY.to_owned()));
                return;
            }
            {
                let mut status = shell.status.borrow_mut();
                status.total_files = 0;
                status.progress = None;
                status.phase = None;
                status.people = None;
                status.deep_done = None;
                status.restructure_plan = false;
            }
            shell.start_scan();
            shell.refresh();
        });
        dialog.present(Some(&self.window));
    }

    fn count_files(self: &Rc<Self>) {
        if self.counting.replace(true) {
            return;
        }
        let rx = crate::engine_client::read_db(|conn| {
            conn.query_row("SELECT COUNT(*) FROM files", [], |row| row.get::<_, i64>(0))
                .map_or(0, |count| count.max(0) as u64)
        });
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let count = rx.recv().await.unwrap_or(0);
            let Some(shell) = weak.upgrade() else { return };
            shell.counting.set(false);
            shell.status.borrow_mut().total_files = count;
            shell.refresh();
        });
    }

    fn refresh_soon(self: &Rc<Self>) {
        if self.refresh_pending.get() {
            return;
        }
        let wait = throttle_wait(
            self.last_refresh.get().map(|at| at.elapsed()),
            PROGRESS_REFRESH,
        );
        if wait.is_zero() {
            self.refresh();
            return;
        }
        self.refresh_pending.set(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(wait, move || {
            if let Some(shell) = weak.upgrade() {
                shell.refresh_pending.set(false);
                shell.refresh();
            }
        });
    }

    fn refresh(&self) {
        self.last_refresh.set(Some(std::time::Instant::now()));
        let status = self.status.borrow().clone();
        let path = self
            .folder_path
            .borrow()
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        self.title_bar.update(&status, path.as_deref());
        self.sidebar.update(&status);
        let page = detail_page(
            status.folder.is_some(),
            status.total_files,
            self.settings_requested.get(),
        );
        crate::motion::show_child(&self.detail, page);
        for (id, built) in &self.pages.borrow().items {
            built.header.set_meta(&status.page_meta(id));
        }
    }

    fn on_engine(self: &Rc<Self>, state: &EngineState) {
        let mut recount = false;
        let mut note: Option<Option<String>> = None;
        let mut note_detail: Option<String> = None;
        let mut blocked = false;
        let mut finished_scan = None;
        if let EngineState::QueueState(queue) = state {
            self.sidebar.set_queue(queue);
            return;
        }
        let progress_only = matches!(
            state,
            EngineState::Progress(_)
                | EngineState::DeepAnalyzeProgress(_)
                | EngineState::BatchLanded(_)
        );
        {
            let mut status = self.status.borrow_mut();
            match state {
                EngineState::Ready => {
                    status.engine_ready = true;
                    recount = true;
                    note = Some(None);
                }
                EngineState::Spawning => status.engine_ready = self.engine.borrow().is_ready(),
                EngineState::Scanning => {
                    status.start_requested = false;
                    status.paused = false;
                    status.progress = None;
                    status.phase = Some(ScanPhase::Discovering);
                }
                EngineState::Progress(progress) => {
                    status.start_requested = false;
                    status.phase = Some(progress.phase);
                    status.progress = Some(progress.clone());
                }
                EngineState::ScanPhase(phase) => {
                    let phase = *phase;
                    status.phase = Some(phase);
                    if matches!(
                        phase,
                        ScanPhase::Idle
                            | ScanPhase::Completed
                            | ScanPhase::Cancelled
                            | ScanPhase::Failed
                    ) {
                        status.paused = false;
                        status.start_requested = false;
                        recount = true;
                    }
                    if phase == ScanPhase::Failed {
                        note = Some(Some("Scan failed. Try Scan again.".to_owned()));
                    }
                }
                EngineState::BatchLanded(processed) => {
                    if let Some(progress) = status.progress.as_mut() {
                        progress.processed = progress.processed.max(*processed);
                    }
                }
                EngineState::ScanComplete(processed) => {
                    let processed = *processed;
                    finished_scan = Some(processed);
                    if let Some(progress) = status.progress.as_mut() {
                        progress.processed = progress.processed.max(processed);
                    }
                    if !matches!(status.phase, Some(ScanPhase::Cancelled | ScanPhase::Failed)) {
                        status.phase = Some(ScanPhase::Completed);
                    }
                    status.paused = false;
                    status.start_requested = false;
                    recount = true;
                }
                EngineState::DeepAnalyzeStarting(_) => {
                    status.deep_running = true;
                    status.deep_done = None;
                }
                EngineState::DeepAnalyzeProgress(progress) => {
                    status.deep_running = true;
                    status.deep = Some(progress.clone());
                }
                EngineState::DeepAnalyzeComplete(done) => {
                    status.deep_running = false;
                    status.deep_done = (!done.cancelled).then_some(done.processed);
                }
                EngineState::FaceClusteringComplete(result) => {
                    status.people = Some(result.person_count)
                }
                EngineState::RestructurePlan(_) => status.restructure_plan = true,
                EngineState::RestructureApplyResult(_) => status.restructure_plan = false,
                EngineState::Error { kind, message, .. } if kind == "models_not_installed" => {
                    status.start_requested = false;
                    if status.scan_running() {
                        status.phase = None;
                    }
                    blocked = true;
                    note = Some(Some(
                        "FileID needs its AI models before it can scan. Download them in Settings, then press Scan again."
                            .to_owned(),
                    ));
                    note_detail = Some(crate::engine_errors::detail(kind, message, None));
                }
                EngineState::Error {
                    kind,
                    message,
                    model_kind,
                } => {
                    if crate::tabs::deep_analyze::error_ends_deep_run(kind) {
                        status.deep_running = false;
                    }
                    if kind == "scan_already_running" || kind == "scan_failed" {
                        status.start_requested = false;
                    }
                    if !(model_kind.is_some() && kind == "prewarm_cancelled") {
                        note = Some(Some(crate::engine_errors::sentence(kind, message)));
                        note_detail = Some(crate::engine_errors::detail(
                            kind,
                            message,
                            model_kind.as_deref(),
                        ));
                    }
                }
                EngineState::Failed(message) => {
                    status.engine_ready = false;
                    clear_running(&mut status);
                    note = Some(Some(if crate::engine_errors::looks_technical(message) {
                        "FileID's helper couldn't start. Quit and reopen FileID.".to_owned()
                    } else {
                        message.clone()
                    }));
                    note_detail = Some(message.clone());
                }
                EngineState::Exited => {
                    status.engine_ready = false;
                    clear_running(&mut status);
                    note = Some(Some(
                        "FileID's background helper stopped. It restarts on its own; if this stays, quit and reopen FileID."
                            .to_owned(),
                    ));
                }
                _ => return,
            }
        }
        if let Some(processed) = finished_scan {
            self.notify_scan_complete(processed);
        }
        if let Some(note) = note {
            self.sidebar
                .set_note_detail(note.as_deref(), note_detail.as_deref());
            self.note.replace(note);
        }
        if blocked {
            self.navigate("settings");
        }
        if recount {
            self.count_files();
        }
        if self.scan_when_ready.get() && self.status.borrow().engine_ready {
            self.start_scan();
        }
        if progress_only {
            self.refresh_soon();
        } else {
            self.refresh();
        }
    }
}

fn clear_running(status: &mut Status) {
    if status.scan_running() {
        status.phase = None;
    }
    status.paused = false;
    status.start_requested = false;
    status.deep_running = false;
}

fn find_editable(root: &gtk::Widget, placeholder: &str) -> Option<gtk::Editable> {
    if let Some(entry) = root.downcast_ref::<gtk::Entry>()
        && entry.placeholder_text().as_deref() == Some(placeholder)
    {
        return Some(entry.clone().upcast());
    }
    if let Some(entry) = root.downcast_ref::<gtk::SearchEntry>()
        && entry.placeholder_text().as_deref() == Some(placeholder)
    {
        return Some(entry.clone().upcast());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_editable(&widget, placeholder) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// Keys that also edit text must stay with a focused entry or text view.
fn needs_text_guard(action: &Action) -> bool {
    matches!(
        action,
        Action::SelectAll | Action::TrashSelected | Action::Undo
    )
}

fn text_has_focus(window: &adw::ApplicationWindow) -> bool {
    GtkWindowExt::focus(window)
        .is_some_and(|focus| focus.is::<gtk::Editable>() || focus.is::<gtk::TextView>())
}

fn scan_complete_body(processed: u64) -> String {
    format!("{} files ready to browse.", shell::grouped(processed))
}

fn find_button(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    if let Some(button) = root.downcast_ref::<gtk::Button>()
        && button.label().as_deref() == Some(label)
    {
        return Some(button.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_button(&widget, label) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

fn install_shortcuts(window: &adw::ApplicationWindow, act: &Rc<dyn Fn(Action)>) {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Global);
    let mut bindings: Vec<(String, Action)> = (1..=9)
        .filter_map(|n| {
            shell::page_for_shortcut(n)
                .map(|page| (format!("<Control>{n}"), Action::Navigate(page.id)))
        })
        .collect();
    bindings.extend((1..=9).filter_map(|n| {
        shell::page_for_shortcut(n).map(|page| (format!("<Alt>{n}"), Action::Navigate(page.id)))
    }));
    bindings.extend([
        ("<Control>comma".to_owned(), Action::Navigate("settings")),
        ("<Control>f".to_owned(), Action::FocusLibrarySearch),
        ("<Control><Shift>s".to_owned(), Action::ToggleSidebar),
        ("<Control>a".to_owned(), Action::SelectAll),
        ("Delete".to_owned(), Action::TrashSelected),
        ("KP_Delete".to_owned(), Action::TrashSelected),
        ("<Control>z".to_owned(), Action::Undo),
        ("<Control>k".to_owned(), Action::FocusSearch),
        ("<Control><Shift>k".to_owned(), Action::ToggleChat),
        ("<Control>o".to_owned(), Action::PickFolder),
        ("<Control>r".to_owned(), Action::StartScan),
        ("F9".to_owned(), Action::ToggleSidebar),
    ]);
    for (trigger, action) in bindings {
        let act = act.clone();
        let guarded = needs_text_guard(&action);
        let window = window.downgrade();
        let callback = gtk::CallbackAction::new(move |_, _| {
            if guarded
                && window
                    .upgrade()
                    .is_some_and(|window| text_has_focus(&window))
            {
                return glib::Propagation::Proceed;
            }
            act(action.clone());
            glib::Propagation::Stop
        });
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(&trigger),
            Some(callback),
        ));
    }
    window.add_controller(controller);

    // Pages ask the shell to switch pages through `win.navigate` ("moments",
    // "tools", ...) without knowing about the window.
    if let Some(app) = window.application() {
        let raise = gtk::gio::SimpleAction::new("raise", None);
        let window = window.downgrade();
        raise.connect_activate(move |_, _| {
            if let Some(window) = window.upgrade() {
                window.present();
            }
        });
        app.add_action(&raise);
    }

    let navigate = gtk::gio::SimpleAction::new(NAVIGATE_ACTION, Some(glib::VariantTy::STRING));
    let to_page = act.clone();
    navigate.connect_activate(move |_, parameter| {
        let page = parameter
            .and_then(|value| value.str())
            .and_then(shell::page);
        if let Some(page) = page {
            to_page(Action::Navigate(page.id));
        }
    });
    window.add_action(&navigate);

    let pick_folder = gtk::gio::SimpleAction::new("pick-folder", None);
    let pick = act.clone();
    pick_folder.connect_activate(move |_, _| pick(Action::PickFolder));
    window.add_action(&pick_folder);

    let hand_offs: [(&str, fn(String) -> Action); 3] = [
        ("library-query", Action::LibraryQuery),
        ("moments-query", Action::MomentsQuery),
        ("scan-folder", Action::ScanFolder),
    ];
    for (name, make) in hand_offs {
        let action = gtk::gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        let act = act.clone();
        action.connect_activate(move |_, parameter| {
            if let Some(text) = parameter
                .and_then(|value| value.str())
                .filter(|text| !text.is_empty())
            {
                act(make(text.to_owned()));
            }
        });
        window.add_action(&action);
    }
}

const NAVIGATE_ACTION: &str = "navigate";

const NOT_READY: &str = "FileID is still getting ready. Try again in a moment.";

const FIRST_RUN_STEPS: [(&str, &str, &str); 5] = [
    (
        "Library",
        "Scan a folder",
        "FileID reads each file, tags what's in your photos and finds faces. Nothing is moved or changed.",
    ),
    (
        "People",
        "Name the people",
        "Faces are grouped by person. Type a name once and FileID finds that person everywhere.",
    ),
    (
        "Describe Files",
        "Describe files (optional)",
        "A local AI writes a sentence about each file and suggests a clearer name. You approve every rename.",
    ),
    (
        "Search & Moments · Chat",
        "Search and ask",
        "Find a photo, video or document by what's in it, or ask a question in Chat.",
    ),
    (
        "Duplicates · Organize Folders",
        "Tidy up",
        "Move extra copies to Trash and preview a tidier folder layout before anything moves.",
    ),
];

fn first_run(act: &Rc<dyn Fn(Action)>) -> gtk::Widget {
    use crate::v3::{hbox, label, meta, panel, primary, section, vbox, wrapped};
    let column = vbox(0);
    column.set_margin_start(40);
    column.set_margin_end(40);
    column.set_margin_top(48);
    column.set_margin_bottom(48);
    let intro = vbox(8);
    intro.set_margin_bottom(26);
    intro.append(&section("FileID / Get started"));
    intro.append(&label("FileID", &["title-1", "first-run-title"]));
    intro.append(&wrapped(
        "Organizes your photos, videos and documents. Everything runs on this computer, and your files never leave it.",
        &["first-run-lede"],
    ));
    column.append(&intro);
    let steps = panel("How it works");
    for (index, (page, title, detail)) in FIRST_RUN_STEPS.iter().enumerate() {
        let row = hbox(14);
        row.add_css_class("v3-row-pad");
        row.add_css_class("v3-soft-row");
        let number = label(&(index + 1).to_string(), &["first-run-number"]);
        number.set_valign(gtk::Align::Start);
        row.append(&number);
        let text = vbox(3);
        text.set_hexpand(true);
        let heading = hbox(8);
        heading.append(&label(title, &["v3-title-13"]));
        heading.append(&label(&page.to_uppercase(), &["v3-meta-115"]));
        text.append(&heading);
        text.append(&wrapped(detail, &["v3-meta"]));
        row.append(&text);
        steps.body.append(&row);
    }
    steps.root.set_margin_bottom(20);
    column.append(&steps.root);
    let actions = hbox(12);
    let choose = primary("Choose a folder to scan", false);
    choose.set_tooltip_text(Some("Choose a folder to scan (Ctrl+O)"));
    let act = act.clone();
    choose.connect_clicked(move |_| act(Action::PickFolder));
    actions.append(&choose);
    let hint = meta("Or drag a folder onto this window (Ctrl+O).");
    hint.set_valign(gtk::Align::Center);
    hint.set_wrap(true);
    actions.append(&hint);
    column.append(&actions);
    let clamp = adw::Clamp::builder()
        .maximum_size(800)
        .tightening_threshold(800)
        .child(&column)
        .build();
    let scroll = crate::v3::scroller(&clamp);
    scroll.add_css_class("fileid-page");
    scroll.upcast()
}

fn drop_hint() -> gtk::Box {
    let hint = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .css_classes(["drop-zone"])
        .halign(gtk::Align::Fill)
        .valign(gtk::Align::Fill)
        .visible(false)
        .can_target(false)
        .build();
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .vexpand(true)
        .build();
    let icon = gtk::Image::from_icon_name("folder-download-symbolic");
    icon.set_pixel_size(40);
    icon.add_css_class("tone-gold");
    inner.append(&icon);
    inner.append(
        &gtk::Label::builder()
            .label("Drop folder to scan")
            .css_classes(["title-2", "tone-gold"])
            .build(),
    );
    hint.append(&inner);
    hint
}

fn install_drop_target(overlay: &gtk::Overlay, hint: &gtk::Box, shell: &Rc<Shell>) {
    let target = gtk::DropTarget::new(gtk::gio::File::static_type(), gtk::gdk::DragAction::COPY);
    let hint_enter = hint.clone();
    target.connect_enter(move |_, _, _| {
        hint_enter.set_visible(true);
        gtk::gdk::DragAction::COPY
    });
    let hint_leave = hint.clone();
    target.connect_leave(move |_| hint_leave.set_visible(false));
    let hint_drop = hint.clone();
    let weak = Rc::downgrade(shell);
    target.connect_drop(move |_, value, _, _| {
        hint_drop.set_visible(false);
        let Some(path) = value
            .get::<gtk::gio::File>()
            .ok()
            .and_then(|file| file.path())
        else {
            return false;
        };
        if !path.is_dir() {
            return false;
        }
        if let Some(shell) = weak.upgrade() {
            shell.choose(&path);
        }
        true
    });
    overlay.add_controller(target);
}

/// Render the window's current frame to a PNG via GTK's own renderer. A window
/// that has not drawn yet gives an empty tree, so it tries again a second later.
fn self_capture(window: &adw::ApplicationWindow, path: &str, tries_left: u32) {
    let widget = window.upcast_ref::<gtk::Widget>();
    let (width, height) = (widget.width(), widget.height());
    if width <= 0 || height <= 0 {
        eprintln!("[self_capture] window not sized yet ({width}x{height})");
        return;
    }
    let Some(renderer) = widget.native().and_then(|native| native.renderer()) else {
        eprintln!("[self_capture] no renderer");
        return;
    };
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    gtk::prelude::PaintableExt::snapshot(
        &paintable,
        &snapshot,
        f64::from(width),
        f64::from(height),
    );
    let Some(node) = snapshot.to_node() else {
        eprintln!("[self_capture] empty render node");
        if tries_left > 0 {
            let (window, path) = (window.clone(), path.to_owned());
            glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
                self_capture(&window, &path, tries_left - 1);
            });
        }
        return;
    };
    match renderer.render_texture(&node, None).save_to_png(path) {
        Ok(()) => eprintln!("[self_capture] wrote {path} ({width}x{height})"),
        Err(err) => eprintln!("[self_capture] save failed: {err}"),
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn the_stack_is_only_as_wide_as_the_page_being_shown() {
        if !crate::display_test::init() {
            return;
        }
        let stack = pages_stack();
        let wide = gtk::Label::builder().width_request(900).build();
        let narrow = gtk::Label::builder().width_request(200).build();
        stack.add_named(&wide, Some("wide"));
        stack.add_named(&narrow, Some("narrow"));
        stack.set_visible_child_name("narrow");
        let (minimum, _, _, _) = stack.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!(minimum, 200);
    }

    #[test]
    fn progress_repaints_are_spaced_out() {
        use std::time::Duration;
        let interval = Duration::from_millis(200);
        assert_eq!(throttle_wait(None, interval), Duration::ZERO);
        assert_eq!(
            throttle_wait(Some(Duration::from_millis(50)), interval),
            Duration::from_millis(150)
        );
        assert_eq!(
            throttle_wait(Some(Duration::from_millis(900)), interval),
            Duration::ZERO
        );
    }

    #[test]
    fn settings_opens_before_the_first_folder_and_first_run_returns_after() {
        assert_eq!(detail_page(false, 0, false), "first-run");
        assert_eq!(detail_page(false, 0, true), "pages");
        assert_eq!(detail_page(true, 0, false), "pages");
        assert_eq!(detail_page(false, 12, false), "pages");
    }

    #[test]
    fn only_text_editing_keys_defer_to_a_focused_field() {
        for action in [Action::SelectAll, Action::TrashSelected, Action::Undo] {
            assert!(needs_text_guard(&action));
        }
        for action in [
            Action::FocusSearch,
            Action::FocusLibrarySearch,
            Action::ToggleSidebar,
            Action::Navigate("library"),
        ] {
            assert!(!needs_text_guard(&action));
        }
    }

    #[test]
    fn the_window_opens_on_the_remembered_page_or_library() {
        assert_eq!(launch_page(None), "library");
        assert_eq!(launch_page(Some("no-such-page")), "library");
        for page in shell::PAGES.iter() {
            assert_eq!(launch_page(Some(page.id)), page.id);
        }
    }

    #[test]
    fn a_page_is_built_once_and_only_when_first_asked_for() {
        let pages: RefCell<BuiltPages<u32>> = RefCell::default();
        let builds = Cell::new(0);
        assert!(pages.borrow().get("chat").is_none());
        let first = ensure_built(&pages, "chat", || {
            builds.set(builds.get() + 1);
            Some(7)
        });
        let again = ensure_built(&pages, "chat", || {
            builds.set(builds.get() + 1);
            Some(8)
        });
        assert_eq!((first, again, builds.get()), (Some(7), Some(7), 1));
        assert!(pages.borrow().get("library").is_none());
    }

    #[test]
    fn a_page_that_cannot_be_built_is_not_recorded_and_can_be_tried_again() {
        let pages: RefCell<BuiltPages<u32>> = RefCell::default();
        assert_eq!(ensure_built(&pages, "tools", || None), None);
        assert!(pages.borrow().get("tools").is_none());
        assert_eq!(ensure_built(&pages, "tools", || Some(3)), Some(3));
    }

    #[test]
    fn the_scan_notification_counts_files_like_windows() {
        assert_eq!(scan_complete_body(1234), "1,234 files ready to browse.");
    }
}
