// Restructure page. Nothing moves until Move is confirmed.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use fileid_engine::ipc::{
    ApplyRestructurePayload, CommandPayload, Empty, PlanRestructurePayload, RestructureApplyResult,
    RestructureMove, RestructurePlan, UndoRestructurePayload,
};

use super::restructure_map::{Drill, MapView};
use super::restructure_map_layout::{Hover, HoverBus, MapItem};
use super::restructure_model::*;
use crate::engine_client::{EngineClient, EngineState};
use crate::shell::status::Tone;
use crate::v3;

const INLINE_ROWS: usize = 50;
const SEE_ALL_AFTER: usize = 30;

/// What the Review sheet lists.
#[derive(Clone, Debug, PartialEq)]
enum ReviewFilter {
    All,
    Group(Outcome),
    Drill(Drill),
}

impl ReviewFilter {
    fn title(&self) -> String {
        match self {
            ReviewFilter::All => "All moves".into(),
            ReviewFilter::Group(Outcome::Tidy) => "Tidying".into(),
            ReviewFilter::Group(Outcome::Reorganize) => "Reorganizing".into(),
            ReviewFilter::Drill(Drill::Source(folder)) => format!("From {}", v3::file_name(folder)),
            ReviewFilter::Drill(Drill::Bucket(bucket)) => format!("To {bucket}"),
            ReviewFilter::Drill(Drill::Sources(_)) => "Other folders".into(),
            ReviewFilter::Drill(Drill::Buckets(_)) => "Other new folders".into(),
        }
    }

