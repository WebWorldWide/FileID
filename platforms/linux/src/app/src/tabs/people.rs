// People tab: face-cluster viewer over `persons` + `face_prints`, read from the DB (the engine is
// the only writer). Live-scan reloads are throttled like library.rs.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use gtk::glib::clone;

use super::face_queues::{self, Queue};
use super::face_review;
use super::people_actions as actions;
use crate::engine_client::{
    CancelToken, DecodedImage, EngineClient, EngineEvent, ThumbReply, texture_from_decoded,
};
use fileid_engine::ipc::{
    BulkActionResult, CommandPayload, Empty, MarkPersonsAsUnknownPayload,
    MarkPersonsDifferentPayload, MergeClustersPayload, ReassignFacePayload, RenamePersonPayload,
    RevertMergePayload,
};

const CARD_THUMB_PX: i32 = 256;
const PHOTO_THUMB_PX: i32 = 240;
const PERSON_FILE_LIMIT: i64 = 500;
/// Face crops kept decoded, by size: about 700 cards at standard density.
const PERSON_THUMB_CACHE_BYTES: usize = 192 * 1024 * 1024;
/// While a scan runs and People is on screen, new faces are read this often.
const LIVE_RELOAD_EVERY: Duration = Duration::from_millis(2500);
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(400);
const PERSON_SAVE_TIMEOUT_SECS: u64 = 30;
const MERGE_SUGGESTIONS_TIMEOUT_SECS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Merge,
    Unknown,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct PersonThumbKey {
    path: String,
    bbox: Option<String>,
    size_bytes: i64,
    modified_bits: Option<u64>,
    file_ref: Option<i64>,
    content_hash: Option<Vec<u8>>,
    face_revision: Option<String>,
}

#[derive(Clone, Default, PartialEq)]
struct PersonRow {
    id: i64,
    title: Option<String>,
    first_name: Option<String>,
    middle_name: Option<String>,
    last_name: Option<String>,
    suffix: Option<String>,
    name: Option<String>,
    is_unknown: bool,
    file_count: i64,
    face_count: i64,
    rep_face_id: Option<i64>,
    rep_path: Option<String>,
    rep_bbox: Option<String>,
    rep_size_bytes: i64,
    rep_modified: Option<f64>,
    rep_file_ref: Option<i64>,
    rep_content_hash: Option<Vec<u8>>,
    rep_face_revision: Option<String>,
}

#[derive(Clone, Debug)]
struct PersonFace {
    face_id: i64,
    file_id: i64,
    path: String,
    bbox: Option<String>,
}

impl PersonRow {
    fn structured(&self) -> String {
        [
            &self.title,
            &self.first_name,
            &self.middle_name,
            &self.last_name,
            &self.suffix,
        ]
        .iter()
        .filter_map(|o| o.as_ref())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
    }

    fn display_name(&self) -> String {
        let s = self.structured();
        if !s.is_empty() {
            return s;
        }
        if let Some(n) = self
            .name
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return n.to_string();
        }
        if self.is_unknown {
            "Unknown person".to_string()
        } else {
            "Unnamed person".to_string()
        }
    }

    fn has_any_name(&self) -> bool {
        !self.structured().is_empty()
            || self
                .name
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
    }

    fn counts(&self) -> String {
        format!(
            "{} photo{} · {} face{}",
            self.file_count,
            plural(self.file_count),
            self.face_count,
            plural(self.face_count)
        )
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    a: i64,
    b: i64,
    sim: f32,
    /// The faces the engine anchors each card on, for a different-people verdict.
    fa: i64,
    fb: i64,
}

/// One merge the engine confirmed, with the source's faces as they were, so
/// "Undo merge" can split them back out (`revertMerge`).
#[derive(Clone, Debug, Default)]
struct MergeRecord {
    source: i64,
    destination: i64,
    source_name: String,
    destination_name: String,
    faces: Vec<i64>,
    /// The engine's undo record for this merge; older engines return none.
    operation: Option<String>,
    /// Its line in Recent changes, so either undo path settles the same entry.
    entry: Option<u64>,
}

#[derive(Default)]
struct Snapshot {
    all_with_faces: Vec<PersonRow>,
    total_faces: i64,
    total_images: i64,
}

/// Least-recently-used cache bounded by the bytes its values hold, not by
/// how many there are: crops differ four-fold in size with display density.
struct BoundedLru<K, V> {
    values: HashMap<K, (V, usize)>,
    order: VecDeque<K>,
    budget: usize,
    held: usize,
}

