use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::status::{STAGES, ScanControls, Status, Tone};
use super::{Action, Area, GrainBar, set_tone};
use crate::v3::{hbox, label, spacer, vbox};

struct NavRow {
    id: &'static str,
    button: gtk::Button,
    badge: gtk::Label,
}

struct ScanCard {
    stack: gtk::Stack,
    title: gtk::Label,
    pct: gtk::Label,
    bar: GrainBar,
    segments: Vec<gtk::Box>,
    step: gtk::Label,
    details_toggle: gtk::Button,
    sub: gtk::Label,
    next_step: gtk::Button,
    details: crate::motion::SpringRevealer,
    stats: gtk::Box,
    stat_rows: RefCell<Vec<StatRow>>,
    scan: gtk::Button,
    scan_content: adw::ButtonContent,
    rescan: gtk::Button,
    rescan_content: adw::ButtonContent,
    pick_button: gtk::Button,
    pause: gtk::Button,
    resume: gtk::Button,
    cancel: gtk::Button,
}

struct StatRow {
    root: gtk::Box,
    key: gtk::Label,
    value: gtk::Label,
    trailing: gtk::Label,
}

impl StatRow {
    fn new() -> Self {
        let root = hbox(6);
        let key = label("", &["stat-key"]);
        key.set_width_chars(8);
        root.append(&key);
        let value = label("", &["stat-value"]);
        root.append(&value);
        root.append(&spacer());
        let trailing = label("", &["stat-trailing"]);
        trailing.set_visible(false);
        root.append(&trailing);
        Self {
            root,
            key,
            value,
            trailing,
        }
    }

    fn set(&self, key: &str, value: &str, trailing: Option<&str>, tone: Tone) {
        set_text_if_changed(&self.key, key);
        set_text_if_changed(&self.value, value);
        for other in Tone::ALL {
            self.value.remove_css_class(other.css());
        }
        if matches!(tone, Tone::Warning | Tone::Danger) {
            self.value.add_css_class(tone.css());
        }
        set_text_if_changed(&self.trailing, trailing.unwrap_or_default());
        self.trailing.set_visible(trailing.is_some());
    }
}

fn set_text_if_changed(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_text(text);
    }
}

pub struct Sidebar {
    pub root: gtk::Box,
    area_buttons: Vec<gtk::Button>,
    pill: gtk::DrawingArea,
    pill_pos: Rc<Cell<f64>>,
    pill_anim: RefCell<Option<adw::SpringAnimation>>,
    area_stack: gtk::Stack,
    shown_area: Cell<Option<Area>>,
    rows: Vec<NavRow>,
    note: gtk::Box,
    note_label: gtk::Label,
    queue: QueueSection,
    card: ScanCard,
}

struct QueueSection {
    root: gtk::Box,
    count: gtk::Label,
    eta: gtk::Label,
    rows: gtk::Box,
}

impl Sidebar {
    pub fn new(act: Rc<dyn Fn(Action)>) -> Rc<Self> {
        let root = vbox(0);
        root.add_css_class("fileid-sidebar");

        let (switcher, area_buttons, pill, pill_pos) = area_switcher(&act);
        root.append(&switcher);

        let area_stack = gtk::Stack::builder().vhomogeneous(false).build();
        let mut rows = Vec::new();
        for area in Area::ALL {
            let list = vbox(2);
            list.set_margin_bottom(10);
            for page in area.pages() {
                let row = nav_row(page, &act);
                list.append(&row.button);
                rows.push(row);
            }
            area_stack.add_named(&list, Some(area.name()));
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&area_stack)
            .build();
        root.append(&scroller);

        let note = hbox(6);
        note.add_css_class("engine-note");
        note.set_margin_start(12);
        note.set_margin_end(12);
        note.set_margin_bottom(8);
        note.set_visible(false);
        let note_icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        note_icon.add_css_class("tone-warning");
        note_icon.set_valign(gtk::Align::Start);
        note.append(&note_icon);
        let note_label = label("", &[]);
        note_label.set_wrap(true);
        note_label.set_hexpand(true);
        note_label.set_lines(4);
        note_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        note.append(&note_label);
        let dismiss = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["tb-plain"])
            .valign(gtk::Align::Start)
            .tooltip_text("Dismiss")
            .build();
        dismiss.update_property(&[gtk::accessible::Property::Label("Dismiss")]);
        let act_dismiss = act.clone();
        dismiss.connect_clicked(move |_| act_dismiss(Action::DismissNote));
        note.append(&dismiss);
        root.append(&note);