    fn keeps(&self, movement: &RestructureMove, root: &str) -> bool {
        let folder = || v3::parent_name(&movement.source);
        match self {
            ReviewFilter::All => true,
            ReviewFilter::Group(group) => outcome(movement) == *group,
            ReviewFilter::Drill(Drill::Source(source)) => folder() == *source,
            ReviewFilter::Drill(Drill::Bucket(target)) => bucket(movement, root) == *target,
            ReviewFilter::Drill(Drill::Sources(sources)) => sources.contains(&folder()),
            ReviewFilter::Drill(Drill::Buckets(targets)) => {
                targets.contains(&bucket(movement, root))
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Planning,
    Applying,
    Undoing,
}

struct StepCell {
    number: usize,
    root: gtk::Box,
    badge: gtk::Label,
    title: gtk::Label,
    detail: gtk::Label,
}

struct Ui {
    engine: Rc<RefCell<EngineClient>>,
    root: RefCell<Option<String>>,
    plan: RefCell<Option<RestructurePlan>>,
    selected: RefCell<Vec<bool>>,
    skipped: RefCell<HashSet<Outcome>>,
    expanded: RefCell<Option<Outcome>>,
    operation: Cell<Option<Operation>>,
    stopping: Cell<bool>,
    refused_apply: Cell<bool>,
    read_only_gate: RefCell<crate::read_only_gate::ReadOnlyGate>,
    moved: Cell<bool>,
    /// Recent changes lines: the last move that can be put back, and the one being put back.
    apply_entry: Cell<Option<u64>>,
    undoing_entry: Cell<Option<u64>>,
    library: RefCell<Library>,
    cells: [StepCell; 3],
    plan_button: gtk::Button,
    plan_again: gtk::Button,
    planning_bar: gtk::ProgressBar,
    review_button: gtk::Button,
    move_button: gtk::Button,
    moving_bar: gtk::ProgressBar,
    cancel_button: gtk::Button,
    undo_button: gtk::Button,
    folder: gtk::Label,
    notice: gtk::Box,
    notice_title: gtk::Label,
    notice_body: gtk::Label,
    metrics: gtk::Box,
    metric_values: [gtk::Label; 3],
    metric_hints: [gtk::Label; 3],
    clip_notice: gtk::Box,
    clip_title: gtk::Label,
    clip_body: gtk::Label,
    clip_button: gtk::Button,
    recommendations: v3::Panel,
    staying: gtk::Box,
    staying_header: gtk::Button,
    staying_meta: gtk::Label,
    staying_chevron: gtk::Image,
    staying_list: crate::motion::SpringRevealer,
    staying_rows: gtk::Box,
    bus: Rc<HoverBus>,
    map: Rc<MapView>,
}

fn step_cell(index: usize, title: &str) -> StepCell {
    let root = v3::vbox(8);
    root.add_css_class("v3-step");
    root.set_hexpand(true);
    let head = v3::hbox(8);
    let badge = v3::label(&(index + 1).to_string(), &["v3-step-badge"]);
    badge.set_xalign(0.5);
    badge.set_valign(gtk::Align::Center);
    head.append(&badge);
    let title = v3::label(title, &["v3-step-title"]);
    head.append(&title);
    root.append(&head);
    let detail = v3::wrapped("", &["v3-meta"]);
    detail.set_lines(2);
    detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
    root.append(&detail);
    StepCell {
        number: index + 1,
        root,
        badge,
        title,
        detail,
    }
}

fn notice(tone: Tone) -> (gtk::Box, gtk::Label, gtk::Label) {
    let root = v3::vbox(4);
    root.add_css_class("v3-notice");
    root.add_css_class(tone.css());
    let title = v3::label("", &["v3-step-title"]);
    let body = v3::wrapped("", &["v3-body-125"]);
    root.append(&title);
    root.append(&body);
    (root, title, body)
}

pub fn build_restructure_tab(engine: Rc<RefCell<EngineClient>>) -> gtk::Widget {
    let strip_outer = v3::vbox(0);
    strip_outer.add_css_class("v3-strip");
    let strip = gtk::Box::builder()
        .homogeneous(true)
        .css_classes(["v3-panel"])
        .build();
    let cells = [
        step_cell(0, "Preview"),
        step_cell(1, "Review"),
        step_cell(2, "Move"),
    ];
    let preview_actions = v3::hbox(8);
    preview_actions.add_css_class("v3-toggle-row");
    let plan_button = v3::primary("Suggest a layout", true);
    plan_button.set_tooltip_text(Some("Work out a new plan from the files as they are now"));
    let plan_again = v3::ghost("Suggest again");
    plan_again.set_tooltip_text(Some("Work out a new plan from the files as they are now"));
    let planning_bar = v3::busy_bar(160);
    preview_actions.append(&plan_button);
    preview_actions.append(&plan_again);
    preview_actions.append(&planning_bar);
    cells[0].root.append(&preview_actions);
    let review_actions = v3::hbox(8);
    review_actions.add_css_class("v3-toggle-row");
    let review_button = v3::ghost("Review all moves");
    review_actions.append(&review_button);
    cells[1].root.append(&review_actions);
    let move_actions = v3::hbox(8);
    move_actions.add_css_class("v3-toggle-row");
    let move_button = v3::primary("Move files", true);
    let moving_bar = v3::busy_bar(120);
    let cancel_button = v3::danger("Cancel");
    cancel_button.set_visible(false);
    let undo_button = v3::accent("↺ Undo move", Tone::Gold, false);
    undo_button.set_visible(false);
    move_actions.append(&move_button);
    move_actions.append(&moving_bar);
    move_actions.append(&cancel_button);
    move_actions.append(&undo_button);
    cells[2].root.append(&move_actions);
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            cell.root.add_css_class("v3-divided");
        }
        strip.append(&cell.root);
    }
    strip_outer.append(&strip);

    let content = v3::vbox(16);
    content.add_css_class("v3-page-pad");
    let intro = v3::vbox(4);
    intro.append(&v3::wrapped(
        "FileID keeps your well-named folders and suggests a tidier home for everything else. Nothing moves until you press Move.",
        &["v3-body", "tone-text2"],
    ));
    let folder_row = v3::hbox(8);
    let folder = v3::mono("Choose and scan a folder first.", "s11");
    folder.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    folder.add_css_class("tone-muted");
    folder.set_hexpand(true);
    folder_row.append(&folder);
    let change_folder = v3::ghost("Change folder…");
    folder_row.append(&change_folder);
    intro.append(&folder_row);
    content.append(&intro);
    let (notice_box, notice_title, notice_body) = notice(Tone::Done);
    notice_box.set_visible(false);
    content.append(&notice_box);

    let metrics = gtk::Box::builder()
        .homogeneous(true)
        .css_classes(["v3-panel"])
        .visible(false)
        .build();
    let metric = |label: &str, tone: Tone| -> (gtk::Box, gtk::Label, gtk::Label) {
        let cell = v3::vbox(4);
        cell.add_css_class("v3-metric");
        let head = v3::hbox(6);
        head.append(&v3::dot(tone.css()));
        head.append(&v3::label(label, &["v3-meta"]));
        cell.append(&head);
        let value = v3::mono("0", "s20");
        value.add_css_class("numeric");
        cell.append(&value);
        let hint = v3::label("", &["v3-meta-115"]);
        cell.append(&hint);
        (cell, value, hint)
    };
    let (keep_cell, keep_value, keep_hint) = metric("Staying put", Tone::Done);
    let (tidy_cell, tidy_value, tidy_hint) = metric("Tidying", Tone::Warning);
    let (reorg_cell, reorg_value, reorg_hint) = metric("Reorganizing", Tone::Gold);
    tidy_cell.add_css_class("v3-divided");
    reorg_cell.add_css_class("v3-divided");
    metrics.append(&keep_cell);
    metrics.append(&tidy_cell);
    metrics.append(&reorg_cell);
    content.append(&metrics);

    let (clip_notice, clip_title, clip_body) = notice(Tone::Warning);
    clip_title.set_text("Sorting by date only");
    let clip_button = v3::accent("Rescan", Tone::Warning, false);
    clip_button.set_halign(gtk::Align::Start);
    clip_notice.append(&clip_button);
    clip_notice.set_visible(false);
    content.append(&clip_notice);

    let bus = Rc::new(HoverBus::default());
    let drill_target: Rc<RefCell<std::rc::Weak<Ui>>> = Rc::new(RefCell::new(std::rc::Weak::new()));
    let drill_slot = drill_target.clone();
    let map = MapView::new(
        bus.clone(),
        Rc::new(move |drill| {
            let ui = drill_slot.borrow().upgrade();
            if let Some(ui) = ui {
                let anchor = ui.map.root.clone();
                ui.open_review(&anchor, ReviewFilter::Drill(drill));
            }
        }),
    );
    map.root.set_visible(false);
    content.append(&map.root);

    let recommendations = v3::panel("Suggestions");
    recommendations
        .trailing
        .append(&v3::meta("Skip a group to leave it out of the move"));
    recommendations.root.set_visible(false);
    content.append(&recommendations.root);

    let staying = v3::vbox(0);
    staying.add_css_class("v3-panel");
    staying.set_visible(false);
    let staying_head = v3::hbox(8);
    let staying_chevron = gtk::Image::from_icon_name("pan-end-symbolic");
    staying_head.append(&staying_chevron);
    let staying_title = v3::section("Staying put");
    staying_title.set_hexpand(true);
    staying_head.append(&staying_title);
    let staying_meta = v3::meta("");
    staying_head.append(&staying_meta);
    let staying_header = gtk::Button::builder()
        .child(&staying_head)
        .css_classes(["v3-staying-header"])
        .build();
    staying_header.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
    staying.append(&staying_header);
    let staying_rows = v3::vbox(0);
    let staying_list =
        crate::motion::SpringRevealer::with_child(crate::motion::Slide::Down, &staying_rows);
    staying.append(&staying_list);
    content.append(&staying);

    let scroll = v3::scroller(&content);
    let page = v3::vbox(0);
    page.add_css_class("fileid-tab");
    page.append(&strip_outer);
    page.append(&scroll);

    let ui = Rc::new(Ui {
        engine,
        root: RefCell::new(
            crate::app_settings::last_folder().map(|path| path.to_string_lossy().into_owned()),
        ),
        plan: RefCell::new(None),
        selected: RefCell::new(Vec::new()),
        skipped: RefCell::new(HashSet::new()),
        expanded: RefCell::new(None),
        operation: Cell::new(None),
        stopping: Cell::new(false),
        refused_apply: Cell::new(false),
        read_only_gate: RefCell::new(Default::default()),
        moved: Cell::new(false),
        apply_entry: Cell::new(None),
        undoing_entry: Cell::new(None),
        library: RefCell::new(Library::default()),
        cells,
        plan_button,
        plan_again,
        planning_bar,
        review_button,
        move_button,
        moving_bar,
        cancel_button,
        undo_button,
        folder,
        notice: notice_box,
        notice_title,
        notice_body,
        metrics,
        metric_values: [keep_value, tidy_value, reorg_value],
        metric_hints: [keep_hint, tidy_hint, reorg_hint],
        clip_notice,
        clip_title,
        clip_body,
        clip_button,
        recommendations,
        staying,
        staying_header,
        staying_meta,
        staying_chevron,
        staying_list,
        staying_rows,
        bus,
        map,
    });
    drill_target.replace(Rc::downgrade(&ui));
    if let Some(root) = ui.root.borrow().clone() {
        ui.set_folder_label(&root);
    }
    wire(&ui, &change_folder);
    ui.refresh();
    page.upcast()
}

impl Ui {
    fn use_folder(self: &Rc<Self>, root: &str) {
        self.root.replace(Some(root.to_owned()));
        self.set_folder_label(root);
        self.plan.replace(None);
        self.moved.set(false);
        self.notice.set_visible(false);
        self.render_plan();
        self.refresh();
    }