impl<K, V> BoundedLru<K, V>
where
    K: Clone + Eq + Hash,
    V: Clone,
{
    fn new(budget: usize) -> Self {
        Self {
            values: HashMap::new(),
            order: VecDeque::new(),
            budget,
            held: 0,
        }
    }

    fn get(&mut self, key: &K) -> Option<V> {
        let value = self.values.get(key)?.0.clone();
        self.order.retain(|existing| existing != key);
        self.order.push_back(key.clone());
        Some(value)
    }

    /// A value larger than the whole budget is not kept.
    fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some((_, old)) = self.values.remove(&key) {
            self.held -= old;
            self.order.retain(|existing| existing != &key);
        }
        if bytes > self.budget {
            return;
        }
        self.values.insert(key.clone(), (value, bytes));
        self.held += bytes;
        self.order.push_back(key);
        while self.held > self.budget {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if let Some((_, freed)) = self.values.remove(&evicted) {
                self.held -= freed;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.values.len()
    }

    #[cfg(test)]
    fn held(&self) -> usize {
        self.held
    }
}

struct PendingSuggestion {
    row: glib::WeakRef<gtk::Box>,
    button: glib::WeakRef<gtk::Button>,
    dialog: glib::WeakRef<adw::Dialog>,
}

#[derive(Debug, Default)]
struct FaceClusteringLifecycle {
    engine_ready: bool,
    next_generation: u64,
    active_generation: Option<u64>,
}

impl FaceClusteringLifecycle {
    fn new(engine_ready: bool) -> Self {
        Self {
            engine_ready,
            ..Self::default()
        }
    }

    fn begin(&mut self) -> Result<u64, &'static str> {
        if !self.engine_ready {
            return Err("FileID is still getting ready. Try again in a moment.");
        }
        if self.active_generation.is_some() {
            return Err("Face grouping is already in progress.");
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.active_generation = Some(self.next_generation);
        Ok(self.next_generation)
    }

    fn finish_active(&mut self) -> Option<u64> {
        self.active_generation.take()
    }

    fn finish_if(&mut self, generation: u64) -> bool {
        if self.active_generation == Some(generation) {
            self.active_generation = None;
            true
        } else {
            false
        }
    }

    fn on_ready(&mut self) {
        self.engine_ready = true;
    }

    fn on_unavailable(&mut self) -> Option<u64> {
        self.engine_ready = false;
        self.finish_active()
    }

    fn is_active(&self) -> bool {
        self.active_generation.is_some()
    }

    fn can_start(&self) -> bool {
        self.engine_ready && !self.is_active()
    }
}

#[derive(Default)]
struct PersonActionGate {
    active: RefCell<HashSet<&'static str>>,
}

impl PersonActionGate {
    fn begin(&self, action: &'static str) -> bool {
        self.active.borrow_mut().insert(action)
    }

    fn finish(&self, action: &'static str) {
        self.active.borrow_mut().remove(action);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PersonDialogOperation {
    #[default]
    Idle,
    Renaming,
    MarkingUnknown,
    Complete,
}

#[derive(Default)]
struct PersonDialogLifecycle {
    operation: Cell<PersonDialogOperation>,
}

impl PersonDialogLifecycle {
    fn begin(&self, operation: PersonDialogOperation) -> bool {
        if self.operation.get() != PersonDialogOperation::Idle {
            return false;
        }
        self.operation.set(operation);
        true
    }

    fn reset(&self) {
        self.operation.set(PersonDialogOperation::Idle);
    }

    fn complete(&self) {
        self.operation.set(PersonDialogOperation::Complete);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RenameTerminal {
    Ignore,
    Success,
    Failure,
}

fn classify_person_terminal(
    result: &BulkActionResult,
    action: &str,
    person_id: i64,
) -> RenameTerminal {
    if result.action != action {
        return RenameTerminal::Ignore;
    }
    let ids: Vec<i64> = result
        .messages
        .iter()
        .filter_map(|item| item.file_id)
        .collect();
    if !ids.is_empty() && !ids.contains(&person_id) {
        return RenameTerminal::Ignore;
    }
    if result.failed == 0
        && result.succeeded > 0
        && ids.contains(&person_id)
        && result.messages.iter().any(|item| item.ok)
    {
        RenameTerminal::Success
    } else if result.failed > 0 && (ids.is_empty() || ids.contains(&person_id)) {
        RenameTerminal::Failure
    } else {
        RenameTerminal::Ignore
    }
}

fn classify_rename_terminal(result: &BulkActionResult, person_id: i64) -> RenameTerminal {
    classify_person_terminal(result, "renamePerson", person_id)
}

struct Ui {
    engine: Rc<RefCell<EngineClient>>,

    persons: RefCell<Vec<PersonRow>>,
    person_by_id: RefCell<HashMap<i64, PersonRow>>,
    suggestions: RefCell<Vec<Candidate>>,
    pending_suggestions: RefCell<VecDeque<PendingSuggestion>>,
    merge_results_pending: Cell<usize>,
    merge_failed: Cell<bool>,
    merge_journal: RefCell<VecDeque<MergeRecord>>,
    merge_undo: RefCell<Vec<MergeRecord>>,
    undo_merge_button: gtk::Button,
    person_actions: PersonActionGate,
    total_faces: Cell<i64>,
    hidden_unknown: Cell<i64>,
    show_hidden: Cell<bool>,
    mode: Cell<Mode>,
    merge_checked: RefCell<HashSet<i64>>,
    unknown_checked: RefCell<HashSet<i64>>,
    reload_gen: Cell<u64>,
    face_clustering: RefCell<FaceClusteringLifecycle>,
    // Keyed by (representative photo path, face bbox): two people can share a
    // representative photo but crop different faces from it, so the path alone
    // would make the second card reuse the first card's face crop.
    thumb_cache: RefCell<BoundedLru<PersonThumbKey, gtk::gdk::Texture>>,
    gate: super::reload_gate::ReloadGate,
    reload_queued: Cell<bool>,
    /// The cards on screen, in order, with what each was built from.
    cards: RefCell<Vec<(CardState, gtk::FlowBoxChild)>>,

    count_label: gtk::Label,
    status_label: gtk::Label,
    actions_box: gtk::Box,
    bulk_strip: gtk::Box,
    bulk_label: gtk::Label,
    bulk_button: gtk::Button,
    grid: gtk::FlowBox,
    grid_scroller: gtk::ScrolledWindow,
    empty_page: adw::StatusPage,
    no_clusters_page: adw::StatusPage,
    group_button: gtk::Button,
    cluster_spinner: gtk::Spinner,
    footer: gtk::Box,
    footer_label: gtk::Label,
    footer_button: gtk::Button,
    review_button: gtk::Button,
    review_counts: Cell<[i64; 3]>,
    refresh_bar: Rc<face_queues::RefreshBar>,
    anchor: gtk::Box,
    face_card: gtk::Box,
    face_grouping_hides: Cell<bool>,
}

pub fn build(engine: Rc<RefCell<EngineClient>>) -> gtk::Widget {
    let count_label = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .css_classes(["dim-label", "numeric"])
        .build();
    let actions_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let title_spacer = gtk::Box::builder().hexpand(true).build();
    let title_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    let review_button = gtk::Button::builder()
        .label(face_review::button_text(0))
        .visible(false)
        .css_classes(["gold-button"])
        .build();
    let undo_merge_button = gtk::Button::builder()
        .label("Undo merge")
        .visible(false)
        .css_classes(["secondary"])
        .build();
    title_row.append(&count_label);
    title_row.append(&title_spacer);
    title_row.append(&undo_merge_button);
    title_row.append(&review_button);
    title_row.append(&actions_box);

    let status_label = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .visible(false)
        .css_classes(["dim-label"])
        .build();

    let bulk_label = gtk::Label::builder()
        .label("")
        .css_classes(["dim-label"])
        .build();
    let bulk_spacer = gtk::Box::builder().hexpand(true).build();
    let bulk_button = gtk::Button::builder()
        .label("")
        .css_classes(["gold-button"])
        .build();
    let bulk_strip = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .visible(false)
        .build();
    bulk_strip.append(&bulk_label);
    bulk_strip.append(&bulk_spacer);
    bulk_strip.append(&bulk_button);

    let header = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    let refresh_bar = face_queues::RefreshBar::new(engine.clone());
    header.append(&title_row);
    header.append(&refresh_bar.root);
    header.append(&status_label);
    header.append(&bulk_strip);

    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(16)
        .min_children_per_line(2)
        .column_spacing(14)
        .row_spacing(14)
        .homogeneous(true)
        .valign(gtk::Align::Start)
        .build();
    let grid_scroller = gtk::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .child(&grid)
        .css_classes(["fileid-tab"])
        .build();

    let empty_page = adw::StatusPage::builder()
        .icon_name("system-users-symbolic")
        .vexpand(true)
        .build();
    set_empty_text(&empty_page, 0);

    let group_btn = gtk::Button::builder()
        .label("Group faces")
        .halign(gtk::Align::Center)
        .css_classes(["gold-button", "pill"])
        .build();
    let cluster_spinner = gtk::Spinner::new();
    let no_clusters_inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    no_clusters_inner.append(&group_btn);
    no_clusters_inner.append(&cluster_spinner);
    let no_clusters_page = adw::StatusPage::builder()
        .icon_name("view-grid-symbolic")
        .title("Ready to group faces")
        .description(
            "Press Group faces to sort them into one card per person. It takes a few seconds. \
             Then click a card to type that person's name.",
        )
        .child(&no_clusters_inner)
        .vexpand(true)
        .build();

    let footer_label = gtk::Label::builder()
        .label("")
        .css_classes(["dim-label"])
        .build();
    let footer_spacer = gtk::Box::builder().hexpand(true).build();
    let footer_button = gtk::Button::builder()
        .label("Show them")
        .css_classes(["flat"])
        .build();
    let footer = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .visible(false)
        .build();
    footer.append(&footer_label);
    footer.append(&footer_spacer);
    footer.append(&footer_button);

    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .css_classes(["fileid-tab"])
        .build();
    let ui_slot: Rc<RefCell<std::rc::Weak<Ui>>> = Rc::default();
    let face_card = {
        let ui_slot = ui_slot.clone();
        let card = crate::face_grouping::FaceCard::new(
            &engine,
            Rc::new(move |state| {
                if let Some(ui) = ui_slot.borrow().upgrade() {
                    ui.face_grouping_hides
                        .set(crate::face_grouping::groups_hidden(state));
                    refresh_view(&ui);
                }
            }),
        );
        card.root.clone()
    };
    face_card.set_visible(false);
    root.append(&face_card);
    root.append(&header);
    root.append(&grid_scroller);
    root.append(&empty_page);
    root.append(&no_clusters_page);
    root.append(&footer);

    let engine_ready = engine.borrow().is_ready();
    let ui = Rc::new(Ui {
        engine: engine.clone(),
        persons: RefCell::new(Vec::new()),
        person_by_id: RefCell::new(HashMap::new()),
        suggestions: RefCell::new(Vec::new()),
        pending_suggestions: RefCell::new(VecDeque::new()),
        merge_results_pending: Cell::new(0),
        merge_failed: Cell::new(false),
        merge_journal: RefCell::new(VecDeque::new()),
        merge_undo: RefCell::new(Vec::new()),
        undo_merge_button: undo_merge_button.clone(),
        person_actions: PersonActionGate::default(),
        total_faces: Cell::new(0),
        hidden_unknown: Cell::new(0),
        show_hidden: Cell::new(false),
        mode: Cell::new(Mode::Normal),
        merge_checked: RefCell::new(HashSet::new()),
        unknown_checked: RefCell::new(HashSet::new()),
        reload_gen: Cell::new(0),
        face_clustering: RefCell::new(FaceClusteringLifecycle::new(engine_ready)),
        thumb_cache: RefCell::new(BoundedLru::new(PERSON_THUMB_CACHE_BYTES)),
        gate: super::reload_gate::ReloadGate::default(),
        reload_queued: Cell::new(false),
        cards: RefCell::new(Vec::new()),
        count_label: count_label.clone(),
        status_label: status_label.clone(),
        actions_box: actions_box.clone(),
        bulk_strip: bulk_strip.clone(),
        bulk_label: bulk_label.clone(),
        bulk_button: bulk_button.clone(),
        grid: grid.clone(),
        grid_scroller: grid_scroller.clone(),
        empty_page: empty_page.clone(),
        no_clusters_page: no_clusters_page.clone(),
        group_button: group_btn.clone(),
        cluster_spinner: cluster_spinner.clone(),
        footer: footer.clone(),
        footer_label: footer_label.clone(),
        footer_button: footer_button.clone(),
        review_button: review_button.clone(),
        review_counts: Cell::new([0; 3]),
        refresh_bar,
        anchor: root.clone(),
        face_card: face_card.clone(),
        face_grouping_hides: Cell::new(false),
    });
    *ui_slot.borrow_mut() = Rc::downgrade(&ui);
    {
        let ui = ui.clone();
        review_button.connect_clicked(move |_| open_face_review(&ui));
    }
    {
        let ui = ui.clone();
        undo_merge_button.connect_clicked(move |_| undo_last_merge(&ui));
    }

    {
        let ui = ui.clone();
        bulk_button.connect_clicked(move |_| on_bulk_clicked(&ui));
    }
    {
        let ui = ui.clone();
        group_btn.connect_clicked(move |_| start_clustering(&ui));
    }
    {
        let ui = ui.clone();
        footer_button.connect_clicked(move |_| {
            ui.show_hidden.set(!ui.show_hidden.get());
            reload(&ui);
        });
    }
    // Live-scan reloads (faces land during the scan): throttle on batches, final
    // on completion — same coalescing as `library.rs`.
    let ev_rx = ui.engine.borrow_mut().subscribe();
    {
        let ui = ui.clone();
        glib::MainContext::default().spawn_local(async move {
            let mut last = Instant::now() - Duration::from_secs(10);
            while let Ok(ev) = ev_rx.recv().await {
                match &*ev {
                    EngineEvent::Spawning => {
                        if ui.face_clustering.borrow_mut().on_unavailable().is_some() {
                            set_status(
                                &ui,
                                "Grouping stopped because FileID restarted. Press Group faces to try again.".to_string(),
                            );
                        }
                        refresh_view(&ui);
                    }
                    EngineEvent::Ready => {
                        ui.face_clustering.borrow_mut().on_ready();
                        refresh_view(&ui);
                        refresh_review_count(&ui);
                    }
                    EngineEvent::BatchLanded(_) => {
                        if !ui.gate.is_mapped() {
                            ui.gate.mark_stale();
                        } else if last.elapsed() >= LIVE_RELOAD_EVERY {
                            last = Instant::now();
                            reload(&ui);
                        }
                    }
                    EngineEvent::ScanComplete(_) => reload(&ui),
                    EngineEvent::FaceClusteringComplete(result) => {
                        ui.face_clustering.borrow_mut().finish_active();
                        set_status(&ui, face_grouping_status(result));
                        reload(&ui);
                        refresh_review_count(&ui);
                    }
                    EngineEvent::FaceClusteringFailed(message) => {
                        ui.face_clustering.borrow_mut().finish_active();
                        set_status(&ui, format!("Grouping failed: {message}"));
                        refresh_view(&ui);
                    }
                    EngineEvent::FaceClusteringBusy(message) => {
                        if ui.face_clustering.borrow_mut().finish_active().is_some() {
                            set_status(&ui, format!("Grouping could not start: {message}"));
                        }
                        refresh_view(&ui);
                    }
                    EngineEvent::FaceClusteringCancelled(message) => {
                        if ui.face_clustering.borrow_mut().finish_active().is_some() {
                            set_status(&ui, message.clone());
                        }
                        refresh_view(&ui);
                    }
                    EngineEvent::Exited => {
                        abandon_merges(&ui);
                        if ui.face_clustering.borrow_mut().on_unavailable().is_some() {
                            set_status(
                                &ui,
                                "Grouping stopped because FileID restarted. Press Group faces to try again.".to_string(),
                            );
                        }
                        refresh_view(&ui);
                    }
                    EngineEvent::BulkActionResult(result) if result.action == "mergeClusters" => {
                        let Some(entry) = super::merge_ledger::entry_for(&ev)
                            .filter(|entry| entry.owner == super::merge_ledger::Owner::People)
                        else {
                            continue;
                        };
                        let confirmed = take_journaled(&mut ui.merge_journal.borrow_mut(), entry.source, entry.destination);
                        let operation = result.messages.iter().find_map(|item| item.operation_id.clone());
                        if let Some(record) = confirmed
                            && result.failed == 0
                            && result.succeeded > 0
                            && (operation.is_some() || !record.faces.is_empty())
                        {
                            let mut record = MergeRecord { operation, ..record };
                            record.entry = record_merge_change(&ui, &record);
                            ui.merge_undo.borrow_mut().push(record);
                            refresh_undo_merge(&ui);
                        }
                        let outstanding = ui.merge_results_pending.get();
                        if outstanding == 0 {
                            continue;
                        }
                        ui.merge_results_pending.set(outstanding - 1);
                        if result.failed > 0 {
                            ui.merge_failed.set(true);
                        }
                        match ui.pending_suggestions.borrow_mut().pop_front() { Some(pending) => {
                            if result.failed == 0 && result.succeeded > 0 {
                                if let Some(row) = pending.row.upgrade() {
                                    row.set_visible(false);
                                }
                                if let Some(dialog) = pending.dialog.upgrade() {
                                    dialog.close();
                                }
                                ui.suggestions.borrow_mut().clear();
                                set_status(&ui, "Cards combined.".to_string());
                            } else {
                                if let Some(button) = pending.button.upgrade() {
                                    button.set_sensitive(true);
                                    button.set_label("Merge");
                                }
                                let detail = result
                                    .messages
                                    .iter()
                                    .find_map(|item| {
                                        (!item.ok).then_some(item.message.as_deref()).flatten()
                                    })
                                    .unwrap_or("FileID couldn't combine these cards");
                                set_status(&ui, format!("Couldn't combine: {detail}"));
                            }
                        } _ => if result.failed > 0 {
                            let detail = result
                                .messages
                                .iter()
                                .find_map(|item| {
                                    (!item.ok).then_some(item.message.as_deref()).flatten()
                                })
                                .unwrap_or("FileID couldn't combine these cards");
                            set_status(&ui, format!("Couldn't combine: {detail}"));
                        }}
                        if ui.merge_results_pending.get() == 0 {
                            if !ui.merge_failed.get() {
                                set_status(&ui, "Cards combined.".to_string());
                            }
                            schedule_reload_burst(&ui);
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    refresh_view(&ui);
    // People are read the first time the page is shown, and again on a later
    // visit only if something changed while it was away.
    {
        let ui = ui.clone();
        root.connect_map(move |_| {
            if ui.gate.on_map() {
                reload(&ui);
            }
            refresh_review_count(&ui);
            ui.refresh_bar.request();
        });
    }
    {
        let ui = ui.clone();
        root.connect_unmap(move |_| ui.gate.on_unmap());
    }
    root.upcast()
}

fn refresh_view(ui: &Rc<Ui>) {
    let clustering = ui.face_clustering.borrow().is_active();
    let total_faces = ui.total_faces.get();
    let (has_persons, count_text, persons_len) = {
        let persons = ui.persons.borrow();
        (
            !persons.is_empty(),
            count_line(&persons, total_faces, clustering),
            persons.len(),
        )
    };
    let all_hidden = !has_persons && ui.hidden_unknown.get() > 0;
    if all_hidden {
        ui.count_label
            .set_text(&format!("{} marked unknown", ui.hidden_unknown.get()));
    } else {
        ui.count_label.set_text(&count_text);
    }

    let has_faces = total_faces > 0;
    ui.grid_scroller.set_visible(has_persons);
    ui.empty_page.set_visible(!has_persons && !has_faces);
    ui.no_clusters_page.set_visible(!has_persons && has_faces);
    ui.group_button.set_visible(!all_hidden);
    if all_hidden {
        ui.no_clusters_page.set_title("All people are hidden");
        ui.no_clusters_page.set_description(Some(
            "These people were marked unknown. Use Show them below to review their photos.",
        ));
    } else {
        ui.no_clusters_page
            .set_title(&format!("{total_faces} face{} found", plural(total_faces),));
        ui.no_clusters_page.set_description(Some(
            "Press Group faces to sort them into one card per person. It takes a few seconds. Then click a card to type that person's name.",
        ));
    }

    let can_start_clustering = ui.face_clustering.borrow().can_start();
    ui.group_button.set_sensitive(can_start_clustering);
    ui.cluster_spinner.set_visible(clustering);
    if clustering {
        ui.cluster_spinner.start();
    } else {
        ui.cluster_spinner.stop();
    }

    rebuild_actions(ui, persons_len);
    update_bulk_strip(ui);

    let show_footer = ui.hidden_unknown.get() > 0;
    ui.footer.set_visible(show_footer);
    if show_footer {
        let n = ui.hidden_unknown.get();
        if ui.show_hidden.get() {
            ui.footer_label
                .set_text(&format!("{n} marked unknown — currently visible"));
            ui.footer_button.set_label("Hide them");
        } else {
            ui.footer_label.set_text(&format!("{n} hidden as unknown"));
            ui.footer_button.set_label("Show them");
        }
    }

    if has_persons {
        rebuild_grid(ui);
    }
    apply_face_grouping(ui);
}

/// Without face grouping the People tab is the opt-in card alone.
fn apply_face_grouping(ui: &Rc<Ui>) {
    let hidden = ui.face_grouping_hides.get();
    ui.face_card.set_visible(hidden);
    if hidden {
        for widget in [
            ui.grid_scroller.upcast_ref::<gtk::Widget>(),
            ui.empty_page.upcast_ref(),
            ui.no_clusters_page.upcast_ref(),
            ui.footer.upcast_ref(),
            ui.review_button.upcast_ref(),
            ui.undo_merge_button.upcast_ref(),
            ui.bulk_strip.upcast_ref(),
            ui.status_label.upcast_ref(),
            ui.count_label.upcast_ref(),
        ] {
            widget.set_visible(false);
        }
        return;
    }
    ui.count_label.set_visible(true);
    ui.status_label
        .set_visible(!ui.status_label.text().is_empty());
    ui.review_button
        .set_visible(ui.review_counts.get().iter().sum::<i64>() > 0);
    refresh_undo_merge(ui);
}

/// Same wording as macOS PeopleView: once photos are scanned, an empty page
/// means no faces were found, not that the user still has to scan.
fn empty_text(images: i64) -> (&'static str, String) {
    if images > 0 {
        (
            "No faces found",
            format!(
                "FileID looked at {} photo{} in this library and didn't find any faces. People appear here when a scanned photo has one.",
                crate::shell::grouped(images.max(0) as u64),
                plural(images)
            ),
        )
    } else {
        (
            "No people yet",
            "Scan a folder with photos. Faces are detected as the scan runs and grouped into people you can name.".to_owned(),
        )
    }
}

fn set_empty_text(page: &adw::StatusPage, images: i64) {
    let (title, description) = empty_text(images);
    page.set_title(title);
    page.set_description(Some(&description));
}

fn count_line(persons: &[PersonRow], total_faces: i64, clustering: bool) -> String {
    let p = persons.len();
    let unnamed = persons.iter().filter(|x| !x.has_any_name()).count();
    if p == 0 && total_faces == 0 {
        return String::new();
    }
    if p == 0 {
        return if clustering {
            format!("{total_faces} face{} · grouping…", plural(total_faces))
        } else {
            format!(
                "{total_faces} face{} · not grouped yet",
                plural(total_faces)
            )
        };
    }
    let people = if p == 1 { "person" } else { "people" };
    if unnamed > 0 {
        format!("{p} {people} · {unnamed} still unnamed")
    } else {
        format!("{p} {people} · all named")
    }
}

fn rebuild_actions(ui: &Rc<Ui>, person_count: usize) {
    while let Some(child) = ui.actions_box.first_child() {
        ui.actions_box.remove(&child);
    }
    if ui.mode.get() != Mode::Normal {
        let cancel = gtk::Button::with_label("Cancel");
        let ui2 = ui.clone();
        cancel.connect_clicked(move |_| set_mode(&ui2, Mode::Normal));
        ui.actions_box.append(&cancel);
        return;
    }
    if person_count >= 2 {
        let suggest = gtk::Button::builder()
            .label("Suggest merges")
            .css_classes(["gold-button"])
            .build();
        let ui2 = ui.clone();
        suggest.connect_clicked(move |b| on_suggest_clicked(&ui2, b));

        let merge = gtk::Button::with_label("Merge people");
        let ui3 = ui.clone();
        merge.connect_clicked(move |_| set_mode(&ui3, Mode::Merge));

        let unknown = gtk::Button::with_label("Mark unknown");
        let ui4 = ui.clone();
        unknown.connect_clicked(move |_| set_mode(&ui4, Mode::Unknown));

        ui.actions_box.append(&suggest);
        ui.actions_box.append(&merge);
        ui.actions_box.append(&unknown);
    }
}

fn update_bulk_strip(ui: &Rc<Ui>) {
    let mode = ui.mode.get();
    ui.bulk_strip.set_visible(mode != Mode::Normal);
    match mode {
        Mode::Merge => {
            let n = ui.merge_checked.borrow().len();
            ui.bulk_label.set_text(&format!("{n} selected to merge"));
            ui.bulk_button.set_label(&format!("Merge {n} selected"));
            ui.bulk_button.set_sensitive(n >= 2);
        }
        Mode::Unknown => {
            let n = ui.unknown_checked.borrow().len();
            ui.bulk_label
                .set_text(&format!("{n} selected to mark unknown"));
            ui.bulk_button.set_label(&format!("Mark {n} as unknown"));
            ui.bulk_button.set_sensitive(n >= 1);
        }
        Mode::Normal => {}
    }
}

fn set_mode(ui: &Rc<Ui>, mode: Mode) {
    ui.mode.set(mode);
    ui.merge_checked.borrow_mut().clear();
    ui.unknown_checked.borrow_mut().clear();
    publish_selection(ui, None);
    refresh_view(ui);
}

/// The person open in detail, or the people checked for merging, so Chat can
/// resolve "this person" and "these people" (macOS `publishSelection`).
fn publish_selection(ui: &Ui, open: Option<i64>) {
    let ids = match open {
        Some(id) => vec![id],
        None => {
            let mut ids: Vec<i64> = ui.merge_checked.borrow().iter().copied().collect();
            ids.sort_unstable();
            ids
        }
    };
    super::chat_handoff::set_people(ids);
}

fn on_bulk_clicked(ui: &Rc<Ui>) {
    match ui.mode.get() {
        Mode::Merge => {
            if ui.merge_checked.borrow().len() >= 2 {
                open_merge_target_picker(ui);
            }
        }
        Mode::Unknown => {
            let ids: Vec<i64> = ui.unknown_checked.borrow().iter().copied().collect();
            if ids.is_empty() {
                return;
            }
            if !begin_person_action(ui, "markPersonsAsUnknown") {
                set_status(
                    ui,
                    "Another Mark Unknown action is still saving.".to_string(),
                );
                return;
            }
            let events = ui.engine.borrow_mut().subscribe();
            ui.bulk_button.set_sensitive(false);
            if !send_cmd(
                ui,
                CommandPayload::MarkPersonsAsUnknown(MarkPersonsAsUnknownPayload {
                    person_ids: ids.clone(),
                }),
            ) {
                finish_person_action(ui, "markPersonsAsUnknown");
                update_bulk_strip(ui);
                return;
            }
            set_status(ui, "Saving…".to_string());
            let ui = ui.clone();
            glib::MainContext::default().spawn_local(async move {
                let deadline = events.deadline(Duration::from_secs(PERSON_SAVE_TIMEOUT_SECS));
                while let Ok(event) = events.recv().await {
                    match &*event {
                        EngineEvent::BulkActionResult(result)
                            if result.action == "markPersonsAsUnknown" =>
                        {
                            finish_person_action(&ui, "markPersonsAsUnknown");
                            if result.failed == 0 && result.succeeded > 0 {
                                set_status(
                                    &ui,
                                    format!(
                                        "Marked {} card{} as unknown.",
                                        result.succeeded,
                                        plural(result.succeeded as i64)
                                    ),
                                );
                                set_mode(&ui, Mode::Normal);
                                schedule_reload_burst(&ui);
                            } else {
                                let detail = result
                                    .messages
                                    .iter()
                                    .find(|item| !item.ok)
                                    .and_then(|item| item.message.as_deref())
                                    .unwrap_or("FileID couldn't save the change");
                                set_status(&ui, format!("Couldn't mark as unknown: {detail}"));
                                update_bulk_strip(&ui);
                            }
                            break;
                        }
                        EngineEvent::Exited => {
                            finish_person_action(&ui, "markPersonsAsUnknown");
                            set_status(
                                &ui,
                                "Couldn't mark as unknown: FileID restarted. Try again."
                                    .to_string(),
                            );
                            update_bulk_strip(&ui);
                            break;
                        }
                        _ => {}
                    }
                }
                if deadline.fired() {
                    finish_person_action(&ui, "markPersonsAsUnknown");
                    set_status(
                        &ui,
                        "Couldn't mark as unknown: FileID didn't answer in time. Try again."
                            .to_string(),
                    );
                    update_bulk_strip(&ui);
                }
            });
        }
        Mode::Normal => {}
    }
}

/// Everything a card is built from; a card is rebuilt only when this changes.
#[derive(Clone, PartialEq)]
struct CardState {
    person: PersonRow,
    mode: Mode,
    checked: bool,
}

/// For each wanted card, the index of a card already on screen that shows
/// exactly that, or `None` when one has to be built.
fn reuse_plan(shown: &[CardState], wanted: &[CardState]) -> Vec<Option<usize>> {
    let mut by_id: HashMap<i64, usize> = shown
        .iter()
        .enumerate()
        .map(|(index, card)| (card.person.id, index))
        .collect();
    wanted
        .iter()
        .map(|card| {
            let index = *by_id.get(&card.person.id)?;
            (shown[index] == *card)
                .then(|| by_id.remove(&card.person.id))
                .flatten()
        })
        .collect()
}

/// Brings the grid in line with `ui.persons`, keeping every card that still
/// shows the same thing (and its loaded photo) instead of rebuilding them all.
fn rebuild_grid(ui: &Rc<Ui>) {
    let mode = ui.mode.get();
    let wanted: Vec<CardState> = ui
        .persons
        .borrow()
        .iter()
        .map(|person| CardState {
            checked: match mode {
                Mode::Merge => ui.merge_checked.borrow().contains(&person.id),
                Mode::Unknown => ui.unknown_checked.borrow().contains(&person.id),
                Mode::Normal => false,
            },
            person: person.clone(),
            mode,
        })
        .collect();
    let shown: Vec<CardState> = ui
        .cards
        .borrow()
        .iter()
        .map(|(state, _)| state.clone())
        .collect();
    if shown == wanted {
        return;
    }
    let plan = reuse_plan(&shown, &wanted);
    let mut old: Vec<Option<gtk::FlowBoxChild>> = ui
        .cards
        .take()
        .into_iter()
        .map(|(_, child)| Some(child))
        .collect();
    // An unchanged run at the front stays where it is, so a face landing
    // mid-scan (appended) never touches the cards already there.
    let kept = plan
        .iter()
        .enumerate()
        .take_while(|(index, from)| **from == Some(*index))
        .count();
    for child in old.iter().skip(kept).flatten() {
        ui.grid.remove(child);
    }
    let mut cards = Vec::with_capacity(wanted.len());
    for (index, (state, from)) in wanted.into_iter().zip(plan).enumerate() {
        let child = match from.and_then(|from| old[from].take()) {
            Some(child) => child,
            None => {
                let child = gtk::FlowBoxChild::new();
                child.set_child(Some(&build_card(ui, &state.person)));
                child
            }
        };
        if index >= kept {
            ui.grid.append(&child);
        }
        cards.push((state, child));
    }
    ui.cards.replace(cards);
}

fn build_card(ui: &Rc<Ui>, p: &PersonRow) -> gtk::Widget {
    let pid = p.id;
    let mode = ui.mode.get();
    let checked = match mode {
        Mode::Merge => ui.merge_checked.borrow().contains(&pid),
        Mode::Unknown => ui.unknown_checked.borrow().contains(&pid),
        Mode::Normal => false,
    };

    let pic = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .height_request(160)
        .hexpand(true)
        .css_classes(["tile-thumb"])
        .build();

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&pic));
    let check = gtk::Image::builder()
        .icon_name(if checked {
            "object-select-symbolic"
        } else {
            "checkbox-symbolic"
        })
        .pixel_size(22)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .margin_top(6)
        .margin_start(6)
        .build();
    check.set_visible(mode != Mode::Normal);
    if checked {
        check.add_css_class("gold-accent");
    }
    overlay.add_overlay(&check);

    let name = gtk::Label::builder()
        .label(p.display_name())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .single_line_mode(true)
        .css_classes(["heading"])
        .build();
    if p.has_any_name() {
        name.add_css_class("gold-accent");
    }
    let caption = gtk::Label::builder()
        .label(p.counts())
        .xalign(0.0)
        .css_classes(["tile-caption"])
        .build();
    let edit_hint = gtk::Label::builder()
        .label("Edit name")
        .xalign(0.0)
        .css_classes(["edit-name-hint"])
        .build();

    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .width_request(180)
        .css_classes(["file-tile"])
        .build();
    vbox.append(&overlay);
    vbox.append(&name);
    vbox.append(&caption);
    if ui.mode.get() == Mode::Normal {
        vbox.append(&edit_hint);
    }
    if checked {
        vbox.add_css_class("file-tile-selected");
    }

    let action = if ui.mode.get() == Mode::Normal {
        "Open"
    } else {
        "Select"
    };
    let button = gtk::ToggleButton::builder()
        .has_frame(false)
        .active(checked)
        .tooltip_text(format!("{action} {}", p.display_name()))
        .child(&vbox)
        .build();
    let vbox_weak = vbox.downgrade();
    let check_weak = check.downgrade();
    let ui_g = ui.clone();
    button.connect_clicked(move |button| {
        let (Some(vbox), Some(check)) = (vbox_weak.upgrade(), check_weak.upgrade()) else {
            return;
        };
        match ui_g.mode.get() {
            Mode::Normal => {
                button.set_active(false);
                open_person_detail(&ui_g, pid);
            }
            Mode::Merge => {
                let on = toggle(&ui_g.merge_checked, pid);
                publish_selection(&ui_g, None);
                button.set_active(on);
                update_check_visual(&check, &vbox, on);
                update_bulk_strip(&ui_g);
            }
            Mode::Unknown => {
                let on = toggle(&ui_g.unknown_checked, pid);
                button.set_active(on);
                update_check_visual(&check, &vbox, on);
                update_bulk_strip(&ui_g);
            }
        }
    });

    match p.rep_path.as_deref() {
        Some(source_path) => {
            let (path, bbox) =
                face_thumbnail_source(p.rep_face_id, source_path, p.rep_bbox.as_deref());
            load_card_thumb(
                ui,
                &pic,
                PersonThumbKey {
                    path,
                    bbox,
                    size_bytes: p.rep_size_bytes,
                    modified_bits: p.rep_modified.map(f64::to_bits),
                    file_ref: p.rep_file_ref,
                    content_hash: p.rep_content_hash.clone(),
                    face_revision: p.rep_face_revision.clone(),
                },
            )
        }
        None => pic.set_paintable(person_icon().as_ref()),
    }

    button.upcast()
}

fn toggle(set: &RefCell<HashSet<i64>>, pid: i64) -> bool {
    let mut s = set.borrow_mut();
    if s.contains(&pid) {
        s.remove(&pid);
        false
    } else {
        s.insert(pid);
        true
    }
}

fn update_check_visual(check: &gtk::Image, vbox: &gtk::Box, on: bool) {
    check.set_icon_name(Some(if on {
        "object-select-symbolic"
    } else {
        "checkbox-symbolic"
    }));
    if on {
        check.add_css_class("gold-accent");
        vbox.add_css_class("file-tile-selected");
    } else {
        check.remove_css_class("gold-accent");
        vbox.remove_css_class("file-tile-selected");
    }
}

fn load_card_thumb(ui: &Rc<Ui>, pic: &gtk::Picture, key: PersonThumbKey) {
    if let Some(tex) = ui.thumb_cache.borrow_mut().get(&key) {
        pic.set_paintable(Some(&tex));
        return;
    }
    let rx = request_face_thumbnail(
        &ui.engine,
        pic,
        key.path.clone(),
        key.bbox.clone(),
        CARD_THUMB_PX,
    );
    let pic_weak = pic.downgrade();
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let Ok(ThumbReply::Image(decoded)) = rx.recv().await else {
            return;
        };
        let bytes = decoded.rgba.len();
        let tex = texture_from_decoded(decoded);
        ui.thumb_cache.borrow_mut().insert(key, tex.clone(), bytes);
        if let Some(pic) = pic_weak.upgrade() {
            pic.set_paintable(Some(&tex));
        }
    });
}

/// Reads people again, but only while this page is on screen; otherwise it
/// is marked stale and reads once the next time it is shown.
fn reload(ui: &Rc<Ui>) {
    if !ui.gate.is_mapped() {
        ui.gate.mark_stale();
        return;
    }
    ui.gate.loaded();
    let g = ui.reload_gen.get().wrapping_add(1);
    ui.reload_gen.set(g);
    let rx = read_snapshot_async();
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let snap = rx.recv().await.unwrap_or_default();
        // Latest-wins: a slower earlier read can't clobber a newer one.
        if ui.reload_gen.get() != g {
            return;
        }
        ui.total_faces.set(snap.total_faces);
        set_empty_text(&ui.empty_page, snap.total_images);
        let with_faces: Vec<PersonRow> = snap
            .all_with_faces
            .into_iter()
            .filter(|p| p.face_count > 0)
            .collect();
        let hidden = with_faces.iter().filter(|p| p.is_unknown).count() as i64;
        ui.hidden_unknown.set(hidden);

        let show_hidden = ui.show_hidden.get();
        let visible: Vec<PersonRow> = with_faces
            .iter()
            .filter(|p| !p.is_unknown || show_hidden)
            .cloned()
            .collect();
        let mut map = HashMap::with_capacity(visible.len());
        for p in &visible {
            map.insert(p.id, p.clone());
        }
        *ui.person_by_id.borrow_mut() = map;
        *ui.persons.borrow_mut() = visible;

        refresh_view(&ui);
    });
}

/// One reload shortly after a change; several changes close together share it.
fn schedule_reload_burst(ui: &Rc<Ui>) {
    if ui.reload_queued.replace(true) {
        return;
    }
    let ui = ui.clone();
    glib::timeout_add_local_once(RELOAD_DEBOUNCE, move || {
        ui.reload_queued.set(false);
        reload(&ui);
    });
}

fn begin_person_action(ui: &Rc<Ui>, action: &'static str) -> bool {
    ui.person_actions.begin(action)
}

fn finish_person_action(ui: &Rc<Ui>, action: &'static str) {
    ui.person_actions.finish(action);
}

fn send_cmd(ui: &Rc<Ui>, payload: CommandPayload) -> bool {
    match ui.engine.borrow_mut().send(payload) {
        Ok(()) => true,
        Err(error) => {
            set_status(ui, format!("Command could not be sent: {error}"));
            false
        }
    }
}

fn set_status(ui: &Rc<Ui>, msg: String) {
    ui.status_label.set_text(&msg);
    ui.status_label.set_visible(true);
}

fn show_review_count(ui: &Ui, slot: usize, count: i64) {
    let mut counts = ui.review_counts.get();
    counts[slot] = count;
    ui.review_counts.set(counts);
    let waiting = counts.iter().sum::<i64>();
    ui.review_button
        .set_label(&face_review::button_text(waiting));
    ui.review_button
        .update_property(
            &[gtk::accessible::Property::Label(&face_review::header_text(
                waiting,
            ))],
        );
    ui.review_button.set_visible(waiting > 0);
}

fn refresh_review_count(ui: &Rc<Ui>) {
    if !ui.engine.borrow().is_ready() {
        return;
    }
    for (slot, queue) in [None, Some(Queue::Merges), Some(Queue::Splits)]
        .into_iter()
        .enumerate()
    {
        let weak = Rc::downgrade(ui);
        face_review::count_waiting(&ui.engine, queue.map(Queue::wire), move |waiting| {
            if let Some(ui) = weak.upgrade() {
                show_review_count(&ui, slot, waiting);
            }
        });
    }
}

fn review_panel(ui: &Rc<Ui>, person: Option<i64>) -> Rc<face_review::ReviewPanel> {
    let panel = face_review::ReviewPanel::new(ui.engine.clone(), person);
    let weak = Rc::downgrade(ui);
    let panel_weak = Rc::downgrade(&panel);
    let last = Cell::new(None::<i64>);
    panel.connect_total(move |total| {
        let changed = last
            .replace(Some(total))
            .is_some_and(|previous| previous != total);
        if let Some(panel) = panel_weak.upgrade()
            && person.is_some()
        {
            panel.root.set_visible(total > 0);
        }
        if changed && let Some(ui) = weak.upgrade() {
            refresh_review_count(&ui);
            schedule_reload_burst(&ui);
        }
    });
    panel.reload();
    panel
}

fn queue_panel(ui: &Rc<Ui>, queue: Queue) -> Rc<face_queues::QueuePanel> {
    let panel = face_queues::QueuePanel::new(ui.engine.clone(), queue);
    let weak = Rc::downgrade(ui);
    panel.connect_changed(move || {
        if let Some(ui) = weak.upgrade() {
            refresh_review_count(&ui);
            schedule_reload_burst(&ui);
        }
    });
    panel.reload();
    panel
}

fn first_waiting(counts: [i64; 3]) -> usize {
    counts.iter().position(|count| *count > 0).unwrap_or(0)
}

fn open_face_review(ui: &Rc<Ui>) {
    let dialog = adw::Dialog::new();
    dialog.set_title("Review suggestions");
    dialog.set_content_width(760);
    dialog.set_content_height(620);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let faces = review_panel(ui, None);
    let merges = queue_panel(ui, Queue::Merges);
    let splits = queue_panel(ui, Queue::Splits);
    let counts = ui.review_counts.get();
    let titles: Vec<String> = face_queues::QUEUE_TITLES
        .iter()
        .zip(counts)
        .map(|(title, count)| face_queues::tab_text(title, count))
        .collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let selected = first_waiting(counts);
    let switcher = crate::v3::Segmented::new(&titles, selected);
    switcher.root.set_halign(gtk::Align::Start);
    switcher
        .root
        .update_property(&[gtk::accessible::Property::Label(
            "Which suggestions to review",
        )]);
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::None)
        .vhomogeneous(false)
        .build();
    let pages: [gtk::Widget; 3] = [
        faces.root.clone().upcast(),
        merges.root.clone().upcast(),
        splits.root.clone().upcast(),
    ];
    for page in &pages {
        stack.add_child(page);
    }
    stack.set_visible_child(&pages[selected]);
    let tab_updater = |index: usize| {
        let switcher = Rc::downgrade(&switcher);
        move |total: i64| {
            if let Some(switcher) = switcher.upgrade() {
                let title = face_queues::QUEUE_TITLES[index];
                switcher.set_label(index, &face_queues::tab_text(title, total));
            }
        }
    };
    faces.connect_total(tab_updater(0));
    merges.connect_total(tab_updater(1));
    splits.connect_total(tab_updater(2));
    {
        let (faces, splits) = (Rc::downgrade(&faces), Rc::downgrade(&splits));
        merges.connect_changed(move || {
            faces.upgrade().inspect(|panel| panel.reload());
            splits.upgrade().inspect(|panel| panel.reload());
        });
    }
    {
        let (faces, merges) = (Rc::downgrade(&faces), Rc::downgrade(&merges));
        splits.connect_changed(move || {
            faces.upgrade().inspect(|panel| panel.reload());
            merges.upgrade().inspect(|panel| panel.reload());
        });
    }
    {
        let stack = stack.clone();
        switcher.connect_changed(move |index| {
            if let Some(page) = pages.get(index) {
                stack.set_visible_child(page);
                face_review::reveal(page);
            }
        });
    }
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&stack)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    content.append(&switcher.root);
    content.append(&scroll);
    toolbar.set_content(Some(&content));
    dialog.set_child(Some(&toolbar));
    let keep = RefCell::new(Some((faces, merges, splits, switcher)));
    let weak = Rc::downgrade(ui);
    dialog.connect_closed(move |_| {
        keep.borrow_mut().take();
        if let Some(ui) = weak.upgrade() {
            refresh_review_count(&ui);
        }
    });
    dialog.present(Some(&ui.anchor));
}

fn start_clustering(ui: &Rc<Ui>) {
    let generation = match ui.face_clustering.borrow_mut().begin() {
        Ok(generation) => generation,
        Err(message) => {
            set_status(ui, message.to_string());
            refresh_view(ui);
            return;
        }
    };
    set_status(ui, "Grouping faces into people…".to_string());
    refresh_view(ui);
    if !send_cmd(ui, CommandPayload::RunFaceClustering(Empty {})) {
        ui.face_clustering.borrow_mut().finish_if(generation);
        refresh_view(ui);
    }
}

fn set_person_dialog_busy(
    group: &adw::PreferencesGroup,
    unknown_check: &gtk::CheckButton,
    done_button: &gtk::Button,
    mark_button: &gtk::Button,
    discard_button: &gtk::Button,
    busy: bool,
) {
    group.set_sensitive(!busy);
    unknown_check.set_sensitive(!busy);
    done_button.set_sensitive(!busy);
    mark_button.set_sensitive(!busy);
    discard_button.set_sensitive(!busy);
}

fn show_person_dialog_error(ui: &Rc<Ui>, label: &gtk::Label, message: String) {
    label.set_text(&message);
    label.set_visible(true);
    set_status(ui, message);
}

fn open_person_detail(ui: &Rc<Ui>, pid: i64) {
    let person = match ui.person_by_id.borrow().get(&pid).cloned() {
        Some(p) => p,
        None => return,
    };

    let dialog = adw::Dialog::new();
    publish_selection(ui, Some(pid));
    let closing = Rc::downgrade(ui);
    let review_slot: Rc<RefCell<Option<Rc<face_review::ReviewPanel>>>> =
        Rc::new(RefCell::new(None));
    let review_keep = review_slot.clone();
    dialog.connect_closed(move |_| {
        review_keep.borrow_mut().take();
        if let Some(ui) = closing.upgrade() {
            publish_selection(&ui, None);
        }
    });
    dialog.set_title(&person.display_name());
    dialog.set_content_width(760);
    dialog.set_content_height(640);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let subtitle = gtk::Label::builder()
        .label(person.counts())
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    body.append(&subtitle);

    let group = adw::PreferencesGroup::new();
    let unknown_check = gtk::CheckButton::with_label("I don't know who this is");
    unknown_check.set_active(person.is_unknown);
    unknown_check.set_tooltip_text(Some(
        "Hides this person and leaves them out of descriptions. Their photos stay in the library.",
    ));
    let title_row = adw::EntryRow::builder()
        .title("Title (Uncle, Grandma…)")
        .build();
    let first_row = adw::EntryRow::builder().title("First name").build();
    let middle_row = adw::EntryRow::builder().title("Middle name").build();
    let last_row = adw::EntryRow::builder().title("Last name").build();
    let suffix_row = adw::EntryRow::builder().title("Suffix (Jr, III…)").build();
    title_row.set_text(person.title.as_deref().unwrap_or(""));
    first_row.set_text(
        person
            .first_name
            .as_deref()
            .or(person.name.as_deref())
            .unwrap_or(""),
    );
    middle_row.set_text(person.middle_name.as_deref().unwrap_or(""));
    last_row.set_text(person.last_name.as_deref().unwrap_or(""));
    suffix_row.set_text(person.suffix.as_deref().unwrap_or(""));
    group.add(&title_row);
    group.add(&first_row);
    group.add(&middle_row);
    group.add(&last_row);
    group.add(&suffix_row);
    group.set_visible(!person.is_unknown);
    body.append(&unknown_check);
    body.append(&group);
    let error_label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .selectable(true)
        .visible(false)
        .css_classes(["error"])
        .build();
    body.append(&error_label);

    let btn_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    let mark_btn = gtk::Button::with_label("I don't know who this is");
    let btn_spacer = gtk::Box::builder().hexpand(true).build();
    let discard_btn = gtk::Button::with_label("Discard changes");
    let done_btn = gtk::Button::builder()
        .label("Done")
        .css_classes(["gold-button"])
        .build();
    btn_row.append(&mark_btn);
    btn_row.append(&btn_spacer);
    btn_row.append(&discard_btn);
    btn_row.append(&done_btn);
    body.append(&btn_row);
    let review = review_panel(ui, Some(pid));
    review.root.set_visible(false);
    body.append(&review.root);
    *review_slot.borrow_mut() = Some(review);

    // A virtualized grid: only tiles on screen exist, and a recycled tile
    // drops its pending crop and bitmap (a person can have 500 photos).
    let photos = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
    let photo_factory = gtk::SignalListItemFactory::new();
    photo_factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&build_photo_tile()));
        }
    });
    {
        let engine = ui.engine.clone();
        photo_factory.connect_bind(move |_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                bind_photo_tile(&engine, item);
            }
        });
    }
    photo_factory.connect_unbind(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            unbind_photo_tile(item);
        }
    });
    let none_selection = gtk::NoSelection::new(Some(photos.clone()));
    let multi_selection = gtk::MultiSelection::new(Some(photos.clone()));
    let photo_grid = gtk::GridView::builder()
        .model(&none_selection)
        .factory(&photo_factory)
        .min_columns(2)
        .max_columns(6)
        .css_classes(["fileid-tab"])
        .build();
    let photos_scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&photo_grid)
        .build();
    let select_mode = Rc::new(Cell::new(false));
    let select_btn = crate::v3::secondary("Select photos", false);
    select_btn.set_tooltip_text(Some(
        "Move photos that show someone else to the right person",
    ));
    let picked_label = crate::v3::mono("", "v3-mono-11");
    let move_btn = crate::v3::primary("Move to another person…", true);
    let cancel_select = crate::v3::secondary("Cancel", false);
    let move_status = crate::v3::meta("");
    move_status.set_wrap(true);
    move_status.set_xalign(0.0);
    move_status.set_visible(false);
    let move_bar = crate::v3::hbox(8);
    move_bar.append(&move_status);
    move_status.set_hexpand(true);
    move_bar.append(&picked_label);
    move_bar.append(&move_btn);
    move_bar.append(&cancel_select);
    move_bar.append(&select_btn);
    let sync_move_bar: Rc<dyn Fn()> = Rc::new(clone!(
        #[strong]
        select_mode,
        #[weak]
        photos,
        #[weak]
        multi_selection,
        #[weak]
        select_btn,
        #[weak]
        picked_label,
        #[weak]
        move_btn,
        #[weak]
        cancel_select,
        move || {
            let picking = select_mode.get();
            let count = multi_selection.selection().size() as usize;
            select_btn.set_visible(!picking && photos.n_items() >= 2);
            picked_label.set_visible(picking);
            move_btn.set_visible(picking);
            cancel_select.set_visible(picking);
            picked_label.set_label(&actions::selected_label(count));
            move_btn.set_sensitive(count > 0);
        }
    ));
    sync_move_bar();
    photos.connect_items_changed(clone!(
        #[strong]
        sync_move_bar,
        move |_, _, _, _| sync_move_bar()
    ));
    multi_selection.connect_selection_changed(clone!(
        #[strong]
        sync_move_bar,
        move |_, _, _| sync_move_bar()
    ));
    select_btn.connect_clicked(clone!(
        #[strong]
        select_mode,
        #[strong]
        sync_move_bar,
        #[weak]
        photo_grid,
        #[weak]
        multi_selection,
        #[weak]
        move_status,
        move |_| {
            multi_selection.unselect_all();
            photo_grid.set_model(Some(&multi_selection));
            select_mode.set(true);
            move_status.set_visible(false);
            sync_move_bar();
        }
    ));
    let leave_select: Rc<dyn Fn()> = Rc::new(clone!(
        #[strong]
        select_mode,
        #[strong]
        sync_move_bar,
        #[weak]
        photo_grid,
        #[weak]
        multi_selection,
        #[weak]
        none_selection,
        move || {
            select_mode.set(false);
            multi_selection.unselect_all();
            photo_grid.set_model(Some(&none_selection));
            sync_move_bar();
        }
    ));
    cancel_select.connect_clicked(clone!(
        #[strong]
        leave_select,
        move |_| leave_select()
    ));
    {
        let ui = ui.clone();
        let source_name = person.display_name();
        let (photos, multi_selection, leave_select, move_status) = (
            photos.downgrade(),
            multi_selection.downgrade(),
            leave_select.clone(),
            move_status.downgrade(),
        );
        move_btn.connect_clicked(move |button| {
            let (Some(photos), Some(multi)) = (photos.upgrade(), multi_selection.upgrade()) else {
                return;
            };
            let faces: Vec<i64> = (0..photos.n_items())
                .filter(|index| multi.is_selected(*index))
                .filter_map(|index| photos.item(index).and_downcast::<glib::BoxedAnyObject>())
                .map(|object| object.borrow::<PersonFace>().face_id)
                .collect();
            if faces.is_empty() {
                return;
            }
            let (photos, leave_select, move_status) = (
                photos.downgrade(),
                leave_select.clone(),
                move_status.clone(),
            );
            let done: Rc<dyn Fn(String)> = Rc::new(move |text| {
                leave_select();
                if let Some(label) = move_status.upgrade() {
                    label.set_label(&text);
                    label.set_visible(true);
                }
                let rx = read_person_files_async(pid);
                let photos = photos.clone();
                glib::MainContext::default().spawn_local(async move {
                    let files = rx.recv().await.unwrap_or_default();
                    if let Some(photos) = photos.upgrade() {
                        let items: Vec<glib::BoxedAnyObject> =
                            files.into_iter().map(glib::BoxedAnyObject::new).collect();
                        photos.splice(0, photos.n_items(), &items);
                    }
                });
            });
            open_move_target_picker(&ui, pid, &source_name, faces, button, done);
        });
    }
    body.append(&move_bar);
    body.append(&photos_scroll);

    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));

    dialog.set_can_close(false);
    let lifecycle = Rc::new(PersonDialogLifecycle::default());
    {
        let dialog = dialog.clone();
        let lifecycle = lifecycle.clone();
        let ui = ui.clone();
        let error_label = error_label.clone();
        discard_btn.connect_clicked(move |_| {
            if lifecycle.operation.get() != PersonDialogOperation::Idle {
                return;
            }
            let failed = error_label.is_visible();
            dialog.set_can_close(true);
            dialog.close();
            if failed {
                reload(&ui);
            }
        });
    }

    {
        let ui = ui.clone();
        let lifecycle = lifecycle.clone();
        let group = group.clone();
        let done_btn = done_btn.clone();
        let mark_btn = mark_btn.clone();
        let unknown_check = unknown_check.clone();
        let discard_btn = discard_btn.clone();
        let error_label = error_label.clone();
        let (t, f, m, l, s) = (
            title_row.clone(),
            first_row.clone(),
            middle_row.clone(),
            last_row.clone(),
            suffix_row.clone(),
        );
        dialog.connect_close_attempt(move |dialog| {
            if unknown_check.is_active() {
                mark_btn.emit_clicked();
                return;
            }
            if !lifecycle.begin(PersonDialogOperation::Renaming) {
                return;
            }
            error_label.set_visible(false);
            if !begin_person_action(&ui, "renamePerson") {
                lifecycle.reset();
                show_person_dialog_error(
                    &ui,
                    &error_label,
                    "Another person rename is still saving.".to_string(),
                );
                return;
            }
            let payload = RenamePersonPayload {
                person_id: pid,
                title: norm(t.text().as_str()),
                first_name: norm(f.text().as_str()),
                middle_name: norm(m.text().as_str()),
                last_name: norm(l.text().as_str()),
                suffix: norm(s.text().as_str()),
            };
            let events = ui.engine.borrow_mut().subscribe();
            set_person_dialog_busy(
                &group,
                &unknown_check,
                &done_btn,
                &mark_btn,
                &discard_btn,
                true,
            );
            let sent = ui
                .engine
                .borrow_mut()
                .send(CommandPayload::RenamePerson(payload));
            if let Err(error) = sent {
                finish_person_action(&ui, "renamePerson");
                lifecycle.reset();
                set_person_dialog_busy(
                    &group,
                    &unknown_check,
                    &done_btn,
                    &mark_btn,
                    &discard_btn,
                    false,
                );
                show_person_dialog_error(
                    &ui,
                    &error_label,
                    format!("Couldn't save person: {error}"),
                );
                return;
            }
            set_status(&ui, "Saving person…".to_string());
            let ui = ui.clone();
            let lifecycle = lifecycle.clone();
            let dialog = dialog.clone();
            let group = group.clone();
            let done_btn = done_btn.clone();
            let mark_btn = mark_btn.clone();
            let unknown_check = unknown_check.clone();
            let discard_btn = discard_btn.clone();
            let error_label = error_label.clone();
            glib::MainContext::default().spawn_local(async move {
                let mut handled = false;
                let _deadline = events.deadline(Duration::from_secs(PERSON_SAVE_TIMEOUT_SECS));
                while let Ok(event) = events.recv().await {
                    match &*event {
                        EngineEvent::BulkActionResult(result) => {
                            match classify_rename_terminal(result, pid) {
                                RenameTerminal::Ignore => continue,
                                RenameTerminal::Success => {
                                    finish_person_action(&ui, "renamePerson");
                                    lifecycle.complete();
                                    set_status(&ui, "Person saved.".to_string());
                                    schedule_reload_burst(&ui);
                                    dialog.set_can_close(true);
                                    dialog.close();
                                }
                                RenameTerminal::Failure => {
                                    finish_person_action(&ui, "renamePerson");
                                    lifecycle.reset();
                                    set_person_dialog_busy(
                                        &group,
                                        &unknown_check,
                                        &done_btn,
                                        &mark_btn,
                                        &discard_btn,
                                        false,
                                    );
                                    let detail = result
                                        .messages
                                        .iter()
                                        .find(|item| !item.ok)
                                        .and_then(|item| item.message.as_deref())
                                        .unwrap_or("FileID couldn't save the change");
                                    show_person_dialog_error(
                                        &ui,
                                        &error_label,
                                        format!("Couldn't save person: {detail}"),
                                    );
                                }
                            }
                            handled = true;
                            break;
                        }
                        EngineEvent::Exited => {
                            finish_person_action(&ui, "renamePerson");
                            lifecycle.reset();
                            set_person_dialog_busy(
                                &group,
                                &unknown_check,
                                &done_btn,
                                &mark_btn,
                                &discard_btn,
                                false,
                            );
                            show_person_dialog_error(
                                &ui,
                                &error_label,
                                "Couldn't save person: FileID restarted. Try again.".to_string(),
                            );
                            handled = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if !handled {
                    finish_person_action(&ui, "renamePerson");
                    lifecycle.reset();
                    set_person_dialog_busy(
                        &group,
                        &unknown_check,
                        &done_btn,
                        &mark_btn,
                        &discard_btn,
                        false,
                    );
                    show_person_dialog_error(
                        &ui,
                        &error_label,
                        "Couldn't save person: FileID restarted. Try again.".to_string(),
                    );
                }
            });
        });
    }
    {
        let group = group.clone();
        unknown_check.connect_toggled(move |check| {
            group.set_visible(!check.is_active());
        });
    }
    {
        let dialog = dialog.clone();
        done_btn.connect_clicked(move |_| {
            dialog.close();
        });
    }
    {
        let ui = ui.clone();
        let lifecycle = lifecycle.clone();
        let dialog = dialog.clone();
        let group = group.clone();
        let done_btn = done_btn.clone();
        let mark_btn = mark_btn.clone();
        let unknown_check = unknown_check.clone();
        let discard_btn = discard_btn.clone();
        let error_label = error_label.clone();
        mark_btn.clone().connect_clicked(move |_| {
            if !lifecycle.begin(PersonDialogOperation::MarkingUnknown) {
                return;
            }
            error_label.set_visible(false);
            if !begin_person_action(&ui, "markPersonsAsUnknown") {
                lifecycle.reset();
                show_person_dialog_error(
                    &ui,
                    &error_label,
                    "Another Mark Unknown action is still saving.".to_string(),
                );
                return;
            }
            let events = ui.engine.borrow_mut().subscribe();
            set_person_dialog_busy(
                &group,
                &unknown_check,
                &done_btn,
                &mark_btn,
                &discard_btn,
                true,
            );
            let sent = ui
                .engine
                .borrow_mut()
                .send(CommandPayload::MarkPersonsAsUnknown(
                    MarkPersonsAsUnknownPayload {
                        person_ids: vec![pid],
                    },
                ));
            if let Err(error) = sent {
                finish_person_action(&ui, "markPersonsAsUnknown");
                lifecycle.reset();
                set_person_dialog_busy(
                    &group,
                    &unknown_check,
                    &done_btn,
                    &mark_btn,
                    &discard_btn,
                    false,
                );
                show_person_dialog_error(
                    &ui,
                    &error_label,
                    format!("Couldn't mark as unknown: {error}"),
                );
                return;
            }
            set_status(&ui, "Saving…".to_string());
            let ui = ui.clone();
            let lifecycle = lifecycle.clone();
            let dialog = dialog.clone();
            let group = group.clone();
            let done_btn = done_btn.clone();
            let mark_btn = mark_btn.clone();
            let unknown_check = unknown_check.clone();
            let discard_btn = discard_btn.clone();
            let error_label = error_label.clone();
            glib::MainContext::default().spawn_local(async move {
                let mut handled = false;
                let _deadline = events.deadline(Duration::from_secs(PERSON_SAVE_TIMEOUT_SECS));
                while let Ok(event) = events.recv().await {
                    match &*event {
                        EngineEvent::BulkActionResult(result) => {
                            match classify_person_terminal(result, "markPersonsAsUnknown", pid) {
                                RenameTerminal::Ignore => continue,
                                RenameTerminal::Success => {
                                    finish_person_action(&ui, "markPersonsAsUnknown");
                                    lifecycle.complete();
                                    set_status(&ui, "Marked as unknown.".to_string());
                                    schedule_reload_burst(&ui);
                                    dialog.set_can_close(true);
                                    dialog.close();
                                }
                                RenameTerminal::Failure => {
                                    finish_person_action(&ui, "markPersonsAsUnknown");
                                    lifecycle.reset();
                                    set_person_dialog_busy(
                                        &group,
                                        &unknown_check,
                                        &done_btn,
                                        &mark_btn,
                                        &discard_btn,
                                        false,
                                    );
                                    let message = result
                                        .messages
                                        .iter()
                                        .find_map(|item| {
                                            (!item.ok).then_some(item.message.as_deref()).flatten()
                                        })
                                        .unwrap_or("FileID didn't confirm the change. Try again.");
                                    show_person_dialog_error(
                                        &ui,
                                        &error_label,
                                        format!("Couldn't mark as unknown: {message}"),
                                    );
                                }
                            }
                            handled = true;
                            break;
                        }
                        EngineEvent::Exited => {
                            finish_person_action(&ui, "markPersonsAsUnknown");
                            lifecycle.reset();
                            set_person_dialog_busy(
                                &group,
                                &unknown_check,
                                &done_btn,
                                &mark_btn,
                                &discard_btn,
                                false,
                            );
                            show_person_dialog_error(
                                &ui,
                                &error_label,
                                "Couldn't mark as unknown: FileID restarted. Try again."
                                    .to_string(),
                            );
                            handled = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if !handled {
                    finish_person_action(&ui, "markPersonsAsUnknown");
                    lifecycle.reset();
                    set_person_dialog_busy(
                        &group,
                        &unknown_check,
                        &done_btn,
                        &mark_btn,
                        &discard_btn,
                        false,
                    );
                    show_person_dialog_error(
                        &ui,
                        &error_label,
                        "Couldn't mark as unknown: FileID restarted. Try again.".to_string(),
                    );
                }
            });
        });
    }

    dialog.present(Some(&ui.anchor));

    let rx = read_person_files_async(pid);
    let photos_weak = photos.downgrade();
    glib::MainContext::default().spawn_local(async move {
        let files = rx.recv().await.unwrap_or_default();
        let Some(photos) = photos_weak.upgrade() else {
            return;
        };
        let items: Vec<glib::BoxedAnyObject> =
            files.into_iter().map(glib::BoxedAnyObject::new).collect();
        photos.splice(0, photos.n_items(), &items);
    });

    // A scan or face grouping that finishes while the dialog is open can
    // give this person new photos; the grid is replaced only if they changed.
    let events = ui.engine.borrow_mut().subscribe();
    let photos_weak = photos.downgrade();
    glib::MainContext::default().spawn_local(async move {
        while let Ok(event) = events.recv().await {
            if photos_weak.upgrade().is_none() {
                return;
            }
            if !matches!(
                *event,
                EngineEvent::ScanComplete(_) | EngineEvent::FaceClusteringComplete(_)
            ) {
                continue;
            }
            let photos_weak = photos_weak.clone();
            glib::MainContext::default().spawn_local(async move {
                let files = read_person_files_async(pid)
                    .recv()
                    .await
                    .unwrap_or_default();
                let Some(photos) = photos_weak.upgrade() else {
                    return;
                };
                let shown: Vec<i64> = (0..photos.n_items())
                    .filter_map(|index| photos.item(index).and_downcast::<glib::BoxedAnyObject>())
                    .map(|object| object.borrow::<PersonFace>().face_id)
                    .collect();
                if !person_photos_changed(&shown, &files) {
                    return;
                }
                let items: Vec<glib::BoxedAnyObject> =
                    files.into_iter().map(glib::BoxedAnyObject::new).collect();
                photos.splice(0, photos.n_items(), &items);
            });
        }
    });
}

/// Lists every other person; picking one moves `faces` there with `reassignFace`.
fn open_move_target_picker(
    ui: &Rc<Ui>,
    source: i64,
    source_name: &str,
    faces: Vec<i64>,
    anchor: &gtk::Button,
    done: Rc<dyn Fn(String)>,
) {
    let mut targets: Vec<PersonRow> = ui
        .persons
        .borrow()
        .iter()
        .filter(|p| p.id != source)
        .cloned()
        .collect();
    targets.sort_by(|a, b| {
        b.has_any_name()
            .cmp(&a.has_any_name())
            .then(b.file_count.cmp(&a.file_count))
            .then(a.id.cmp(&b.id))
    });
    let dialog = adw::Dialog::new();
    dialog.set_title(&actions::move_title(faces.len()));
    dialog.set_content_width(480);
    dialog.set_content_height(440);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let body = crate::v3::vbox(10);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.append(&crate::v3::label(
        &actions::move_title(faces.len()),
        &["title-3"],
    ));
    body.append(&crate::v3::wrapped(
        &actions::move_hint(source_name),
        &["dim-label"],
    ));
    let listbox = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    if targets.is_empty() {
        body.append(&crate::v3::wrapped(
            "There is no one else to move them to yet. Group faces again after more photos are added.",
            &["dim-label"],
        ));
    }
    for target in &targets {
        let row = adw::ActionRow::builder()
            .title(target.display_name())
            .subtitle(target.counts())
            .activatable(true)
            .build();
        let icon = gtk::Image::from_icon_name("avatar-default-symbolic");
        icon.add_css_class("gold-accent");
        row.add_prefix(&icon);
        let (ui, dialog, faces, done) = (ui.clone(), dialog.clone(), faces.clone(), done.clone());
        let (target_id, target_name) = (target.id, target.display_name());
        let busy = Rc::new(Cell::new(false));
        row.connect_activated(move |_| {
            if busy.replace(true) {
                return;
            }
            dialog.close();
            let payloads = faces
                .iter()
                .map(|face| {
                    CommandPayload::ReassignFace(ReassignFacePayload {
                        face_id: *face,
                        destination_person_id: Some(target_id),
                        create_new_person: false,
                    })
                })
                .collect();
            set_status(&ui, "Moving photos…".to_string());
            let (ui, faces, done, target_name) =
                (ui.clone(), faces.len(), done.clone(), target_name.clone());
            glib::MainContext::default().spawn_local(async move {
                let timeout = 30 + (faces / 10) as u32;
                let results =
                    actions::send_and_collect(&ui.engine, payloads, "reassignFace", timeout).await;
                let text = match results {
                    Some(results) => {
                        let moved: usize = results.iter().map(|r| r.succeeded as usize).sum();
                        actions::move_status(
                            moved,
                            faces.saturating_sub(moved),
                            &target_name,
                            actions::first_failure(&results).as_deref(),
                        )
                    }
                    None => "Couldn't move the photos: FileID isn't ready. Try again.".to_owned(),
                };
                set_status(&ui, text.clone());
                done(text);
                schedule_reload_burst(&ui);
            });
        });
        listbox.append(&row);
    }
    body.append(&crate::v3::scroller(&listbox));
    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(anchor));
}

/// An empty read (the person was merged away, or the read failed) keeps the
/// photos already on screen.
fn person_photos_changed(shown: &[i64], fresh: &[PersonFace]) -> bool {
    !fresh.is_empty()
        && !shown
            .iter()
            .copied()
            .eq(fresh.iter().map(|face| face.face_id))
}

fn build_photo_tile() -> gtk::Box {
    let pic = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .height_request(118)
        .width_request(118)
        .css_classes(["tile-thumb"])
        .build();
    let name = gtk::Label::builder()
        .xalign(0.5)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .max_width_chars(14)
        .single_line_mode(true)
        .css_classes(["tile-caption"])
        .build();
    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .css_classes(["file-tile"])
        .build();
    vbox.append(&pic);
    vbox.append(&name);
    vbox
}

thread_local! {
    static PHOTO_TOKENS: RefCell<HashMap<usize, CancelToken>> = RefCell::new(HashMap::new());
}

fn photo_tile_parts(item: &gtk::ListItem) -> Option<(gtk::Picture, gtk::Label)> {
    let vbox = item.child()?;
    let pic = vbox.first_child()?.downcast::<gtk::Picture>().ok()?;
    let name = pic.next_sibling()?.downcast::<gtk::Label>().ok()?;
    Some((pic, name))
}

fn bind_photo_tile(engine: &Rc<RefCell<EngineClient>>, item: &gtk::ListItem) {
    let Some(face) = item
        .item()
        .and_downcast::<glib::BoxedAnyObject>()
        .map(|object| object.borrow::<PersonFace>().clone())
    else {
        return;
    };
    let Some((pic, name)) = photo_tile_parts(item) else {
        return;
    };
    name.set_text(&crate::v3::file_name(&face.path));
    name.set_tooltip_text(Some(&format!(
        "File #{}, face #{}",
        face.file_id, face.face_id
    )));
    pic.set_paintable(None::<&gtk::gdk::Texture>);
    let cancel = CancelToken::default();
    let key = item.as_ptr() as usize;
    if let Some(previous) =
        PHOTO_TOKENS.with_borrow_mut(|tokens| tokens.insert(key, cancel.clone()))
    {
        previous.store(true, std::sync::atomic::Ordering::Release);
    }
    let (thumbnail_path, thumbnail_bbox) =
        face_thumbnail_source(Some(face.face_id), &face.path, face.bbox.as_deref());
    let rx = engine.borrow().request_decode(
        move || cropped_texture(&thumbnail_path, thumbnail_bbox.as_deref(), PHOTO_THUMB_PX),
        cancel.clone(),
    );
    let pic_weak = pic.downgrade();
    glib::MainContext::default().spawn_local(async move {
        let Ok(ThumbReply::Image(decoded)) = rx.recv().await else {
            return;
        };
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        if let Some(pic) = pic_weak.upgrade() {
            pic.set_paintable(Some(&texture_from_decoded(decoded)));
        }
    });
}

fn unbind_photo_tile(item: &gtk::ListItem) {
    let key = item.as_ptr() as usize;
    if let Some(token) = PHOTO_TOKENS.with_borrow_mut(|tokens| tokens.remove(&key)) {
        token.store(true, std::sync::atomic::Ordering::Release);
    }
    if let Some((pic, _)) = photo_tile_parts(item) {
        pic.set_paintable(None::<&gtk::gdk::Texture>);
    }
}

fn open_merge_target_picker(ui: &Rc<Ui>) {
    let ids: Vec<i64> = ui.merge_checked.borrow().iter().copied().collect();
    if ids.len() < 2 {
        return;
    }
    let mut candidates: Vec<PersonRow> = {
        let map = ui.person_by_id.borrow();
        ids.iter().filter_map(|id| map.get(id).cloned()).collect()
    };
    // Named first (alphabetical), then unnamed (by photo count desc).
    candidates.sort_by(|a, b| {
        b.has_any_name()
            .cmp(&a.has_any_name())
            .then(b.file_count.cmp(&a.file_count))
            .then(a.id.cmp(&b.id))
    });

    let dialog = adw::Dialog::new();
    dialog.set_title("Merge into…");
    dialog.set_content_width(480);
    dialog.set_content_height(440);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    let info = gtk::Label::builder()
        .label(
            "Choose the card to keep. Photos from the other cards move into it, and those cards \
             go away.",
        )
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    body.append(&info);

    let listbox = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for cand in &candidates {
        let row = adw::ActionRow::builder()
            .title(cand.display_name())
            .subtitle(cand.counts())
            .activatable(true)
            .build();
        let icon = gtk::Image::from_icon_name("avatar-default-symbolic");
        icon.add_css_class("gold-accent");
        row.add_prefix(&icon);

        let target_id = cand.id;
        let ui2 = ui.clone();
        let ids2 = ids.clone();
        let dialog2 = dialog.clone();
        row.connect_activated(move |_| {
            if ui2.merge_results_pending.get() > 0 {
                set_status(&ui2, "Wait for the current merge to finish.".to_string());
                return;
            }
            let (ui2, ids2, dialog2) = (ui2.clone(), ids2.clone(), dialog2.clone());
            actions::confirm_merge(&dialog2.clone(), move || {
                if ui2.merge_results_pending.get() > 0 {
                    set_status(&ui2, "Wait for the current merge to finish.".to_string());
                    return;
                }
                ui2.merge_failed.set(false);
                let sources: Vec<i64> = ids2
                    .iter()
                    .copied()
                    .filter(|source| *source != target_id)
                    .collect();
                ui2.merge_results_pending.set(sources.len());
                let faces_rx = actions::read_face_ids(sources.clone());
                let (ui3, dialog3, total) = (ui2.clone(), dialog2.clone(), ids2.len());
                glib::MainContext::default().spawn_local(async move {
                    let faces = faces_rx.recv().await.unwrap_or_default();
                    let sent = send_merges(&ui3, target_id, &sources, &faces);
                    ui3.merge_results_pending.set(sent);
                    if sent < sources.len() {
                        ui3.merge_failed.set(true);
                    }
                    if sent > 0 {
                        let status = if sent == sources.len() {
                            format!("Combining {total} cards into one…")
                        } else {
                            format!(
                                "Merged {sent} of {} cards. FileID restarted before the rest.",
                                sources.len()
                            )
                        };
                        set_status(&ui3, status);
                        set_mode(&ui3, Mode::Normal);
                        dialog3.close();
                    }
                });
            });
        });
        listbox.append(&row);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&listbox)
        .build();
    body.append(&scroll);
    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(&ui.anchor));
}

/// Sends one `mergeClusters` per source and journals each so a confirmed
/// merge can be undone. Returns how many were sent.
fn send_merges(ui: &Rc<Ui>, destination: i64, sources: &[i64], faces: &[(i64, Vec<i64>)]) -> usize {
    let name = |id: i64| {
        ui.person_by_id
            .borrow()
            .get(&id)
            .map(PersonRow::display_name)
            .unwrap_or_else(|| format!("Person #{id}"))
    };
    let mut sent = 0;
    for &source in sources {
        let record = MergeRecord {
            source,
            destination,
            source_name: name(source),
            destination_name: name(destination),
            faces: faces
                .iter()
                .find(|(id, _)| *id == source)
                .map(|(_, f)| f.clone())
                .unwrap_or_default(),
            operation: None,
            entry: None,
        };
        let command = CommandPayload::MergeClusters(MergeClustersPayload {
            source_person_id: source,
            destination_person_id: destination,
        });
        let sent_id = ui.engine.borrow_mut().send_with_id(command);
        let command_id = match sent_id {
            Ok(id) => id,
            Err(error) => {
                set_status(ui, format!("Command could not be sent: {error}"));
                break;
            }
        };
        ui.merge_journal.borrow_mut().push_back(record);
        super::merge_ledger::sent(
            super::merge_ledger::Owner::People,
            command_id,
            source,
            destination,
        );
        sent += 1;
    }
    sent
}

fn take_journaled(
    journal: &mut VecDeque<MergeRecord>,
    source: i64,
    destination: i64,
) -> Option<MergeRecord> {
    let index = journal
        .iter()
        .position(|record| record.source == source && record.destination == destination)?;
    journal.remove(index)
}

/// The helper stopped before answering: nothing sent is coming back, so the
/// merge controls must not stay locked behind results that will never land.
fn abandon_merges(ui: &Rc<Ui>) {
    super::merge_ledger::clear();
    ui.merge_journal.borrow_mut().clear();
    let waiting = ui.merge_results_pending.replace(0);
    for pending in ui.pending_suggestions.borrow_mut().drain(..) {
        if let Some(button) = pending.button.upgrade() {
            button.set_sensitive(true);
            button.set_label("Merge");
        }
    }
    if waiting > 0 {
        set_status(
            ui,
            "FileID restarted before the merge finished. Check the cards, then try again."
                .to_string(),
        );
        schedule_reload_burst(ui);
    }
}

fn refresh_undo_merge(ui: &Rc<Ui>) {
    let last = ui.merge_undo.borrow().last().cloned();
    ui.undo_merge_button.set_visible(last.is_some());
    if let Some(record) = last {
        ui.undo_merge_button
            .set_tooltip_text(Some(&actions::undo_merge_label(
                &record.source_name,
                &record.destination_name,
            )));
    }
}

/// Splits the last merged-in card back out: through the engine's own undo
/// record when the merge returned one, else by moving the faces back
/// (`revertMerge`).
fn undo_last_merge(ui: &Rc<Ui>) {
    let Some(record) = ui.merge_undo.borrow().last().cloned() else {
        return;
    };
    let entry = record.entry;
    undo_merge_record(ui, record, entry);
}

/// Lists a confirmed merge in Recent changes, so Ctrl+Z splits it back out.
fn record_merge_change(ui: &Rc<Ui>, record: &MergeRecord) -> Option<u64> {
    let slot = Rc::new(Cell::new(None::<u64>));
    let reverse: crate::changes::Reverse = {
        let weak = Rc::downgrade(ui);
        let record = record.clone();
        let slot = slot.clone();
        Rc::new(move || {
            weak.upgrade()
                .is_some_and(|ui| undo_merge_record(&ui, record.clone(), slot.get()))
        })
    };
    let entry = crate::changes::record(
        1,
        || {
            format!(
                "Merged {} into {}",
                record.source_name, record.destination_name
            )
        },
        Some(reverse),
    );
    slot.set(entry);
    entry
}

/// Starts splitting one recorded merge back out; false when it could not start.
fn undo_merge_record(ui: &Rc<Ui>, record: MergeRecord, entry: Option<u64>) -> bool {
    if !begin_person_action(ui, "revertMerge") {
        return false;
    }
    ui.undo_merge_button.set_sensitive(false);
    set_status(ui, "Undoing the merge…".to_string());
    let payload = CommandPayload::RevertMerge(RevertMergePayload {
        source_person_id: record.source,
        destination_person_id: record.destination,
        face_ids_to_revert: record.faces.clone(),
    });
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let forget = |ui: &Rc<Ui>| {
            ui.merge_undo.borrow_mut().retain(|r| {
                r.source != record.source
                    || r.destination != record.destination
                    || r.faces != record.faces
                    || r.operation != record.operation
            });
            refresh_undo_merge(ui);
        };
        if let Some(operation) = record.operation.clone() {
            let page = actions::undo_merge_operation(&ui.engine, operation, 30).await;
            finish_person_action(&ui, "revertMerge");
            ui.undo_merge_button.set_sensitive(true);
            match page {
                Some(page) if page.status == "ok" => {
                    forget(&ui);
                    crate::changes::settle(entry, 0, "face");
                    set_status(&ui, actions::UNDO_MERGE_OK.to_string());
                    schedule_reload_burst(&ui);
                }
                Some(page) => {
                    let detail = page
                        .message
                        .unwrap_or_else(|| "FileID didn't confirm it.".to_owned());
                    if page.status == "refused" {
                        forget(&ui);
                        if let Some(id) = entry {
                            crate::changes::set_status(
                                id,
                                crate::changes::Status::NotUndoable(detail.clone()),
                            );
                        }
                    } else {
                        crate::changes::settle_failed(entry, &detail);
                    }
                    set_status(&ui, actions::undo_merge_failed(&detail));
                }
                None => {
                    crate::changes::settle_failed(entry, "FileID restarted. Try again.");
                    set_status(
                        &ui,
                        actions::undo_merge_failed("FileID restarted. Try again."),
                    );
                }
            }
            return;
        }
        let results = actions::send_and_collect(&ui.engine, vec![payload], "revertMerge", 30).await;
        finish_person_action(&ui, "revertMerge");
        ui.undo_merge_button.set_sensitive(true);
        match results.as_deref().and_then(<[_]>::first) {
            Some(result) if result.failed == 0 && result.succeeded > 0 => {
                forget(&ui);
                crate::changes::settle(entry, 0, "face");
                set_status(&ui, actions::UNDO_MERGE_OK.to_string());
                schedule_reload_burst(&ui);
            }
            Some(result) => {
                let detail = actions::first_failure(std::slice::from_ref(result))
                    .unwrap_or_else(|| "FileID didn't confirm it.".to_owned());
                crate::changes::settle_failed(entry, &detail);
                set_status(&ui, actions::undo_merge_failed(&detail));
            }
            None => {
                crate::changes::settle_failed(entry, "FileID restarted. Try again.");
                set_status(
                    &ui,
                    actions::undo_merge_failed("FileID restarted. Try again."),
                );
            }
        }
    });
    true
}

fn on_suggest_clicked(ui: &Rc<Ui>, btn: &gtk::Button) {
    btn.set_sensitive(false);
    btn.set_label("Scanning…");
    let rx = ui.engine.borrow_mut().subscribe();
    if !send_cmd(ui, CommandPayload::FindMergeSuggestions(Empty {})) {
        btn.set_sensitive(true);
        btn.set_label("Suggest merges");
        return;
    }
    let ui = ui.clone();
    let btn = btn.clone();
    glib::MainContext::default().spawn_local(async move {
        let deadline = rx.deadline(Duration::from_secs(MERGE_SUGGESTIONS_TIMEOUT_SECS));
        let cands = loop {
            let Ok(event) = rx.recv().await else {
                if deadline.fired() {
                    set_status(&ui, "Looking for people to merge took too long. Try again in a moment.".to_owned());
                    btn.set_sensitive(true);
                    btn.set_label("Suggest merges");
                    return;
                }
                set_status(&ui, "Couldn't look for people to merge. FileID restarted. Try again.".to_owned());
                btn.set_sensitive(true);
                btn.set_label("Suggest merges");
                return;
            };
            match &*event {
                EngineEvent::MergeSuggestions(result) => {
                    break result
                        .pairs
                        .iter()
                        .map(|pair| Candidate {
                            a: pair.source_person_id,
                            b: pair.destination_person_id,
                            sim: pair.similarity,
                            fa: pair.source_anchor_face_id,
                            fb: pair.destination_anchor_face_id,
                        })
                        .collect();
                }
                EngineEvent::Exited => {
                    set_status(&ui, "Couldn't look for people to merge. FileID restarted. Try again.".to_owned());
                    btn.set_sensitive(true);
                    btn.set_label("Suggest merges");
                    return;
                }
                EngineEvent::Error { kind, message, .. }
                    if kind == "find_merge_suggestions_failed" || kind == "db_unavailable" =>
                {
                    fileid_log::debug!(target: "people", "merge suggestions failed: {kind}: {message}");
                    set_status(&ui, "Couldn't look for people to merge. Try again in a moment.".to_owned());
                    btn.set_sensitive(true);
                    btn.set_label("Suggest merges");
                    return;
                }
                _ => {}
            }
        };
        btn.set_sensitive(true);
        btn.set_label("Suggest merges");
        // Don't preempt whatever the user navigated to while the scan ran.
        if ui.mode.get() != Mode::Normal {
            return;
        }
        *ui.suggestions.borrow_mut() = cands;
        open_suggested_merges(&ui);
    });
}

fn open_suggested_merges(ui: &Rc<Ui>) {
    let dialog = adw::Dialog::new();
    dialog.set_title("Suggested merges");
    dialog.set_content_width(640);
    dialog.set_content_height(560);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let displayable: Vec<Candidate> = {
        let map = ui.person_by_id.borrow();
        ui.suggestions
            .borrow()
            .iter()
            .copied()
            .filter(|c| map.contains_key(&c.a) && map.contains_key(&c.b))
            .collect()
    };

    let sub = gtk::Label::builder()
        .label(format!(
            "{} pair{} of cards might be the same person. Check each pair before combining.",
            displayable.len(),
            plural(displayable.len() as i64)
        ))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    body.append(&sub);

    let listbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    if displayable.is_empty() {
        let none = gtk::Label::builder()
            .label(
                "Every card is clearly a different person. Check again after adding more photos.",
            )
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();
        listbox.append(&none);
    } else {
        let map = ui.person_by_id.borrow();
        for c in &displayable {
            let pa = &map[&c.a];
            let pb = &map[&c.b];
            let (target, source) = preferred(pa, pb);
            let target_id = target.id;
            let source_id = source.id;
            let (row, merge_btn, different_btn) = build_suggestion_row(pa, pb, c.sim);
            let ui2 = ui.clone();
            let row_weak = row.downgrade();
            let button_weak = merge_btn.downgrade();
            let dialog_weak = dialog.downgrade();
            merge_btn.connect_clicked(clone!(
                #[strong]
                different_btn,
                move |button| {
                    if ui2.merge_results_pending.get() > 0 {
                        set_status(&ui2, "Wait for the current merge to finish.".to_string());
                        return;
                    }
                    let (ui2, button, different_btn, row_weak, button_weak, dialog_weak) = (
                        ui2.clone(),
                        button.clone(),
                        different_btn.clone(),
                        row_weak.clone(),
                        button_weak.clone(),
                        dialog_weak.clone(),
                    );
                    actions::confirm_merge(&button.clone(), move || {
                        if ui2.merge_results_pending.get() > 0 {
                            set_status(&ui2, "Wait for the current merge to finish.".to_string());
                            return;
                        }
                        ui2.merge_results_pending.set(1);
                        ui2.merge_failed.set(false);
                        button.set_sensitive(false);
                        different_btn.set_sensitive(false);
                        button.set_label("Merging…");
                        set_status(&ui2, "Merging…".to_string());
                        let faces_rx = actions::read_face_ids(vec![source_id]);
                        glib::MainContext::default().spawn_local(async move {
                            let faces = faces_rx.recv().await.unwrap_or_default();
                            if send_merges(&ui2, target_id, &[source_id], &faces) == 1 {
                                ui2.pending_suggestions
                                    .borrow_mut()
                                    .push_back(PendingSuggestion {
                                        row: row_weak,
                                        button: button_weak,
                                        dialog: dialog_weak,
                                    });
                            } else {
                                ui2.merge_results_pending.set(0);
                                if let Some(button) = button_weak.upgrade() {
                                    button.set_sensitive(true);
                                    button.set_label("Merge");
                                }
                                different_btn.set_sensitive(true);
                            }
                        });
                    });
                }
            ));
            let (c, ui2, row_weak, button_weak) =
                (*c, ui.clone(), row.downgrade(), merge_btn.downgrade());
            different_btn.connect_clicked(move |button| {
                button.set_sensitive(false);
                if let Some(merge) = button_weak.upgrade() {
                    merge.set_sensitive(false);
                }
                let payload = CommandPayload::MarkPersonsDifferent(MarkPersonsDifferentPayload {
                    source_person_id: c.a,
                    destination_person_id: c.b,
                    source_anchor_face_id: c.fa,
                    destination_anchor_face_id: c.fb,
                });
                let (ui3, row_weak, button_weak, different) = (
                    ui2.clone(),
                    row_weak.clone(),
                    button_weak.clone(),
                    button.downgrade(),
                );
                glib::MainContext::default().spawn_local(async move {
                    let results = actions::send_and_collect(
                        &ui3.engine,
                        vec![payload],
                        "markPersonsDifferent",
                        20,
                    )
                    .await;
                    match results.as_deref().and_then(<[_]>::first) {
                        Some(result) if result.failed == 0 && result.succeeded > 0 => {
                            ui3.suggestions
                                .borrow_mut()
                                .retain(|s| s.a != c.a || s.b != c.b);
                            if let Some(row) = row_weak.upgrade() {
                                row.set_visible(false);
                            }
                            set_status(&ui3, actions::DIFFERENT_OK.to_string());
                        }
                        other => {
                            let detail = other
                                .and_then(|r| actions::first_failure(std::slice::from_ref(r)))
                                .unwrap_or_else(|| "FileID didn't confirm it.".to_owned());
                            set_status(&ui3, actions::different_failed(&detail));
                            if let Some(different) = different.upgrade() {
                                different.set_sensitive(true);
                            }
                            if let Some(merge) = button_weak.upgrade() {
                                merge.set_sensitive(true);
                            }
                        }
                    }
                });
            });
            listbox.append(&row);
        }
    }
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&listbox)
        .build();
    body.append(&scroll);

    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(&ui.anchor));
}