        let queue = queue_section();
        root.append(&queue.root);
        root.append(&changes_row());

        let (frame, card) = scan_card(&act);
        root.append(&frame);

        Rc::new(Self {
            root,
            area_buttons,
            pill,
            pill_pos,
            pill_anim: RefCell::new(None),
            area_stack,
            shown_area: Cell::new(None),
            rows,
            note,
            note_label,
            queue,
            card,
        })
    }

    /// Marks `id` selected and shows its area; Settings keeps the current area.
    pub fn show_page(&self, id: &str) {
        for row in &self.rows {
            if row.id == id {
                row.button.add_css_class("active");
            } else {
                row.button.remove_css_class("active");
            }
        }
        if let Some(area) = super::page(id).and_then(|page| page.area) {
            self.show_area(area);
        }
    }

    fn show_area(&self, area: Area) {
        crate::motion::show_child(&self.area_stack, area.name());
        for (index, button) in self.area_buttons.iter().enumerate() {
            if index == area.index() {
                button.add_css_class("on");
            } else {
                button.remove_css_class("on");
            }
        }
        let to = area.index() as f64;
        match self.shown_area.replace(Some(area)) {
            Some(previous) if previous == area => return,
            None => {
                self.pill_pos.set(to);
                self.pill.queue_draw();
                return;
            }
            Some(_) => {}
        }
        let pill = self.pill.clone();
        let pos = self.pill_pos.clone();
        let from = pos.get();
        if let Some(previous) = self.pill_anim.take() {
            previous.pause();
        }
        let anim = crate::spring::animate_with(
            crate::spring::Spring::Tight,
            &self.pill,
            from,
            to,
            move |value| {
                pos.set(value);
                pill.queue_draw();
            },
        );
        self.pill_anim.replace(Some(anim));
    }

    pub fn set_note(&self, text: Option<&str>) {
        self.set_note_detail(text, None);
    }

    /// `detail` is the technical line (code, model id, raw message); it only
    /// ever appears in the tooltip.
    pub fn set_note_detail(&self, text: Option<&str>, detail: Option<&str>) {
        match text {
            Some(text) => {
                self.note_label.set_text(text);
                self.note_label
                    .set_tooltip_text(Some(detail.unwrap_or(text)));
                self.note.set_visible(true);
            }
            None => self.note.set_visible(false),
        }
    }

    /// Mac `QueueListView`: what is waiting, and the total time it will take.
    pub fn set_queue(&self, state: &fileid_engine::ipc::QueueState) {
        let jobs: Vec<(&fileid_engine::ipc::QueuedJob, bool)> = state
            .running
            .iter()
            .map(|job| (job, true))
            .chain(state.pending.iter().map(|job| (job, false)))
            .collect();
        self.queue.root.set_visible(!jobs.is_empty());
        self.queue.count.set_text(&queue_count(state.pending.len()));
        self.queue.eta.set_text(
            &state
                .total_eta_seconds
                .filter(|eta| *eta > 0.0)
                .map(super::status::format_eta)
                .unwrap_or_default(),
        );
        crate::v3::clear(&self.queue.rows);
        for (job, running) in jobs {
            self.queue.rows.append(&queue_row(job, running));
        }
    }

    pub fn update(&self, status: &Status) {
        for row in &self.rows {
            match status.badge(row.id) {
                Some((text, tone)) => {
                    row.badge.set_text(&text);
                    set_tone(&row.badge, tone);
                    row.badge.set_visible(true);
                }
                None => row.badge.set_visible(false),
            }
        }
        self.card.update(status);
    }
}