    /// The page is built at launch, often before the first folder is chosen; it
    /// follows the folder picked elsewhere unless it is busy with its own plan.
    fn follow_last_folder(self: &Rc<Self>) {
        let Some(path) = crate::app_settings::last_folder() else {
            return;
        };
        let root = path.to_string_lossy();
        if self.operation.get().is_none() && self.root.borrow().as_deref() != Some(&*root) {
            self.use_folder(&root);
        }
    }

    fn set_folder_label(&self, root: &str) {
        self.folder.set_text(root);
        self.folder.set_tooltip_text(Some(root));
        self.folder
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Library folder {root}"
            ))]);
    }

    fn moves(&self) -> Vec<RestructureMove> {
        self.plan
            .borrow()
            .as_ref()
            .map(|plan| plan.moves.clone())
            .unwrap_or_default()
    }

    /// Selected moves outside skipped groups: what Move applies.
    fn chosen(&self) -> Vec<RestructureMove> {
        let skipped = self.skipped.borrow();
        let selected = self.selected.borrow();
        self.moves()
            .into_iter()
            .enumerate()
            .filter(|(index, movement)| {
                selected.get(*index).copied().unwrap_or(false)
                    && !skipped.contains(&outcome(movement))
            })
            .map(|(_, movement)| movement)
            .collect()
    }

    fn progress(&self) -> Progress {
        Progress {
            planning: self.operation.get() == Some(Operation::Planning),
            has_plan: self
                .plan
                .borrow()
                .as_ref()
                .is_some_and(|plan| !plan.moves.is_empty()),
            selected: self.chosen().len(),
            moving: self.operation.get() == Some(Operation::Applying),
            moved: self.moved.get(),
        }
    }

    fn set_notice(&self, tone: Tone, title: &str, body: &str) {
        for other in Tone::ALL {
            self.notice.remove_css_class(other.css());
        }
        self.notice.add_css_class(tone.css());
        self.notice_title.set_text(title);
        self.notice_body.set_text(body);
        self.notice_body.set_tooltip_text(None);
        self.notice.set_visible(true);
    }

    fn refresh(&self) {
        let progress = self.progress();
        let states = steps(progress);
        let moves = self.moves();
        let sources: HashSet<String> = moves.iter().map(|m| v3::parent_name(&m.source)).collect();
        let buckets: HashSet<String> = moves
            .iter()
            .map(|m| bucket(m, self.root.borrow().as_deref().unwrap_or("")))
            .collect();
        let details = [
            if progress.has_plan {
                format!(
                    "{} to move · {} → {}",
                    plural(moves.len(), "file"),
                    plural(sources.len(), "folder"),
                    plural(buckets.len(), "folder")
                )
            } else if progress.planning {
                "Reading every folder and choosing a home for each file…".to_owned()
            } else {
                "FileID suggests a tidier layout for this folder. Nothing moves yet.".to_owned()
            },
            if progress.has_plan {
                format!(
                    "{} of {} chosen",
                    plural(progress.selected, "file"),
                    crate::shell::grouped(moves.len() as u64)
                )
            } else {
                "Check where each file would go.".to_owned()
            },
            if self.moved.get() {
                "Files were moved. Undo move puts them back.".to_owned()
            } else {
                "Moves the chosen files into their new folders.".to_owned()
            },
        ];
        for ((cell, state), detail) in self.cells.iter().zip(states).zip(details) {
            for class in ["current", "done"] {
                cell.root.remove_css_class(class);
                cell.badge.remove_css_class(class);
            }
            cell.title.remove_css_class("upcoming");
            match state {
                StepState::Current => {
                    cell.root.add_css_class("current");
                    cell.badge.add_css_class("current");
                }
                StepState::Done => cell.badge.add_css_class("done"),
                StepState::Upcoming => cell.title.add_css_class("upcoming"),
            }
            cell.badge.set_text(&if state == StepState::Done {
                "✓".to_owned()
            } else {
                cell.number.to_string()
            });
            let state_word = match state {
                StepState::Done => "done",
                StepState::Current => "current",
                StepState::Upcoming => "not started",
            };
            cell.root.update_property(&[
                gtk::accessible::Property::Label(&format!(
                    "Step {} of 3, {}, {state_word}",
                    cell.number,
                    cell.title.text()
                )),
                gtk::accessible::Property::Description(&detail),
            ]);
            cell.detail.set_text(&detail);
        }
        let busy = self.operation.get().is_some();
        let has_root = self.root.borrow().is_some();
        self.plan_button.set_visible(!progress.has_plan);
        self.plan_button.set_sensitive(has_root && !busy);
        self.plan_again.set_visible(progress.has_plan);
        self.plan_again.set_sensitive(has_root && !busy);
        let plan_tip = if !has_root {
            "Choose a folder first"
        } else if progress.moving {
            "Wait for the move to finish"
        } else {
            "Work out a new plan from the files as they are now"
        };
        self.plan_button.set_tooltip_text(Some(plan_tip));
        self.plan_again.set_tooltip_text(Some(plan_tip));
        self.planning_bar.set_visible(progress.planning);
        self.review_button.set_sensitive(progress.has_plan && !busy);
        let count = progress.selected;
        let chosen = self.chosen();
        let root_borrow = self.root.borrow();
        let ro_reason = {
            let gate = self.read_only_gate.borrow();
            if !chosen.is_empty() {
                gate.reason_if_all(chosen.iter().map(|m| m.source.as_str()))
            } else {
                root_borrow
                    .as_deref()
                    .and_then(|root| gate.reason_if_all([root]))
            }
        };
        drop(root_borrow);
        self.move_button
            .set_label(&format!("Move {}", plural(count, "file")));
        self.move_button
            .set_visible(!progress.moving && !self.moved.get());
        self.move_button
            .set_sensitive(count > 0 && !busy && ro_reason.is_none());
        self.move_button
            .set_tooltip_text(Some(ro_reason.as_deref().unwrap_or(if count == 0 {
                "Choose at least one file to move first"
            } else {
                "Move the chosen files into their new folders. You confirm first, and you can undo."
            })));
        self.moving_bar.set_visible(progress.moving);
        self.cancel_button.set_visible(progress.moving);
        self.cancel_button.set_label(if self.stopping.get() {
            "Stopping…"
        } else {
            "Cancel"
        });
        self.cancel_button.set_sensitive(!self.stopping.get());
        self.undo_button
            .set_visible(self.moved.get() && !progress.moving);
        self.undo_button.set_sensitive(!busy);
    }

    fn render_plan(self: &Rc<Self>) {
        let plan = self.plan.borrow().clone();
        let Some(plan) = plan else {
            self.metrics.set_visible(false);
            self.recommendations.root.set_visible(false);
            self.map.root.set_visible(false);
            self.staying.set_visible(false);
            return;
        };
        let moves = &plan.moves;
        let tidy = moves.iter().filter(|m| outcome(m) == Outcome::Tidy).count();
        let reorganize = moves.len() - tidy;
        let total_moves = plan.total_moves.unwrap_or(moves.len() as u64);
        let counts = plan.folder_classifications.clone();
        let (anchors, mixed, junk) = counts.map_or((0, 0, 0), |c| {
            (c.anchor_folders, c.mixed_folders, c.junk_folders)
        });
        let library = self.library.borrow().clone();
        let staying = library.indexed.saturating_sub(total_moves);
        self.metric_values[0].set_text(&crate::shell::grouped(staying));
        self.metric_values[1].set_text(&crate::shell::grouped(tidy as u64));
        self.metric_values[2].set_text(&crate::shell::grouped(reorganize as u64));
        self.metric_hints[0].set_text(&plural(anchors as usize, "kept folder"));
        self.metric_hints[1].set_text(&plural(mixed as usize, "mixed folder"));
        self.metric_hints[2].set_text(&plural(junk as usize, "generic folder"));
        self.metrics.set_visible(true);

        v3::clear(&self.recommendations.body);
        if anchors > 0 {
            self.recommendations.body.append(&self.recommendation(
                None,
                "folder-symbolic",
                Tone::Done,
                &format!("Keep {} as they are", plural(anchors as usize, "folder")),
                &format!(
                    "Clear names and matching contents. {} stay exactly where they are.",
                    plural(staying as usize, "file")
                ),
                staying as usize,
                anchors as usize,
            ));
        }
        if tidy > 0 {
            self.recommendations.body.append(&self.recommendation(
                Some(Outcome::Tidy),
                "edit-select-all-symbolic",
                Tone::Warning,
                &format!("Tidy {}: move {}", plural(mixed.max(1) as usize, "folder"), plural(tidy, "misplaced file")),
                "Mostly organized folders with a few files that don't fit. The folder stays; the misplaced files move to where they belong.",
                tidy,
                mixed as usize,
            ));
        }
        if reorganize > 0 {
            self.recommendations.body.append(&self.recommendation(
                Some(Outcome::Reorganize),
                "view-sort-ascending-symbolic",
                Tone::Gold,
                &format!("Reorganize {}: sort {}", plural(junk.max(1) as usize, "folder"), plural(reorganize, "file")),
                "Folders with generic names like \u{201c}Untitled\u{201d} or \u{201c}Camera Roll\u{201d}. Their files are sorted into People, Places, Documents, events or Photos by year.",
                reorganize,
                junk as usize,
            ));
        }
        self.recommendations
            .root
            .set_visible(self.recommendations.body.first_child().is_some());
        let root = self.root.borrow().clone().unwrap_or_default();
        let items: Vec<MapItem> = moves
            .iter()
            .map(|m| MapItem {
                source_folder: v3::parent_name(&m.source),
                bucket: bucket(m, &root),
                outcome: outcome(m),
            })
            .collect();
        self.map.set_data(items, library.staying.clone());
        self.render_staying();
    }

    #[allow(clippy::too_many_arguments)]
    fn recommendation(
        self: &Rc<Self>,
        group: Option<Outcome>,
        icon: &str,
        tone: Tone,
        headline: &str,
        body: &str,
        files: usize,
        folders: usize,
    ) -> gtk::Box {
        let outer = v3::vbox(0);
        outer.add_css_class("v3-soft-row");
        let row = v3::hbox(12);
        row.add_css_class("v3-rec");
        if let Some(group) = group {
            self.bus.track(&row, Hover::Outcome(group), move |hover| {
                *hover == Hover::Outcome(group)
            });
        }
        let skipped = group.is_some_and(|g| self.skipped.borrow().contains(&g));
        if skipped {
            row.add_css_class("skipped");
        }
        let tile = gtk::Box::builder()
            .css_classes(["v3-icon-tile", tone.css()])
            .valign(gtk::Align::Start)
            .build();
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(13);
        glyph.set_hexpand(true);
        glyph.set_vexpand(true);
        tile.append(&glyph);
        row.append(&tile);
        let text = v3::vbox(6);
        text.set_hexpand(true);
        text.append(&v3::wrapped(headline, &["v3-step-title"]));
        text.append(&v3::wrapped(body, &["v3-body-125"]));
        if let Some(group) = group {
            let actions = v3::hbox(8);
            let expanded = *self.expanded.borrow() == Some(group);
            let toggle = v3::secondary(
                if expanded {
                    "Hide files ▾"
                } else {
                    "Review files ▸"
                },
                false,
            );
            toggle.update_state(&[gtk::accessible::State::Expanded(Some(expanded))]);
            let weak = Rc::downgrade(self);
            toggle.connect_clicked(move |_| {
                let Some(ui) = weak.upgrade() else { return };
                let next = if *ui.expanded.borrow() == Some(group) {
                    None
                } else {
                    Some(group)
                };
                ui.expanded.replace(next);
                ui.render_plan();
            });
            actions.append(&toggle);
            let skip = if skipped {
                v3::accent("Include", tone, false)
            } else {
                v3::ghost("Skip these")
            };
            let weak = Rc::downgrade(self);
            skip.connect_clicked(move |_| {
                let Some(ui) = weak.upgrade() else { return };
                {
                    let mut set = ui.skipped.borrow_mut();
                    if !set.remove(&group) {
                        set.insert(group);
                    }
                }
                ui.render_plan();
                ui.refresh();
            });
            actions.append(&skip);
            text.append(&actions);
        }
        row.append(&text);
        let counts = v3::vbox(2);
        counts.set_valign(gtk::Align::Start);
        let count = v3::mono(&crate::shell::grouped(files as u64), "s20");
        count.add_css_class(tone.css());
        count.set_xalign(1.0);
        counts.append(&count);
        let folders_label = v3::label(&plural(folders, "folder"), &["v3-meta-115"]);
        folders_label.set_xalign(1.0);
        counts.append(&folders_label);
        row.append(&counts);
        outer.append(&row);
        if let Some(group) = group.filter(|g| *self.expanded.borrow() == Some(*g)) {
            outer.append(&self.inline_files(group));
        }
        outer
    }

    /// The group's files by destination bucket: 50 rows inline, then
    /// "+ N more" and "See all" for the drill-down.
    fn inline_files(self: &Rc<Self>, group: Outcome) -> gtk::Box {
        let list = v3::vbox(10);
        list.add_css_class("v3-expanded");
        list.add_css_class("v3-panel-pad");
        let root = self.root.borrow().clone().unwrap_or_default();
        let moves = self.moves();
        let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, movement) in moves
            .iter()
            .enumerate()
            .filter(|(_, m)| outcome(m) == group)
        {
            buckets
                .entry(bucket(movement, &root))
                .or_default()
                .push(index);
        }
        let total: usize = buckets.values().map(Vec::len).sum();
        let mut shown = 0;
        for (name, indices) in &buckets {
            if shown >= INLINE_ROWS {
                break;
            }
            let take = (INLINE_ROWS - shown).min(indices.len());
            list.append(&self.bucket_section(name, &indices[..take], indices));
            shown += take;
        }
        if total > shown {
            list.append(&v3::meta(&format!(
                "+ {} more",
                crate::shell::grouped((total - shown) as u64)
            )));
        }
        if total > SEE_ALL_AFTER {
            let see_all = v3::ghost(&format!("See all {}", plural(total, "file")));
            see_all.set_halign(gtk::Align::Start);
            let weak = Rc::downgrade(self);
            see_all.connect_clicked(move |button| {
                if let Some(ui) = weak.upgrade() {
                    ui.open_review(button, ReviewFilter::Group(group));
                }
            });
            list.append(&see_all);
        }
        list
    }

    fn bucket_section(self: &Rc<Self>, name: &str, shown: &[usize], all: &[usize]) -> gtk::Box {
        let section = v3::vbox(2);
        let head = v3::hbox(8);
        let icon = gtk::Image::from_icon_name("folder-symbolic");
        icon.set_pixel_size(13);
        icon.add_css_class("tone-gold");
        head.append(&icon);
        let label = v3::mono(name, "s125");
        label.add_css_class("v3-medium");
        head.append(&label);
        let count = v3::meta(&format!("{} moving in", plural(all.len(), "file")));
        count.set_hexpand(true);
        head.append(&count);
        let rows = v3::vbox(0);
        rows.add_css_class("v3-guide");
        for (text, on) in [("Select all", true), ("Skip all", false)] {
            let button = v3::ghost(text);
            let weak = Rc::downgrade(self);
            let indices = all.to_vec();
            let shown_indices = shown.to_vec();
            let rows_weak = rows.downgrade();
            button.connect_clicked(move |_| {
                let Some(ui) = weak.upgrade() else { return };
                {
                    let mut selected = ui.selected.borrow_mut();
                    for index in &indices {
                        if let Some(slot) = selected.get_mut(*index) {
                            *slot = on;
                        }
                    }
                }
                if let Some(rows) = rows_weak.upgrade() {
                    let selected = ui.selected.borrow();
                    let mut child = rows.first_child();
                    for index in &shown_indices {
                        let Some(button) = child.and_then(|c| c.downcast::<gtk::Button>().ok())
                        else {
                            break;
                        };
                        sync_proposal_row(&button, selected.get(*index).copied().unwrap_or(false));
                        child = button.next_sibling();
                    }
                }
                ui.render_plan();
                ui.refresh();
            });
            head.append(&button);
        }
        section.append(&head);
        for index in shown {
            rows.append(&self.proposal_row(*index));
        }
        section.append(&rows);
        section
    }

    fn proposal_row(self: &Rc<Self>, index: usize) -> gtk::Button {
        let moves = self.plan.borrow();
        let movement = &moves.as_ref().expect("a plan is shown").moves[index];
        let root = self.root.borrow().clone().unwrap_or_default();
        let selected = self.selected.borrow().get(index).copied().unwrap_or(false);
        let row = v3::hbox(8);
        let check = gtk::CheckButton::builder()
            .active(selected)
            .can_focus(false)
            .can_target(false)
            .build();
        row.append(&check);
        let icon = gtk::Image::from_icon_name("text-x-generic-symbolic");
        icon.set_pixel_size(11);
        row.append(&icon);
        let text = v3::vbox(1);
        text.set_hexpand(true);
        let line = v3::hbox(6);
        let file = v3::mono(&v3::file_name(&movement.source), "s12");
        if !selected {
            file.add_css_class("tone-muted");
        }
        line.append(&file);
        let from = v3::mono(&format!("from {}", source_folder(movement)), "s11");
        from.add_css_class("tone-muted");
        line.append(&from);
        text.append(&line);
        if let Some(reason) = movement.reason.as_deref().filter(|r| !r.is_empty()) {
            let reason = v3::wrapped(reason, &["v3-reason"]);
            text.append(&reason);
        }
        row.append(&text);
        let (confidence, tone) = match movement.confidence.to_ascii_lowercase().as_str() {
            "auto" => ("Confident", Tone::Done),
            "review" => ("Review", Tone::Gold),
            "ask" => ("Ask", Tone::Warning),
            _ => ("Unrated", Tone::Muted),
        };
        row.append(&v3::pill(confidence, tone));
        let button = gtk::Button::builder()
            .child(&row)
            .css_classes(["v3-proposal"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&format!(
            "Move {} from {} to {}",
            v3::file_name(&movement.source),
            source_folder(movement),
            bucket(movement, &root)
        ))]);
        button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
        drop(moves);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |button| {
            let Some(ui) = weak.upgrade() else { return };
            let now = {
                let mut selected = ui.selected.borrow_mut();
                let Some(slot) = selected.get_mut(index) else {
                    return;
                };
                *slot = !*slot;
                *slot
            };
            sync_proposal_row(button, now);
            ui.refresh();
        });
        button
    }

    fn render_staying(self: &Rc<Self>) {
        let library = self.library.borrow().clone();
        v3::clear(&self.staying_rows);
        let files: u64 = library.staying.iter().map(|(_, _, n)| n).sum();
        self.staying
            .set_visible(!library.staying.is_empty() && self.plan.borrow().is_some());
        self.staying_meta.set_text(&format!(
            "{} · {}",
            plural(library.staying.len(), "folder"),
            plural(files as usize, "file")
        ));
        for (full, folder, count) in library.staying.iter().take(500) {
            let row = v3::list_row(10);
            row.add_css_class("v3-staying-row");
            let lit = full.clone();
            self.bus
                .track(&row, Hover::Source(full.clone()), move |hover| {
                    hover.touches_source(&lit)
                });
            row.append(&v3::dot("tone-done"));
            let name = v3::mono(folder, "s12");
            name.set_hexpand(true);
            row.append(&name);
            row.append(&v3::label(
                &plural(*count as usize, "file"),
                &["v3-meta-115"],
            ));
            self.staying_rows.append(&row);
        }
    }

    /// Drill-down sheet with every move (or one group's), grouped by
    /// destination; Done (Return) closes it.
    fn open_review(self: &Rc<Self>, anchor: &impl IsA<gtk::Widget>, filter: ReviewFilter) {
        let dialog = adw::Dialog::builder()
            .content_width(820)
            .content_height(640)
            .title("Review moves")
            .build();
        let column = v3::vbox(0);
        let head = v3::hbox(16);
        head.add_css_class("v3-review-head");
        let titles = v3::vbox(6);
        titles.set_hexpand(true);
        titles.append(&v3::section("Restructure / Review"));
        titles.append(&v3::label(&filter.title(), &["v3-serif-28"]));
        head.append(&titles);
        let meta = v3::meta("");
        meta.set_valign(gtk::Align::End);
        head.append(&meta);
        let done = v3::primary("Done", false);
        done.set_valign(gtk::Align::End);
        done.set_tooltip_text(Some("Done (Return)"));
        head.append(&done);
        column.append(&head);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let list = v3::vbox(12);
        list.add_css_class("v3-review-list");
        let root = self.root.borrow().clone().unwrap_or_default();
        let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, movement) in self.moves().iter().enumerate() {
            if filter.keeps(movement, &root) {
                buckets
                    .entry(bucket(movement, &root))
                    .or_default()
                    .push(index);
            }
        }
        let total: usize = buckets.values().map(Vec::len).sum();
        meta.set_text(&plural(total, "move"));
        for (name, indices) in &buckets {
            list.append(&self.bucket_section(name, indices, indices));
        }
        column.append(&v3::scroller(&list));
        dialog.set_child(Some(&column));
        let close = dialog.downgrade();
        done.connect_clicked(move |_| {
            if let Some(dialog) = close.upgrade() {
                dialog.close();
            }
        });
        let keys = gtk::EventControllerKey::new();
        let close = dialog.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter) {
                if let Some(dialog) = close.upgrade() {
                    dialog.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        dialog.add_controller(keys);
        let weak = Rc::downgrade(self);
        dialog.connect_closed(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.render_plan();
                ui.refresh();
            }
        });
        dialog.present(Some(anchor));
    }

    fn load_library(self: &Rc<Self>) {
        let Some(root) = self.root.borrow().clone() else {
            return;
        };
        let moved_from: Vec<String> = self
            .moves()
            .iter()
            .map(|m| v3::parent_name(&m.source))
            .collect();
        let rx = crate::engine_client::read_db(move |conn| library_under(conn, &root, &moved_from));
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let Ok(library) = rx.recv().await else { return };
            let Some(ui) = weak.upgrade() else { return };
            let without_clip = library.images_without_clip;
            ui.library.replace(library);
            if without_clip > 0 {
                let installed = clip_model_installed();
                ui.clip_body.set_text(&format!(
                    "{} go into year and month folders. {}",
                    plural(without_clip as usize, "photo"),
                    if installed {
                        "This folder was scanned before the Search by description model was downloaded. A rescan looks at the photos again; files already up to date are skipped."
                    } else {
                        "Without the Search by description model, FileID can't see what photos show. Download it in Settings, then rescan."
                    }
                ));
                ui.clip_title.set_text(if installed {
                    "Rescan so FileID can see what's in your photos"
                } else {
                    "Sorting by date only"
                });
                ui.clip_button
                    .set_label(if installed { "Rescan" } else { "Open Settings" });
                ui.clip_notice.set_visible(true);
            } else {
                ui.clip_notice.set_visible(false);
            }
            ui.render_plan();
        });
    }

    fn show_plan(self: &Rc<Self>, plan: RestructurePlan) {
        if self.root.borrow().as_deref() != Some(plan.library_root.as_str()) {
            self.root.replace(Some(plan.library_root.clone()));
            self.set_folder_label(&plan.library_root);
        }
        self.operation.set(None);
        self.moved.set(false);
        let anchors = plan
            .folder_classifications
            .as_ref()
            .map_or(0, |c| c.anchor_folders);
        self.selected.replace(
            plan.moves
                .iter()
                .map(|m| default_selected(&m.confidence))
                .collect(),
        );
        self.skipped.borrow_mut().clear();
        self.expanded.replace(None);
        if plan.moves.is_empty() {
            self.set_notice(Tone::Done, "Nothing to move", &zero_move_status(anchors));
        } else {
            self.notice.set_visible(false);
        }
        self.plan.replace(Some(plan));
        self.load_library();
        self.render_plan();
        self.refresh();
    }

    fn finish(self: &Rc<Self>, result: RestructureApplyResult) {
        let operation = self.operation.replace(None);
        self.stopping.set(false);
        self.refused_apply.set(false);
        if let Some(message) = result.privilege_error.as_deref().filter(|m| !m.is_empty()) {
            self.set_notice(Tone::Warning, "Something went wrong", message);
        } else if operation == Some(Operation::Undoing) {
            crate::changes::settle(self.undoing_entry.take(), u64::from(result.failed), "file");
            if result.failed == 0 {
                self.moved.set(false);
                self.set_notice(
                    Tone::Done,
                    "Undone",
                    &format!("{} put back.", plural(result.applied as usize, "file")),
                );
            } else {
                self.set_notice(
                    Tone::Warning,
                    "Undo incomplete",
                    &format!(
                        "{} put back; {} failed. You can retry.",
                        plural(result.applied as usize, "file"),
                        result.failed
                    ),
                );
            }
        } else {
            self.moved.set(result.applied > 0);
            let body = if result.cancelled {
                format!(
                    "Stopped after {}. Undo puts them back.",
                    plural(result.applied as usize, "file")
                )
            } else if result.applied == 0 && result.failed > 0 {
                self.refused_apply.set(true);
                format!(
                    "Nothing was moved; {} couldn't be moved.",
                    plural(result.failed as usize, "file")
                )
            } else if result.failed > 0 {
                format!(
                    "{} moved; {} failed. Undo puts the moved ones back.",
                    plural(result.applied as usize, "file"),
                    result.failed
                )
            } else {
                format!(
                    "{} moved. Undo puts every file back.",
                    plural(result.applied as usize, "file")
                )
            };
            self.set_notice(
                if result.failed > 0 {
                    Tone::Warning
                } else {
                    Tone::Done
                },
                if result.applied == 0 && result.failed > 0 && !result.cancelled {
                    "Nothing moved"
                } else {
                    "Done"
                },
                &body,
            );
            if result.applied > 0 {
                self.plan.replace(None);
                self.render_plan();
                self.record_move(result.applied);
            }
        }
        self.refresh();
    }

    /// Lists the move in Recent changes, so Ctrl+Z puts the files back.
    fn record_move(self: &Rc<Self>, applied: u32) {
        let slot = Rc::new(Cell::new(None::<u64>));
        let reverse: crate::changes::Reverse = {
            let weak = Rc::downgrade(self);
            let slot = slot.clone();
            Rc::new(move || weak.upgrade().is_some_and(|ui| ui.start_undo(slot.get())))
        };
        let entry = crate::changes::record(
            u64::from(applied),
            || {
                format!(
                    "{} into new folders",
                    crate::changes::count_label("Moved", u64::from(applied), "file")
                )
            },
            Some(reverse),
        );
        slot.set(entry);
        self.apply_entry.set(entry);
    }

    /// Puts the last move back; false when another operation is running or nothing was sent.
    fn start_undo(self: &Rc<Self>, entry: Option<u64>) -> bool {
        if self.operation.get().is_some() {
            return false;
        }
        let Some(root) = self.root.borrow().clone() else {
            return false;
        };
        self.undoing_entry.set(entry);
        self.send(
            Operation::Undoing,
            CommandPayload::UndoRestructure(UndoRestructurePayload {
                library_root: root,
                shortcut_undo_token: None,
            }),
        );
        let started = self.operation.get() == Some(Operation::Undoing);
        if !started {
            self.undoing_entry.set(None);
        }
        started
    }

    fn send(self: &Rc<Self>, operation: Operation, command: CommandPayload) {
        self.operation.set(Some(operation));
        self.refresh();
        let sent = self.engine.borrow_mut().send(command);
        if let Err(error) = sent {
            self.operation.set(None);
            self.set_notice(Tone::Warning, "Something went wrong", &error.to_string());
            self.refresh();
        }
    }

    fn confirm_move(self: &Rc<Self>, anchor: &gtk::Button) {
        let moves = self.chosen();
        if moves.is_empty() {
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(&format!("Move {}?", plural(moves.len(), "file"))),
            Some(
                "The files move into the new folders. Nothing is deleted, and Undo move puts every file back where it was.",
            ),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("move", "Move files")]);
        dialog.set_response_appearance("move", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(ui) = weak.upgrade().filter(|_| response == "move") else {
                return;
            };
            let Some(root) = ui.root.borrow().clone() else {
                return;
            };
            let moves = ui.chosen();
            ui.send(
                Operation::Applying,
                CommandPayload::ApplyRestructure(ApplyRestructurePayload {
                    library_root: root,
                    plan_id: None,
                    moves,
                    use_symlinks: false,
                }),
            );
        });
        dialog.present(Some(anchor));
    }
}