fn build_suggestion_row(
    pa: &PersonRow,
    pb: &PersonRow,
    sim: f32,
) -> (gtk::Box, gtk::Button, gtk::Button) {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(10)
        .margin_end(10)
        .css_classes(["glass-card"])
        .build();
    row.append(&mini_person(pa));
    let arrow = gtk::Label::builder()
        .label("↔")
        .css_classes(["dim-label"])
        .build();
    row.append(&arrow);
    row.append(&mini_person(pb));
    let spacer = gtk::Box::builder().hexpand(true).build();
    row.append(&spacer);

    let right = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .halign(gtk::Align::End)
        .build();
    let sim_label = gtk::Label::new(None);
    sim_label.set_markup(&sim_markup(sim));
    let merge_btn = gtk::Button::builder()
        .label("Merge")
        .css_classes(["gold-button"])
        .build();
    let different_btn = gtk::Button::builder()
        .label("Not the same person")
        .tooltip_text("Keep these two cards apart. FileID won't suggest this pair again.")
        .build();
    right.append(&sim_label);
    right.append(&merge_btn);
    right.append(&different_btn);
    row.append(&right);
    (row, merge_btn, different_btn)
}

fn mini_person(p: &PersonRow) -> gtk::Box {
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .width_request(170)
        .halign(gtk::Align::Start)
        .build();
    let icon = gtk::Image::from_icon_name("avatar-default-symbolic");
    icon.set_pixel_size(28);
    icon.add_css_class("gold-accent");
    let v = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(1)
        .build();
    let name = gtk::Label::builder()
        .label(p.display_name())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .single_line_mode(true)
        .css_classes(["heading"])
        .build();
    let cnt = gtk::Label::builder()
        .label(format!("{} photo{}", p.file_count, plural(p.file_count)))
        .xalign(0.0)
        .css_classes(["tile-caption"])
        .build();
    v.append(&name);
    v.append(&cnt);
    b.append(&icon);
    b.append(&v);
    b
}