fn area_switcher(
    act: &Rc<dyn Fn(Action)>,
) -> (
    gtk::Overlay,
    Vec<gtk::Button>,
    gtk::DrawingArea,
    Rc<Cell<f64>>,
) {
    const GAP: f64 = 2.0;
    let pill_pos = Rc::new(Cell::new(0.0_f64));
    let pill = gtk::DrawingArea::builder()
        .content_height(26)
        .hexpand(true)
        .can_target(false)
        .build();
    let pos = pill_pos.clone();
    pill.set_draw_func(move |_, cr, width, height| {
        let segment = (f64::from(width) - GAP * 2.0) / 3.0;
        let x = pos.get().clamp(-0.2, 2.2) * (segment + GAP);
        rounded_rect(cr, x, 0.0, segment, f64::from(height), 6.0);
        let (r, g, b) = crate::theme::rgb::GOLD;
        cr.set_source_rgb(r, g, b);
        let _ = cr.fill();
    });
    let buttons_box = gtk::Box::builder()
        .homogeneous(true)
        .spacing(GAP as i32)
        .build();
    let mut buttons = Vec::new();
    for area in Area::ALL {
        let button = gtk::Button::builder()
            .label(area.name())
            .tooltip_text(area.tooltip())
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&format!(
            "{} pages",
            area.name()
        ))]);
        let act = act.clone();
        button.connect_clicked(move |_| act(Action::SelectArea(area)));
        buttons_box.append(&button);
        buttons.push(button);
    }
    let overlay = gtk::Overlay::builder()
        .child(&pill)
        .css_classes(["area-switcher"])
        .build();
    overlay.add_overlay(&buttons_box);
    overlay.set_measure_overlay(&buttons_box, true);
    overlay.set_margin_start(10);
    overlay.set_margin_end(10);
    overlay.set_margin_top(12);
    overlay.set_margin_bottom(10);
    (overlay, buttons, pill, pill_pos)
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    cr.close_path();
}

fn nav_row(page: &'static super::Page, act: &Rc<dyn Fn(Action)>) -> NavRow {
    let id = page.id;
    let title = page.title;
    let content = hbox(10);
    let image = gtk::Image::from_icon_name(page.icon);
    image.set_pixel_size(14);
    image.set_size_request(18, -1);
    content.append(&image);
    let name = label(title, &[]);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    content.append(&name);
    let badge = label("", &["nav-badge"]);
    badge.set_visible(false);
    content.append(&badge);
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["nav-row"])
        .tooltip_text(page.tooltip())
        .build();
    button.update_property(&[
        gtk::accessible::Property::Label(&format!("{title} page")),
        gtk::accessible::Property::Description(page.summary),
    ]);
    let act = act.clone();
    button.connect_clicked(move |_| act(Action::Navigate(id)));
    NavRow { id, button, badge }
}

fn queue_count(waiting: usize) -> String {
    format!("{waiting} waiting")
}

fn queue_icon(category: &fileid_engine::ipc::JobCategory) -> &'static str {
    match category {
        fileid_engine::ipc::JobCategory::Scan => "system-search-symbolic",
        fileid_engine::ipc::JobCategory::FaceCluster => "system-users-symbolic",
        fileid_engine::ipc::JobCategory::DeepAnalyze => "starred-symbolic",
    }
}

fn queue_section() -> QueueSection {
    let root = vbox(6);
    root.set_margin_start(14);
    root.set_margin_end(14);
    root.set_margin_bottom(10);
    root.set_visible(false);
    root.append(&crate::v3::section("Queue"));
    let head = hbox(6);
    let icon = gtk::Image::from_icon_name("view-list-symbolic");
    icon.add_css_class("tone-gold");
    icon.set_pixel_size(14);
    head.append(&icon);
    let count = label("", &["scan-title"]);
    count.set_hexpand(true);
    count.set_xalign(0.0);
    head.append(&count);
    let eta = label("", &["scan-pct", "tone-gold"]);
    head.append(&eta);
    root.append(&head);
    let rows = vbox(4);
    root.append(&rows);
    root.update_property(&[gtk::accessible::Property::Label("Queue")]);
    QueueSection {
        root,
        count,
        eta,
        rows,
    }
}