fn clip_model_installed() -> bool {
    use fileid_engine::models::registry::{self, LookupResult};
    matches!(registry::lookup_full("mobileclip_s2"), LookupResult::Found(model) if registry::installation_complete(&model))
}

fn wire(ui: &Rc<Ui>, change_folder: &gtk::Button) {
    let weak = Rc::downgrade(ui);
    change_folder.connect_clicked(move |button| {
        let dialog = gtk::FileDialog::builder()
            .title("Choose a library folder")
            .modal(true)
            .build();
        let parent = button.root().and_downcast::<gtk::Window>();
        let weak = weak.clone();
        dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, move |result| {
            let (Some(ui), Some(path)) = (weak.upgrade(), result.ok().and_then(|f| f.path()))
            else {
                return;
            };
            crate::app_settings::remember_folder(&path);
            ui.use_folder(&path.to_string_lossy());
        });
    });
    for button in [&ui.plan_button, &ui.plan_again] {
        let weak = Rc::downgrade(ui);
        button.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(root) = ui.root.borrow().clone() else {
                return;
            };
            ui.notice.set_visible(false);
            ui.send(
                Operation::Planning,
                CommandPayload::PlanRestructure(PlanRestructurePayload {
                    library_root: root,
                    supports_paged_plans: false,
                }),
            );
        });
    }
    let weak = Rc::downgrade(ui);
    ui.review_button.connect_clicked(move |button| {
        if let Some(ui) = weak.upgrade() {
            ui.open_review(button, ReviewFilter::All);
        }
    });
    let weak = Rc::downgrade(ui);
    ui.move_button.connect_clicked(move |button| {
        if let Some(ui) = weak.upgrade() {
            ui.confirm_move(button);
        }
    });
    let weak = Rc::downgrade(ui);
    ui.cancel_button.connect_clicked(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        ui.stopping.set(true);
        let _ = ui
            .engine
            .borrow_mut()
            .send(CommandPayload::CancelRestructure(Empty {}));
        ui.refresh();
    });
    let weak = Rc::downgrade(ui);
    ui.undo_button.connect_clicked(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        ui.start_undo(ui.apply_entry.get());
    });
    let weak = Rc::downgrade(ui);
    ui.clip_button.connect_clicked(move |button| {
        let Some(ui) = weak.upgrade() else { return };
        if clip_model_installed() {
            let root = ui.root.borrow().clone();
            if let Some(root) = root {
                let started = ui.engine.borrow_mut().start_scan(&root);
                match started {
                    Ok(()) => ui.set_notice(
                        Tone::Gold,
                        "Rescanning",
                        "Press Suggest again when the scan finishes.",
                    ),
                    Err(error) => {
                        ui.set_notice(Tone::Warning, "Something went wrong", &error.to_string())
                    }
                }
            }
        } else {
            let _ = button.activate_action("win.navigate", Some(&"settings".to_variant()));
        }
    });
    let weak = Rc::downgrade(ui);
    ui.staying_header.connect_clicked(move |header| {
        let Some(ui) = weak.upgrade() else { return };
        let open = !ui.staying_list.reveals_child();
        ui.staying_list.set_reveal_child(open);
        ui.staying_chevron.set_icon_name(Some(if open {
            "pan-down-symbolic"
        } else {
            "pan-end-symbolic"
        }));
        header.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    });

    crate::read_only_gate::request_roots(&ui.engine, "read-only-restructure");
    let events = ui.engine.borrow_mut().subscribe();
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        while let Ok(event) = events.recv().await {
            match &*event {
                EngineState::Ready | EngineState::ScanComplete(_) => {
                    crate::read_only_gate::request_roots(&ui.engine, "read-only-restructure");
                    ui.follow_last_folder();
                }
                EngineState::RootsList(list) => {
                    *ui.read_only_gate.borrow_mut() =
                        crate::read_only_gate::ReadOnlyGate::from_roots(&list.roots);
                    ui.refresh();
                }
                EngineState::RestructurePlan(plan) => ui.show_plan(plan.clone()),
                EngineState::RestructureApplyResult(result) => ui.finish(result.clone()),
                EngineState::Error { kind, message, .. }
                    if kind == "location_read_only" && ui.refused_apply.replace(false) =>
                {
                    ui.set_notice(
                        Tone::Warning,
                        crate::engine_errors::title(kind),
                        &crate::engine_errors::text(kind, message),
                    );
                    ui.refresh();
                }
                EngineState::Error { kind, message, .. }
                    if ui.operation.get().is_some() && is_restructure_error(kind) =>
                {
                    ui.operation.set(None);
                    ui.stopping.set(false);
                    crate::changes::settle_failed(ui.undoing_entry.take(), &crate::engine_errors::text(kind, message));
                    ui.set_notice(
                        Tone::Warning,
                        crate::engine_errors::title(kind),
                        &crate::engine_errors::text(kind, message),
                    );
                    ui.notice_body
                        .set_tooltip_text(Some(&crate::engine_errors::detail(kind, message, None)));
                    ui.refresh();
                }
                EngineState::Exited => {
                    ui.operation.set(None);
                    ui.stopping.set(false);
                    crate::changes::settle_failed(ui.undoing_entry.take(), "FileID restarted. Try again.");
                    ui.set_notice(
                        Tone::Warning,
                        "FileID restarted",
                        "FileID restarted in the middle of the work. Files already moved can be put back with Undo move; press Suggest again for the rest.",
                    );
                    ui.refresh();
                }
                _ => {}
            }
        }
    });
}