/// Named cluster wins (so a typed name sticks); else the larger photo count.
/// Returns `(target, source)`.
fn preferred<'a>(a: &'a PersonRow, b: &'a PersonRow) -> (&'a PersonRow, &'a PersonRow) {
    let (an, bn) = (a.has_any_name(), b.has_any_name());
    if an && !bn {
        return (a, b);
    }
    if bn && !an {
        return (b, a);
    }
    if a.file_count >= b.file_count {
        (a, b)
    } else {
        (b, a)
    }
}

fn read_snapshot_async() -> crate::channel::Receiver<Snapshot> {
    let (tx, rx) = crate::channel::bounded::<Snapshot>(1);
    std::thread::spawn(move || {
        let snap = read_snapshot().unwrap_or_else(|error| {
            // A read failure must be loud: swallowing it renders the tab as
            // "no people yet" even when the DB is full of faces.
            fileid_log::warn!(target: "people", %error, "person snapshot read failed");
            Snapshot::default()
        });
        let _ = tx.send_blocking(snap);
    });
    rx
}

fn face_grouping_status(result: &fileid_engine::ipc::FaceClusteringResult) -> String {
    let mut status = format!(
        "Processed {} face{}. {} {} in library.",
        result.face_count,
        plural(result.face_count as i64),
        result.person_count,
        if result.person_count == 1 {
            "person"
        } else {
            "people"
        }
    );
    if let Some(deferred) = result.deferred_faces.filter(|count| *count > 0) {
        status.push_str(&format!(
            " {} face{} {} analysis; existing assignments were kept.",
            deferred,
            plural(deferred as i64),
            if deferred == 1 { "awaits" } else { "await" }
        ));
    }
    status
}