fn queue_row(job: &fileid_engine::ipc::QueuedJob, running: bool) -> gtk::Box {
    let row = hbox(6);
    let icon = gtk::Image::from_icon_name(queue_icon(&job.category));
    icon.set_pixel_size(12);
    icon.set_opacity(if running { 1.0 } else { 0.55 });
    icon.set_valign(gtk::Align::Start);
    row.append(&icon);
    let text = vbox(1);
    text.set_hexpand(true);
    let title = label(&job.title, if running { &["scan-title"] } else { &[] });
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    text.append(&title);
    let eta = job
        .eta_seconds
        .filter(|eta| *eta > 0.0)
        .map(super::status::format_eta);
    if let Some(eta) = &eta {
        let meta = crate::v3::meta(&format!("ETA {eta}"));
        meta.set_xalign(0.0);
        text.append(&meta);
    }
    row.append(&text);
    let state = if running { "Running" } else { "Queued" };
    row.update_property(&[gtk::accessible::Property::Label(&format!(
        "{state}: {}{}",
        job.title,
        eta.map(|eta| format!(", {eta} remaining"))
            .unwrap_or_default()
    ))]);
    row
}

fn changes_row() -> gtk::Button {
    let content = hbox(8);
    let image = gtk::Image::from_icon_name("document-open-recent-symbolic");
    image.set_pixel_size(14);
    content.append(&image);
    let name = label("Recent changes", &[]);
    name.set_hexpand(true);
    name.set_xalign(0.0);
    content.append(&name);
    let badge = label("0", &["nav-badge", "tone-gold"]);
    badge.set_visible(false);
    content.append(&badge);
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["nav-row"])
        .margin_start(4)
        .margin_end(4)
        .tooltip_text("Review and undo changes made this session")
        .build();
    button.update_property(&[gtk::accessible::Property::Label("Recent changes")]);
    button.set_visible(false);
    let shown = button.clone();
    button.connect_clicked(super::changes_sheet::present);
    // Hidden until the first change lands so a fresh session stays uncluttered.
    let badge_for_listener = badge.clone();
    crate::changes::subscribe(Rc::new(move || {
        let pending = crate::changes::pending_count();
        badge_for_listener.set_text(&pending.to_string());
        badge_for_listener.set_visible(pending > 0);
        shown.set_visible(crate::changes::count() > 0);
    }));
    button
}

fn icon_button(icon: &str, text: &str, classes: &[&str]) -> (gtk::Button, adw::ButtonContent) {
    let content = adw::ButtonContent::builder()
        .icon_name(icon)
        .label(text)
        .build();
    let button = gtk::Button::builder().child(&content).build();
    for class in classes {
        button.add_css_class(class);
    }
    (button, content)
}