/// Row layout: check, icon, text column whose first line starts with the file name.
fn sync_proposal_row(button: &gtk::Button, selected: bool) {
    let row = button.child();
    if let Some(check) = row
        .as_ref()
        .and_then(|row| row.first_child())
        .and_downcast::<gtk::CheckButton>()
    {
        check.set_active(selected);
    }
    let file = row
        .and_then(|row| row.first_child())
        .and_then(|check| check.next_sibling())
        .and_then(|icon| icon.next_sibling())
        .and_then(|text| text.first_child())
        .and_then(|line| line.first_child());
    if let Some(file) = file {
        if selected {
            file.remove_css_class("tone-muted");
        } else {
            file.add_css_class("tone-muted");
        }
    }
    button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
}

/// Another page's failure (a model download, a trash) must not end a plan or
/// apply that is still running and still owns its Stop button.
fn is_restructure_error(kind: &str) -> bool {
    kind.contains("restructure")
        || matches!(
            kind,
            "db_unavailable"
                | "command_limit_exceeded"
                | "command_decode_failed"
                | "oversized_frame"
        )
}

#[cfg(test)]
mod review_tests {
    use super::*;

    fn homogeneous_boxes_with_separators(widget: &gtk::Widget) -> usize {
        let mut found = 0;
        let mut child = widget.first_child();
        while let Some(current) = child {
            if widget
                .downcast_ref::<gtk::Box>()
                .is_some_and(gtk::Box::is_homogeneous)
                && current.is::<gtk::Separator>()
            {
                found += 1;
            }
            found += homogeneous_boxes_with_separators(&current);
            child = current.next_sibling();
        }
        found
    }

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn the_steps_and_counts_split_their_row_evenly_without_wide_gaps() {
        if !crate::display_test::init() {
            return;
        }
        let page = build_restructure_tab(Rc::new(RefCell::new(EngineClient::new())));
        assert_eq!(homogeneous_boxes_with_separators(&page), 0);
    }