fn read_person_files_async(pid: i64) -> crate::channel::Receiver<Vec<PersonFace>> {
    let (tx, rx) = crate::channel::bounded::<Vec<PersonFace>>(1);
    std::thread::spawn(move || {
        let files = read_person_files(pid).unwrap_or_default();
        let _ = tx.send_blocking(files);
    });
    rx
}

// The representative face: the persisted pick when it is still active, else the lowest-id active
// face. Two correlated WHERE lookups, because SQLite rejects an outer reference inside a scalar
// subquery's ORDER BY.
const PERSON_SNAPSHOT_SQL: &str = "\
    SELECT p.id, p.title, p.first_name, p.middle_name, p.last_name, p.suffix, p.name, \
           COALESCE(p.is_unknown, 0), \
           (SELECT COUNT(DISTINCT fp.file_id) FROM face_prints fp JOIN files af ON af.id = fp.file_id WHERE fp.person_id = p.id AND af.failed = 0 AND COALESCE(fp.excluded,0)=0) AS active_file_count, \
           (SELECT COUNT(*) FROM face_prints fp JOIN files af ON af.id = fp.file_id WHERE fp.person_id = p.id AND af.failed = 0 AND COALESCE(fp.excluded,0)=0), \
           rf.id, f.path_text, rf.bbox, COALESCE(f.size_bytes, 0), f.modified_at, f.file_ref, f.content_hash, \
           COALESCE(rf.embedding_model,'') || '|' || COALESCE(rf.processing_version,'') || '|' || COALESCE(rf.source_revision,'') \
    FROM persons p \
    LEFT JOIN face_prints rf ON rf.id = COALESCE( \
        (SELECT fp1.id FROM face_prints fp1 \
         JOIN files af1 ON af1.id = fp1.file_id \
         WHERE fp1.id = p.representative_face_id AND fp1.person_id = p.id AND af1.failed = 0 AND COALESCE(fp1.excluded,0)=0), \
        (SELECT MIN(fp2.id) FROM face_prints fp2 \
         JOIN files af2 ON af2.id = fp2.file_id \
         WHERE fp2.person_id = p.id AND af2.failed = 0 AND COALESCE(fp2.excluded,0)=0)) \
    LEFT JOIN files f ON f.id = rf.file_id AND f.failed = 0 \
    WHERE EXISTS (SELECT 1 FROM face_prints active_fp JOIN files active_f ON active_f.id = active_fp.file_id WHERE active_fp.person_id = p.id AND active_f.failed = 0 AND COALESCE(active_fp.excluded,0)=0) \
    ORDER BY \
      CASE WHEN TRIM(COALESCE(p.title,'') || COALESCE(p.first_name,'') || \
           COALESCE(p.last_name,'') || COALESCE(p.name,'')) = '' THEN 1 ELSE 0 END, \
      active_file_count DESC, p.id ASC";