fn scan_card(act: &Rc<dyn Fn(Action)>) -> (gtk::Box, ScanCard) {
    let frame = vbox(0);
    frame.add_css_class("scan-card");
    frame.set_margin_start(10);
    frame.set_margin_end(10);
    frame.set_margin_bottom(10);
    // Not homogeneous: the hidden scan page would otherwise set the sidebar's width.
    let stack = gtk::Stack::builder()
        .vhomogeneous(false)
        .hhomogeneous(false)
        .build();
    frame.append(&stack);

    let pick = vbox(8);
    pick.append(&label("Start with a folder", &["scan-title"]));
    let (pick_button, _) = icon_button("folder-new-symbolic", "Choose folder…", &["secondary"]);
    pick_button.set_halign(gtk::Align::Start);
    pick_button.set_tooltip_text(Some("Choose a folder to scan (Ctrl+O)"));
    let act_pick = act.clone();
    pick_button.connect_clicked(move |_| act_pick(Action::PickFolder));
    pick.append(&pick_button);
    let hint = label("Or drag a folder onto this window.", &["scan-sub"]);
    hint.set_wrap(true);
    pick.append(&hint);
    stack.add_named(&pick, Some("pick"));

    let pipeline = vbox(8);
    let head = hbox(8);
    let title = label("", &["scan-title"]);
    title.set_hexpand(true);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    head.append(&title);
    let pct = label("0%", &["scan-pct"]);
    head.append(&pct);
    pipeline.append(&head);
    let bar = GrainBar::new(false);
    pipeline.append(&bar.bar);
    let segments_box = gtk::Box::builder().homogeneous(true).spacing(4).build();
    let segments: Vec<gtk::Box> = STAGES
        .iter()
        .map(|_| {
            let segment = gtk::Box::builder()
                .css_classes(["step-seg"])
                .valign(gtk::Align::Center)
                .build();
            segments_box.append(&segment);
            segment
        })
        .collect();
    pipeline.append(&segments_box);
    let step_row = hbox(4);
    let step = label("", &["scan-step"]);
    step.set_hexpand(true);
    step.set_ellipsize(gtk::pango::EllipsizeMode::End);
    step_row.append(&step);
    let details_toggle = gtk::Button::builder()
        .icon_name("pan-down-symbolic")
        .css_classes(["tb-plain"])
        .tooltip_text("Show scan details")
        .visible(false)
        .build();
    details_toggle.update_property(&[gtk::accessible::Property::Label("Scan details")]);
    step_row.append(&details_toggle);
    pipeline.append(&step_row);
    let sub = label("", &["scan-sub"]);
    sub.set_wrap(true);
    sub.set_lines(2);
    sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    pipeline.append(&sub);
    let next_content = hbox(4);
    next_content.append(&gtk::Label::new(Some("Next: describe files")));
    let next_arrow = gtk::Image::from_icon_name("go-next-symbolic");
    next_arrow.set_pixel_size(10);
    next_content.append(&next_arrow);
    let next_step = gtk::Button::builder()
        .child(&next_content)
        .css_classes(["next-step"])
        .halign(gtk::Align::Start)
        .tooltip_text("Optional: write a description and a clearer name for each file")
        .visible(false)
        .build();
    let act_next = act.clone();
    next_step.connect_clicked(move |_| act_next(Action::Navigate("deep-analyze")));
    pipeline.append(&next_step);
    let stats = vbox(4);
    stats.add_css_class("scan-stats");
    let details = crate::motion::SpringRevealer::with_child(crate::motion::Slide::Down, &stats);
    pipeline.append(&details);
    details_toggle.connect_clicked(glib::clone!(
        #[weak]
        details,
        #[weak]
        stats,
        move |toggle| {
            let open = !details.reveals_child();
            details.set_reveal_child(open);
            sync_details_toggle(toggle, open);
            if open {
                let target = stats.clone();
                let _ = crate::spring::animate(&stats, 0.0, 1.0, move |v| {
                    target.set_opacity(v.clamp(0.0, 1.0))
                });
            }
        }
    ));

    let controls = hbox(6);
    let (scan, scan_content) = icon_button(
        "media-playback-start-symbolic",
        "Scan",
        &["gold-button", "compact"],
    );
    scan.set_tooltip_text(Some(
        "Read every file in this folder (Ctrl+R). Nothing is moved or changed.",
    ));
    let (rescan, rescan_content) = icon_button("view-refresh-symbolic", "Rescan", &["secondary"]);
    let (pause, _) = icon_button("media-playback-pause-symbolic", "Pause", &["secondary"]);
    let (resume, _) = icon_button(
        "media-playback-start-symbolic",
        "Resume",
        &["gold-button", "compact"],
    );
    let cancel = gtk::Button::builder()
        .label("Stop")
        .css_classes(["ghost"])
        .tooltip_text("Stop scanning. Scan again later to pick up where it left off.")
        .build();
    for (button, action) in [
        (&scan, Action::StartScan),
        (&rescan, Action::StartScan),
        (&pause, Action::PauseScan),
        (&resume, Action::ResumeScan),
        (&cancel, Action::CancelScan),
    ] {
        let act = act.clone();
        button.connect_clicked(move |_| act(action.clone()));
        controls.append(button);
    }
    controls.append(&spacer());
    pipeline.append(&controls);
    stack.add_named(&pipeline, Some("pipeline"));

    let card = ScanCard {
        stack,
        title,
        pct,
        bar,
        segments,
        step,
        details_toggle,
        sub,
        next_step,
        details,
        stats,
        stat_rows: RefCell::default(),
        scan,
        scan_content,
        rescan,
        rescan_content,
        pick_button,
        pause,
        resume,
        cancel,
    };
    (frame, card)
}