    fn label_texts(widget: &gtk::Widget, out: &mut Vec<String>) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            out.push(label.text().to_string());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            label_texts(&current, out);
            child = current.next_sibling();
        }
    }

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn the_page_built_before_the_first_scan_follows_the_scanned_folder() {
        if !crate::display_test::init() {
            return;
        }
        let folder =
            std::env::temp_dir().join(format!("fileid-organize-follows-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        crate::app_settings::forget_folder();
        let engine = Rc::new(RefCell::new(EngineClient::new()));
        let page = build_restructure_tab(engine.clone());
        crate::app_settings::remember_folder(&folder);
        engine
            .borrow_mut()
            .publish_test_event(EngineState::ScanComplete(3));
        let context = glib::MainContext::default();
        while context.pending() {
            context.iteration(false);
        }
        let mut texts = Vec::new();
        label_texts(&page, &mut texts);
        crate::app_settings::forget_folder();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(texts.contains(&folder.to_string_lossy().into_owned()));
        assert!(
            !texts
                .iter()
                .any(|text| text == "Choose and scan a folder first.")
        );
    }

    #[test]
    fn only_restructure_failures_end_the_operation() {
        for kind in [
            "plan_restructure_failed",
            "apply_restructure",
            "undo_restructure",
            "restructure_already_running",
            "restructure_shortcut_undo",
            "db_unavailable",
            "oversized_frame",
        ] {
            assert!(is_restructure_error(kind), "{kind}");
        }
        for kind in [
            "vlm_server_payload_rejected",
            "deep_analyze_failed",
            "model_download_failed",
        ] {
            assert!(!is_restructure_error(kind), "{kind}");
        }
    }

    #[test]
    fn review_filters_title_and_select_moves() {
        let movement = RestructureMove {
            source: "/lib/Untitled/a.jpg".into(),
            destination: "/lib/Photos/2024/a.jpg".into(),
            tier: Some("Junk".into()),
            ..RestructureMove::default()
        };
        let source = ReviewFilter::Drill(Drill::Source("/lib/Untitled".into()));
        assert_eq!(source.title(), "From Untitled");
        assert!(source.keeps(&movement, "/lib"));
        assert!(ReviewFilter::Drill(Drill::Bucket("Photos/2024".into())).keeps(&movement, "/lib"));
        assert!(!ReviewFilter::Drill(Drill::Buckets(vec!["Docs".into()])).keeps(&movement, "/lib"));
        assert!(ReviewFilter::Group(Outcome::Reorganize).keeps(&movement, "/lib"));
        assert!(!ReviewFilter::Group(Outcome::Tidy).keeps(&movement, "/lib"));
        assert_eq!(
            ReviewFilter::Drill(Drill::Bucket("Docs".into())).title(),
            "To Docs"
        );
    }
}