fn read_snapshot() -> fileid_engine::util::error::Result<Snapshot> {
    let Ok(db_path) = fileid_engine::paths::db_path() else {
        return Ok(Snapshot::default());
    };
    if !db_path.exists() {
        return Ok(Snapshot::default());
    }
    read_snapshot_at_path(&db_path)
}

fn read_snapshot_at_path(
    db_path: &std::path::Path,
) -> fileid_engine::util::error::Result<Snapshot> {
    let conn = fileid_engine::db::open_read(db_path)?;
    let total_faces: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM face_prints fp JOIN files f ON f.id = fp.file_id WHERE f.failed = 0 AND COALESCE(fp.excluded,0)=0",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let total_images: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE kind = 'image' AND failed = 0",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let mut stmt = conn.prepare(PERSON_SNAPSHOT_SQL)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PersonRow {
                id: row.get(0)?,
                title: row.get(1)?,
                first_name: row.get(2)?,
                middle_name: row.get(3)?,
                last_name: row.get(4)?,
                suffix: row.get(5)?,
                name: row.get(6)?,
                is_unknown: row.get::<_, i64>(7)? != 0,
                file_count: row.get(8)?,
                face_count: row.get(9)?,
                rep_face_id: row.get(10)?,
                rep_path: row.get(11)?,
                rep_bbox: row.get(12)?,
                rep_size_bytes: row.get(13)?,
                rep_modified: row.get(14)?,
                rep_file_ref: row.get(15)?,
                rep_content_hash: row.get(16)?,
                rep_face_revision: row.get(17)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Snapshot {
        all_with_faces: rows,
        total_faces,
        total_images,
    })
}
fn read_person_files(pid: i64) -> fileid_engine::util::error::Result<Vec<PersonFace>> {
    let Ok(db_path) = fileid_engine::paths::db_path() else {
        return Ok(Vec::new());
    };
    read_person_files_at_path(&db_path, pid)
}