impl ScanCard {
    fn update(&self, status: &Status) {
        let controls = status.controls();
        if controls == ScanControls::PickFolder {
            if status.total_files > 0 {
                self.pick_button.remove_css_class("secondary");
                self.pick_button.add_css_class("gold-button");
                self.pick_button.add_css_class("compact");
            } else {
                self.pick_button.remove_css_class("gold-button");
                self.pick_button.remove_css_class("compact");
                self.pick_button.add_css_class("secondary");
            }
            crate::motion::show_child(&self.stack, "pick");
            return;
        }
        crate::motion::show_child(&self.stack, "pipeline");
        let p = status.pipeline();
        self.title.set_text(&p.title);
        self.pct.set_text(&super::status::percent(p.fraction));
        self.pct.set_visible(p.fraction > 0.0);
        set_tone(&self.pct, p.accent);
        self.bar.set(p.fraction, p.bar);
        for (index, segment) in self.segments.iter().enumerate() {
            segment.remove_css_class("past");
            segment.remove_css_class("current");
            if index < p.stage {
                segment.add_css_class("past");
            } else if index == p.stage {
                segment.add_css_class("current");
                set_tone(segment, p.stage_tone);
            }
        }
        self.step
            .set_text(&format!("Step {} of 5 · {}", p.stage + 1, STAGES[p.stage]));
        self.sub.set_text(&p.sub);
        self.next_step.set_visible(status.shows_next_step());

        let rows = status.stats();
        self.details_toggle.set_visible(!rows.is_empty());
        if rows.is_empty() {
            self.details.set_reveal_child(false);
            sync_details_toggle(&self.details_toggle, false);
        }
        // Rows are kept and retexted: this runs for every progress update.
        let mut shown = self.stat_rows.borrow_mut();
        while shown.len() > rows.len() {
            if let Some(row) = shown.pop() {
                self.stats.remove(&row.root);
            }
        }
        while shown.len() < rows.len() {
            let row = StatRow::new();
            self.stats.append(&row.root);
            shown.push(row);
        }
        for (row, (key, value, trailing, tone)) in shown.iter().zip(rows) {
            row.set(key, &value, trailing.as_deref(), tone);
        }
        drop(shown);

        let can_start = status.can_start();
        let running = matches!(controls, ScanControls::Running { .. });
        let paused = matches!(controls, ScanControls::Running { paused: true });
        self.scan.set_visible(controls == ScanControls::Scan);
        self.scan.set_sensitive(can_start);
        let folder = status.folder.as_deref().unwrap_or("folder");
        self.scan_content.set_label(&format!("Scan {folder}"));
        self.scan.set_tooltip_text(Some(if status.engine_ready {
            "Read every file in this folder (Ctrl+R). Nothing is moved or changed."
        } else {
            "FileID is still getting ready. Try again in a moment."
        }));
        self.rescan.set_visible(controls == ScanControls::Rescan);
        self.rescan.set_sensitive(can_start);
        self.rescan_content.set_label(if status.stopped() {
            "Scan again"
        } else {
            "Rescan"
        });
        self.rescan.set_tooltip_text(Some(&if status.deep_running {
            "Wait for the current work to finish, then rescan.".to_owned()
        } else {
            format!("Look for new or changed files in {folder}. Files already read are skipped.")
        }));
        self.pause.set_visible(running && !paused);
        self.resume.set_visible(paused);
        self.cancel.set_visible(running);
        for button in [&self.pause, &self.resume, &self.cancel] {
            button.set_sensitive(status.engine_ready);
        }
    }
}

fn sync_details_toggle(toggle: &gtk::Button, open: bool) {
    toggle.set_icon_name(if open {
        "pan-up-symbolic"
    } else {
        "pan-down-symbolic"
    });
    toggle.set_tooltip_text(Some(if open {
        "Hide scan details"
    } else {
        "Show scan details"
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn the_sidebar_never_asks_for_more_than_its_fixed_width() {
        if !crate::display_test::init() {
            return;
        }
        crate::theme::install();
        let sidebar = Sidebar::new(Rc::new(|_| {}));
        let (minimum, _, _, _) = sidebar.root.measure(gtk::Orientation::Horizontal, -1);
        assert!(minimum <= 232, "the sidebar asks for {minimum} px");
    }
}