fn read_person_files_at_path(
    db_path: &std::path::Path,
    pid: i64,
) -> fileid_engine::util::error::Result<Vec<PersonFace>> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = fileid_engine::db::open_read(db_path)?;
    let mut stmt = conn.prepare(
        "SELECT fp.id, f.id, f.path_text, fp.bbox FROM files f \
         JOIN face_prints fp ON fp.file_id = f.id \
         WHERE fp.person_id = ?1 \
         AND f.failed = 0 AND COALESCE(fp.excluded,0)=0 ORDER BY f.scanned_at DESC, fp.id LIMIT ?2",
    )?;
    let rows = stmt
        .query_map((pid, PERSON_FILE_LIMIT), |r| {
            Ok(PersonFace {
                face_id: r.get(0)?,
                file_id: r.get(1)?,
                path: r.get(2)?,
                bbox: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Decode raw image bytes, crop to the (pixel, top-left-origin) face bbox with
/// 20% padding like macOS `cropFace`, then scale down to `max_px`. Decoding
/// full-res is required because the bbox is in the original image's pixel space
/// and the DB stores no dimensions to normalize against. Any failure falls back
/// to the uncropped frame, then to `None` (icon placeholder).
pub(super) fn face_thumbnail_source(
    face_id: Option<i64>,
    source_path: &str,
    bbox: Option<&str>,
) -> (String, Option<String>) {
    let faces_dir = fileid_engine::paths::faces_dir().ok();
    face_thumbnail_source_in(faces_dir.as_deref(), face_id, source_path, bbox)
}

fn face_thumbnail_source_in(
    faces_dir: Option<&std::path::Path>,
    face_id: Option<i64>,
    source_path: &str,
    bbox: Option<&str>,
) -> (String, Option<String>) {
    let crop = face_id
        .filter(|id| *id > 0)
        .and_then(|id| faces_dir.map(|dir| dir.join(format!("{id}.jpg"))))
        .filter(|path| path.is_file());
    match crop {
        Some(path) => (path.to_string_lossy().into_owned(), None),
        None => (source_path.to_string(), bbox.map(str::to_string)),
    }
}

/// Face crops decode on the engine client's bounded thumbnail workers, and a
/// tile's pending crop is dropped once the picture is disposed.
pub(super) fn request_face_thumbnail(
    engine: &Rc<RefCell<EngineClient>>,
    pic: &gtk::Picture,
    path: String,
    bbox: Option<String>,
    max_px: i32,
) -> crate::channel::Receiver<ThumbReply> {
    let cancel = CancelToken::default();
    let on_destroy = cancel.clone();
    pic.connect_destroy(move |_| on_destroy.store(true, std::sync::atomic::Ordering::Release));
    engine.borrow().request_decode(
        move || cropped_texture(&path, bbox.as_deref(), max_px),
        cancel,
    )
}

fn cropped_texture(path: &str, bbox: Option<&str>, max_px: i32) -> Option<DecodedImage> {
    let (_, width, height) = gtk::gdk_pixbuf::Pixbuf::file_info(path)?;
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 50_000_000 {
        return None;
    }
    let raw = gtk::gdk_pixbuf::Pixbuf::from_file(path).ok()?;
    let orientation = raw
        .option("orientation")
        .map(|value| value.parse::<u8>())
        .transpose()
        .ok()?
        .unwrap_or(1);
    if !(1..=8).contains(&orientation) {
        return None;
    }
    let full = raw.apply_embedded_orientation()?;
    let cropped = bbox
        .and_then(|b| crop_to_bbox(&full, b, orientation))
        .unwrap_or(full);

    let (w, h) = (cropped.width(), cropped.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let longest = w.max(h);
    let scaled = if longest > max_px {
        let s = max_px as f64 / longest as f64;
        cropped.scale_simple(
            ((w as f64) * s).round() as i32,
            ((h as f64) * s).round() as i32,
            gtk::gdk_pixbuf::InterpType::Bilinear,
        )?
    } else {
        cropped
    };
    let pixels = scaled.read_pixel_bytes();
    let data = pixels.as_ref();
    let channels = scaled.n_channels() as usize;
    let width = scaled.width() as usize;
    let height = scaled.height() as usize;
    let stride = scaled.rowstride() as usize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        for pixel in data[row * stride..row * stride + width * channels].chunks_exact(channels) {
            rgba.extend_from_slice(&pixel[..3]);
            rgba.push(if channels == 4 { pixel[3] } else { 255 });
        }
    }
    Some(DecodedImage {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

fn crop_to_bbox(
    full: &gtk::gdk_pixbuf::Pixbuf,
    bbox: &str,
    orientation: u8,
) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    let bounds = fileid_engine::face_bbox::NormalizedFaceBBox::parse(
        bbox,
        full.width() as u32,
        full.height() as u32,
        orientation,
    )?;
    let iw = f64::from(full.width());
    let ih = f64::from(full.height());
    let pad = 0.20;
    let cx = (bounds.x - bounds.width * pad).max(0.0);
    let cy = (bounds.y - bounds.height * pad).max(0.0);
    let cw = (bounds.width * (1.0 + 2.0 * pad)).min(1.0 - cx);
    let ch = (bounds.height * (1.0 + 2.0 * pad)).min(1.0 - cy);
    let (x, y) = ((cx * iw).floor() as i32, (cy * ih).floor() as i32);
    let (width, height) = (
        ((cx + cw) * iw).ceil() as i32 - x,
        ((cy + ch) * ih).ceil() as i32 - y,
    );
    if width <= 4
        || height <= 4
        || x < 0
        || y < 0
        || x + width > full.width()
        || y + height > full.height()
    {
        return None;
    }
    Some(full.new_subpixbuf(x, y, width, height))
}

fn person_icon() -> Option<gtk::IconPaintable> {
    let display = gtk::gdk::Display::default()?;
    let theme = gtk::IconTheme::for_display(&display);
    Some(theme.lookup_icon(
        "avatar-default-symbolic",
        &[],
        96,
        1,
        gtk::TextDirection::None,
        gtk::IconLookupFlags::empty(),
    ))
}

fn norm(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn plural(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn sim_markup(s: f32) -> String {
    format!("<span foreground='#A0E2EA' weight='bold'>Similarity {s:.2}</span>")
}

#[cfg(test)]
mod tests {
    use super::{
        BoundedLru, FaceClusteringLifecycle, PersonActionGate, PersonDialogLifecycle,
        PersonDialogOperation, PersonFace, RenameTerminal, classify_rename_terminal, empty_text,
        face_thumbnail_source_in, first_waiting, person_photos_changed,
    };
    use fileid_engine::ipc::{BulkActionItem, BulkActionResult};

    #[test]
    fn the_no_faces_note_groups_thousands() {
        let (_, text) = empty_text(4000);
        assert!(text.starts_with("FileID looked at 4,000 photos in this library"));
    }

    #[test]
    fn review_dialog_opens_on_the_first_queue_with_suggestions() {
        assert_eq!(first_waiting([0, 0, 0]), 0);
        assert_eq!(first_waiting([3, 2, 0]), 0);
        assert_eq!(first_waiting([0, 0, 4]), 2);
        assert_eq!(first_waiting([0, 1, 4]), 1);
    }

    fn oriented_jpeg_fixture(orientation: u8) -> Vec<u8> {
        let (width, height) = (84, 64);
        let mut pixels = vec![0_u8; width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let offset = (y * width + x) * 3;
                let green = (8..24).contains(&x) && (8..24).contains(&y);
                pixels[offset + 1] = if green { 255 } else { 0 };
                pixels[offset + 2] = if green { 0 } else { 255 };
            }
        }
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_bytes(
            &glib::Bytes::from_owned(pixels),
            gtk::gdk_pixbuf::Colorspace::Rgb,
            false,
            8,
            width as i32,
            height as i32,
            (width * 3) as i32,
        );
        let encoded = pixbuf
            .save_to_bufferv("jpeg", &[("quality", "100")])
            .unwrap();
        let mut metadata = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        metadata.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
        let mut jpeg = encoded[..2].to_vec();
        jpeg.extend_from_slice(&[0xff, 0xe1]);
        jpeg.extend_from_slice(&((metadata.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&metadata);
        jpeg.extend_from_slice(&encoded[2..]);
        jpeg
    }

    #[test]
    fn fallback_people_crops_follow_real_jpeg_orientation_and_imported_formats() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-people-orientation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let bbox = r#"{"x":8,"y":8,"w":16,"h":16,"coordinateSpace":"pixel-top-left","sourceWidth":84,"sourceHeight":64}"#;
        for orientation in 1..=8 {
            let path = dir.join(format!("{orientation}.jpg"));
            let bytes = oriented_jpeg_fixture(orientation);
            std::fs::write(&path, &bytes).unwrap();
            let full = super::cropped_texture(path.to_str().unwrap(), None, 360).unwrap();
            assert_eq!(
                (full.width, full.height),
                if orientation >= 5 { (64, 84) } else { (84, 64) }
            );
            let image = super::cropped_texture(path.to_str().unwrap(), Some(bbox), 360).unwrap();
            let offset = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
            assert!(
                image.rgba[offset + 1] > 200 && image.rgba[offset + 2] < 40,
                "orientation {orientation}"
            );
            if orientation == 6 {
                let csv = "0.625,0.7142857142857143,0.25,0.19047619047619047";
                let native =
                    super::cropped_texture(path.to_str().unwrap(), Some(csv), 360).unwrap();
                assert_eq!(native.rgba, image.rgba);
                let legacy = super::cropped_texture(
                    path.to_str().unwrap(),
                    Some(r#"{"x":8,"y":8,"w":16,"h":16}"#),
                    360,
                )
                .unwrap();
                assert_eq!(legacy.rgba, full.rgba);
            }
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        assert!(
            super::cropped_texture(dir.join("missing.jpg").to_str().unwrap(), None, 360).is_none()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn grouping_status_reports_deferred_faces_without_claiming_old_people_were_regrouped() {
        let mut result = fileid_engine::ipc::FaceClusteringResult {
            person_count: 7,
            face_count: 1,
            unmatched_faces: 0,
            duration_seconds: 0.0,
            deferred_faces: Some(3),
            review_queued: None,
        };
        assert_eq!(
            super::face_grouping_status(&result),
            "Processed 1 face. 7 people in library. 3 faces await analysis; existing assignments were kept."
        );
        result.deferred_faces = None;
        assert_eq!(
            super::face_grouping_status(&result),
            "Processed 1 face. 7 people in library."
        );
        result.deferred_faces = Some(0);
        assert_eq!(
            super::face_grouping_status(&result),
            "Processed 1 face. 7 people in library."
        );
    }

    #[test]
    fn snapshot_uses_active_faces_and_falls_back_from_stale_representative() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-people-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db_path = dir.join("people.sqlite");
        let conn = fileid_engine::db::open_writer(&db_path).unwrap();
        for (id, failed) in [(1, 0), (2, 1), (3, 0)] {
            let path = dir.join(format!("{id}.jpg"));
            conn.execute(
                "INSERT INTO files (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed) VALUES (?1,?2,?1,17,1,'image','jpg',?3)",
                (id, path.to_str().unwrap(), failed),
            ).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO persons (id, first_name, created_at, representative_face_id) VALUES (1,'Ada',1,3);
             INSERT INTO persons (id, created_at) VALUES (2,1);
             INSERT INTO persons (id, created_at) VALUES (3,1), (4,1);
             INSERT INTO face_prints (id,file_id,person_id,print_data,bbox) VALUES
                (1,1,1,X'00','{}'), (2,1,1,X'00','{}'),
                (3,2,1,X'00','{}'), (4,3,2,X'00','{}'),
                (5,3,1,X'00','{}'), (6,3,3,X'00','{}'), (7,2,4,X'00','{}');
             UPDATE face_prints SET excluded=1 WHERE id IN (5,6);"
        ).unwrap();
        let snapshot = super::read_snapshot_at_path(&db_path).unwrap();
        assert_eq!(snapshot.total_faces, 3);
        assert_eq!(snapshot.all_with_faces.len(), 2);
        let named = &snapshot.all_with_faces[0];
        assert_eq!(named.first_name.as_deref(), Some("Ada"));
        assert_eq!(
            (named.file_count, named.face_count, named.rep_face_id),
            (1, 2, Some(1))
        );
        assert_eq!(snapshot.all_with_faces[1].id, 2);
        assert_eq!(
            super::read_person_files_at_path(&db_path, 1)
                .unwrap()
                .iter()
                .map(|face| face.face_id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(
            super::read_person_files_at_path(&db_path, 3)
                .unwrap()
                .is_empty()
        );
        assert!(
            super::read_person_files_at_path(&db_path, 4)
                .unwrap()
                .is_empty()
        );
        conn.execute_batch("UPDATE persons SET representative_face_id=5 WHERE id=1")
            .unwrap();
        let ignored_anchor = super::read_snapshot_at_path(&db_path).unwrap();
        assert_eq!(
            (
                ignored_anchor.all_with_faces[0].file_count,
                ignored_anchor.all_with_faces[0].face_count,
                ignored_anchor.all_with_faces[0].rep_face_id
            ),
            (1, 2, Some(1))
        );
        let mut revision = named.rep_face_revision.clone();
        for sql in [
            "UPDATE face_prints SET processing_version='v3' WHERE id=1",
            "UPDATE face_prints SET embedding_model='model-b' WHERE id=1",
            "UPDATE face_prints SET source_revision='source-b' WHERE id=1",
        ] {
            conn.execute_batch(sql).unwrap();
            let updated = super::read_snapshot_at_path(&db_path).unwrap();
            let person = &updated.all_with_faces[0];
            assert_eq!(
                (person.id, person.rep_face_id),
                (named.id, named.rep_face_id)
            );
            assert_eq!(person.first_name.as_deref(), Some("Ada"));
            assert_ne!(person.rep_face_revision, revision);
            revision = person.rep_face_revision.clone();
        }
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_face_crop_replaces_full_source_decode_and_bbox_crop() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-linux-face-thumb-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let crop = dir.join("42.jpg");
        std::fs::write(&crop, b"crop").unwrap();

        let (path, bbox) = face_thumbnail_source_in(
            Some(&dir),
            Some(42),
            "/photos/source.jpg",
            Some(r#"{"x":1}"#),
        );

        assert_eq!(path, crop.to_string_lossy());
        assert_eq!(bbox, None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_face_crop_falls_back_to_source_and_bbox() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-linux-face-thumb-missing-{}",
            std::process::id()
        ));
        let bbox_json = r#"{"x":1}"#;

        let (path, bbox) =
            face_thumbnail_source_in(Some(&dir), Some(42), "/photos/source.jpg", Some(bbox_json));

        assert_eq!(path, "/photos/source.jpg");
        assert_eq!(bbox.as_deref(), Some(bbox_json));
    }

    #[test]
    fn person_actions_serialize_by_terminal_action() {
        let gate = PersonActionGate::default();
        assert!(gate.begin("renamePerson"));
        assert!(!gate.begin("renamePerson"));
        assert!(gate.begin("markPersonsAsUnknown"));
        gate.finish("renamePerson");
        assert!(gate.begin("renamePerson"));
    }

    #[test]
    fn face_clustering_lifecycle_is_generation_owned_and_terminal_driven() {
        let mut lifecycle = FaceClusteringLifecycle::new(false);
        assert_eq!(
            lifecycle.begin(),
            Err("FileID is still getting ready. Try again in a moment.")
        );
        lifecycle.on_ready();
        let first = lifecycle.begin().unwrap();
        assert!(lifecycle.is_active());
        assert_eq!(
            lifecycle.begin(),
            Err("Face grouping is already in progress.")
        );
        assert!(!lifecycle.finish_if(first.wrapping_add(1)));
        assert!(lifecycle.is_active());
        assert_eq!(lifecycle.finish_active(), Some(first));
        let second = lifecycle.begin().unwrap();
        assert!(second > first);
        assert_eq!(lifecycle.on_unavailable(), Some(second));
        assert!(!lifecycle.can_start());
        lifecycle.on_ready();
        assert!(lifecycle.can_start());
        assert!(lifecycle.begin().unwrap() > second);
    }

    #[test]
    fn stale_face_send_rollback_cannot_clear_a_later_generation() {
        let mut lifecycle = FaceClusteringLifecycle::new(true);
        let first = lifecycle.begin().unwrap();
        assert!(lifecycle.finish_if(first));
        let second = lifecycle.begin().unwrap();
        assert!(!lifecycle.finish_if(first));
        assert!(lifecycle.is_active());
        assert!(lifecycle.finish_if(second));
    }

    #[test]
    fn face_busy_rejection_releases_the_rejected_attempt() {
        let mut lifecycle = FaceClusteringLifecycle::new(true);
        assert!(lifecycle.begin().is_ok());
        assert!(lifecycle.finish_active().is_some());
        assert!(lifecycle.can_start());
    }

    fn bulk_result(
        action: &str,
        succeeded: u32,
        failed: u32,
        person_id: Option<i64>,
        ok: bool,
    ) -> BulkActionResult {
        BulkActionResult {
            command_id: None,
            action: action.into(),
            succeeded,
            failed,
            messages: vec![BulkActionItem {
                file_id: person_id,
                ok,
                message: None,
                reason: None,
                operation_id: None,
            }],
        }
    }

    #[test]
    fn rename_terminal_requires_matching_action_and_person() {
        assert_eq!(
            classify_rename_terminal(&bulk_result("applyTags", 1, 0, Some(11), true), 11),
            RenameTerminal::Ignore
        );
        assert_eq!(
            classify_rename_terminal(&bulk_result("renamePerson", 1, 0, Some(22), true), 11),
            RenameTerminal::Ignore
        );
        assert_eq!(
            classify_rename_terminal(&bulk_result("renamePerson", 1, 0, Some(11), true), 11),
            RenameTerminal::Success
        );
        assert_eq!(
            classify_rename_terminal(&bulk_result("renamePerson", 0, 1, None, false), 11),
            RenameTerminal::Failure
        );
        assert_eq!(
            classify_rename_terminal(&bulk_result("renamePerson", 1, 0, None, true), 11),
            RenameTerminal::Ignore
        );
    }

    #[test]
    fn dialog_lifecycle_keeps_rejected_or_failed_edits_retryable() {
        let lifecycle = PersonDialogLifecycle::default();
        assert!(lifecycle.begin(PersonDialogOperation::Renaming));
        assert!(!lifecycle.begin(PersonDialogOperation::Renaming));
        assert!(!lifecycle.begin(PersonDialogOperation::MarkingUnknown));
        lifecycle.reset();
        assert!(lifecycle.begin(PersonDialogOperation::Renaming));
        lifecycle.complete();
        assert!(!lifecycle.begin(PersonDialogOperation::Renaming));
    }

    #[test]
    fn the_open_person_grid_refreshes_only_when_its_faces_change() {
        let face = |face_id: i64| PersonFace {
            face_id,
            file_id: face_id * 10,
            path: format!("/p/{face_id}.jpg"),
            bbox: None,
        };
        assert!(!person_photos_changed(&[1, 2], &[face(1), face(2)]));
        assert!(person_photos_changed(&[1, 2], &[face(1), face(2), face(3)]));
        assert!(person_photos_changed(&[], &[face(1)]));
        assert!(!person_photos_changed(&[1, 2], &[]));
    }

    #[test]
    fn people_thumbnail_cache_never_exceeds_its_byte_budget() {
        let mut cache = BoundedLru::new(300);
        for value in 0..100 {
            cache.insert(value, value, 100);
            assert!(cache.held() <= 300);
        }
        assert_eq!(cache.len(), 3);
        assert!(cache.get(&0).is_none());
        assert_eq!(cache.get(&99), Some(99));
        cache.insert(200, 200, 250);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.held(), 250);
        cache.insert(201, 201, 301);
        assert!(cache.get(&201).is_none());
        assert_eq!(cache.get(&200), Some(200));
        cache.insert(200, 7, 10);
        assert_eq!(
            (cache.len(), cache.held(), cache.get(&200)),
            (1, 10, Some(7))
        );
    }

    #[test]
    fn unchanged_people_cards_are_kept_and_only_changed_ones_rebuilt() {
        use super::{CardState, Mode, PersonRow, reuse_plan};
        let card = |id: i64, faces: i64| CardState {
            person: PersonRow {
                id,
                face_count: faces,
                ..PersonRow::default()
            },
            mode: Mode::Normal,
            checked: false,
        };
        let shown = [card(1, 4), card(2, 9), card(3, 1)];
        assert_eq!(reuse_plan(&shown, &shown), [Some(0), Some(1), Some(2)]);
        let grown = [card(1, 4), card(2, 10), card(3, 1), card(4, 2)];
        assert_eq!(reuse_plan(&shown, &grown), [Some(0), None, Some(2), None]);
        let reordered = [card(3, 1), card(1, 4)];
        assert_eq!(reuse_plan(&shown, &reordered), [Some(2), Some(0)]);
        let mut merging = card(1, 4);
        merging.mode = Mode::Merge;
        assert_eq!(reuse_plan(&shown, &[merging]), [None]);
    }

    #[test]
    fn people_thumbnail_cache_refreshes_recently_used_entry() {
        let mut cache = BoundedLru::new(2);
        cache.insert("a", 1, 1);
        cache.insert("b", 2, 1);
        assert_eq!(cache.get(&"a"), Some(1));
        cache.insert("c", 3, 1);
        assert_eq!(cache.get(&"a"), Some(1));
        assert!(cache.get(&"b").is_none());
        assert_eq!(cache.get(&"c"), Some(3));
    }
}
