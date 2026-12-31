// Describe Files page (tab id "deep-analyze"): on-device VLM descriptions and suggested names.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use gtk::glib::clone;

use fileid_engine::ipc::{
    CommandPayload, DeepAnalyzeAllPayload, DeepAnalyzeFilePayload, DeepAnalyzeFolderPayload, Empty,
    RenameEntry, RenameFilesPayload,
};
use fileid_engine::models::registry::{self, LookupResult};

use super::util::glass_card;
use super::vlm_picker::{self, VlmChoice};
use crate::engine_client::{EngineClient, EngineEvent};

#[path = "deep_scope.rs"]
mod deep_scope;

const PROPOSED_LIMIT: i64 = 200;
const APPLY_TAGS_TIMEOUT_SECS: u64 = 15;

// model_kind keys are the exact strings the engine accepts (models::registry::lookup_full). RAM and
// seconds-per-image are display estimates; the picker shows only models that fit this machine
// until the engine's listModels catalog arrives.
struct VlmKind {
    key: &'static str,
    display: &'static str,
    ram_gb: f64,
    secs_per_image: f64,
    license: &'static str,
}

const LARGE_VLM_KIND: &str = fileid_engine::commands::models::PORTABLE_LARGE_KIND;
const SMALL_VLM_KIND: &str = fileid_engine::commands::models::PORTABLE_SMALL_KIND;
const SMALLEST_VLM_KIND: &str = fileid_engine::commands::models::PORTABLE_SMALLEST_KIND;

const VLMS: [VlmKind; 6] = [
    VlmKind {
        key: "qwen2_5_vl_7b",
        display: "Qwen2.5-VL 7B",
        ram_gb: 7.0,
        secs_per_image: 6.0,
        license: "Apache-2.0",
    },
    VlmKind {
        key: "gemma_3_4b",
        display: "Gemma 3 4B",
        ram_gb: 5.0,
        secs_per_image: 4.0,
        license: "Gemma Terms",
    },
    VlmKind {
        key: "mistral_small_3_2",
        display: "Mistral-Small 3.2",
        ram_gb: 16.0,
        secs_per_image: 14.0,
        license: "Apache-2.0",
    },
    VlmKind {
        key: LARGE_VLM_KIND,
        display: "GLM-4.6V",
        ram_gb: 84.0,
        secs_per_image: 30.0,
        license: "MIT",
    },
    VlmKind {
        key: SMALL_VLM_KIND,
        display: "Qwen3-VL 2B",
        ram_gb: 3.0,
        secs_per_image: 3.0,
        license: "Apache-2.0",
    },
    VlmKind {
        key: SMALLEST_VLM_KIND,
        display: "Qwen3-VL 2B (compact)",
        ram_gb: 2.4,
        secs_per_image: 3.0,
        license: "Apache-2.0",
    },
];

fn vlm_by_key(key: &str) -> &'static VlmKind {
    VLMS.iter().find(|v| v.key == key).unwrap_or(&VLMS[0])
}

fn recommended_vlm_kind(
    total_ram_gb: f64,
    available_ram_gb: f64,
    free_disk_bytes: Option<u64>,
) -> &'static str {
    let order: &[&str] = if total_ram_gb >= 47.5 {
        &[
            LARGE_VLM_KIND,
            "mistral_small_3_2",
            "qwen2_5_vl_7b",
            SMALL_VLM_KIND,
            SMALLEST_VLM_KIND,
        ]
    } else if total_ram_gb >= 15.0 {
        &["qwen2_5_vl_7b", SMALL_VLM_KIND, SMALLEST_VLM_KIND]
    } else {
        &[SMALL_VLM_KIND, SMALLEST_VLM_KIND]
    };
    order
        .iter()
        .copied()
        .find(|kind| vlm_fits(kind, total_ram_gb, available_ram_gb, free_disk_bytes))
        .or_else(|| {
            order
                .iter()
                .copied()
                .find(|kind| vlm_fits(kind, total_ram_gb, available_ram_gb, None))
        })
        .unwrap_or(SMALLEST_VLM_KIND)
}

thread_local! {
    static ENGINE_RECOMMENDED_KIND: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// The engine's listModels pick among the choices on offer, or none when it is
/// absent, not on offer, or under terms the user has not accepted.
fn engine_recommended_kind(
    shown: &[VlmChoice],
    recommended_id: Option<&str>,
) -> Option<&'static str> {
    let id = recommended_id?;
    shown
        .iter()
        .find(|choice| choice.id == id && !choice.terms_required)
        .map(|choice| choice.id)
}

fn vlm_fits(
    kind: &str,
    total_ram_gb: f64,
    available_ram_gb: f64,
    free_disk_bytes: Option<u64>,
) -> bool {
    let gib = model_install_info(kind).1;
    if gib <= 0.0 {
        return false;
    }
    let requested =
        fileid_engine::util::model_memory::estimate_download_mb((gib * 1_073_741_824.0) as u64);
    let total = (total_ram_gb * 1024.0) as u64;
    let memory_fits = if available_ram_gb > 0.0 {
        fileid_engine::util::model_memory::fits_now(
            total,
            (available_ram_gb * 1024.0) as u64,
            requested,
        )
    } else {
        fileid_engine::util::model_memory::fits_budget(total, requested)
    };
    if !memory_fits {
        return false;
    }
    let Some(free) = free_disk_bytes else {
        return true;
    };
    let bytes = model_install_info(kind).1 * 1_073_741_824.0;
    free >= fileid_engine::util::model_memory::required_install_free_bytes(bytes as u64)
}

/// Display name of the machine-sized VLM recommendation (used by the Welcome
/// sheet's "optional later" pointer).
pub fn recommended_vlm_display() -> &'static str {
    vlm_by_key(host_recommended_vlm_kind()).display
}

pub(super) fn host_recommended_vlm_kind() -> &'static str {
    if let Some(kind) = ENGINE_RECOMMENDED_KIND.with(Cell::get) {
        return kind;
    }
    let total = fileid_engine::platform::physical_memory_gb();
    let available = fileid_engine::platform::available_memory_mb() as f64 / 1024.0;
    let free = fileid_engine::paths::models_dir()
        .ok()
        .and_then(|path| fileid_engine::platform::available_disk_bytes(&path));
    recommended_vlm_kind(total, available, free)
}

pub fn build_deep_analyze_tab(engine: Rc<RefCell<EngineClient>>) -> gtk::Widget {
    let default_kind = host_recommended_vlm_kind();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(20)
        .margin_bottom(20)
        .margin_start(24)
        .margin_end(24)
        .css_classes(["fileid-tab"])
        .build();

    content.append(&build_header());
    let explainer = build_explainer();
    content.append(&explainer);

    let lbl_active = value_label(&kind_display(default_kind));
    lbl_active.set_tooltip_text(Some("Change the description model below"));
    lbl_active.remove_css_class("numeric");
    let lbl_total = value_label("0 files");
    let lbl_pending = value_label("0 files");
    let lbl_eta_key = dim_key("Time needed");
    let lbl_eta = value_label("");
    let status_empty = wrap_caption(
        "No files to describe yet. Scan a folder first; its photos, videos and documents appear here.",
    );
    content.append(&build_status_card(
        &status_empty,
        &lbl_active,
        &lbl_total,
        &lbl_pending,
        &lbl_eta_key,
        &lbl_eta,
    ));

    let picker_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    let download_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    let download_bar = gtk::ProgressBar::builder()
        .show_text(false)
        .css_classes(["gold-accent"])
        .build();
    let download_card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    download_card.append(&download_label);
    download_card.append(&download_bar);
    download_card.set_visible(false);
    content.append(&build_picker_card(&picker_box, &download_card));

    let (naming_banner, naming_dismiss) = build_naming_banner();
    let skip_check = gtk::CheckButton::with_label("Only files not described yet");
    skip_check.set_active(true);
    skip_check.set_tooltip_text(Some(&skip_tooltip(&kind_display(default_kind))));
    let run_btn = gtk::Button::builder()
        .label("Describe files")
        .sensitive(false)
        .css_classes(["gold-button"])
        .build();
    let folder_btn = gtk::Button::builder()
        .label("Describe a folder…")
        .css_classes(["pill"])
        .tooltip_text("Describe only the files in one folder")
        .sensitive(vlm_runtime_available())
        .build();
    let cancel_btn = gtk::Button::builder()
        .label("Stop")
        .css_classes(["pill"])
        .tooltip_text("Stop describing. Files already described keep their descriptions.")
        .visible(false)
        .build();
    let run_meta = wrap_caption("");
    content.append(&build_actions_card(
        &naming_banner,
        &skip_check,
        &run_btn,
        &folder_btn,
        &cancel_btn,
        &run_meta,
    ));

    let smart_count = gtk::Label::builder()
        .xalign(1.0)
        .css_classes(["dim-label"])
        .build();
    let smart_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let review_btn = gtk::Button::builder()
        .label("Review suggested names…")
        .css_classes(["gold-button"])
        .halign(gtk::Align::Start)
        .build();
    let smart_revealer =
        crate::motion::SpringRevealer::with_child(crate::motion::Slide::Down, &smart_list);
    let smart_card = build_smart_card(&smart_count, &review_btn, &smart_revealer);
    smart_card.set_visible(false);
    content.append(&smart_card);

    let apply_status = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["dim-label"])
        .wrap(true)
        .build();
    let apply_tags = gtk::Button::builder()
        .label("Add tags to files")
        .css_classes(["pill"])
        .build();
    let apply_people = gtk::Button::builder()
        .label("Add people's names to files")
        .css_classes(["pill"])
        .build();
    let apply_all = gtk::Button::builder()
        .label("Add tags and names")
        .css_classes(["pill"])
        .build();
    content.append(&build_apply_card(
        &apply_status,
        &apply_tags,
        &apply_people,
        &apply_all,
    ));

    let starting_subtitle = wrap_caption(STARTING_SUBTITLE);
    let starting_card = build_starting_card(&starting_subtitle);
    starting_card.set_visible(false);
    content.append(&starting_card);

    let progress_bar = gtk::ProgressBar::builder()
        .show_text(false)
        .css_classes(["gold-accent"])
        .build();
    let progress_count = value_label("");
    let progress_eta = gtk::Label::builder()
        .xalign(1.0)
        .css_classes(["lavender-accent", "numeric"])
        .build();
    let progress_file = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .single_line_mode(true)
        .build();
    let progress_caption = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let progress_card = build_progress_card(
        &progress_bar,
        &progress_count,
        &progress_eta,
        &progress_file,
        &progress_caption,
    );
    progress_card.set_visible(false);
    content.append(&progress_card);

    let completion_icon = gtk::Label::new(None);
    let completion_title = heading("Finished");
    let completion_label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let completion_card =
        build_completion_card(&completion_icon, &completion_title, &completion_label);
    completion_card.set_visible(false);
    content.append(&completion_card);

    let last_desc = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let last_name = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["gold-accent"])
        .build();
    let last_inherited = super::library::inherited_caption_note();
    last_inherited.set_visible(false);
    let last_card = build_last_card(&last_desc, &last_inherited, &last_name);
    last_card.set_visible(false);
    content.append(&last_card);

    let scroller = gtk::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&content)
        .css_classes(["fileid-tab"])
        .build();
    let overlay = adw::ToastOverlay::new();
    overlay.set_child(Some(&scroller));

    let ui = Rc::new(DeepUi {
        engine,
        in_flight: Cell::new(false),
        apply_in_flight: Cell::new(false),
        apply_generation: Cell::new(0),
        active_kind: Cell::new(default_kind),
        user_picked: Cell::new(false),
        counts: Cell::new(StatusCounts::default()),
        tip_dismissed: Cell::new(false),
        lbl_active,
        lbl_total,
        lbl_pending,
        lbl_eta_key,
        lbl_eta,
        status_empty,
        run_btn,
        cancel_btn,
        skip_check,
        run_meta,
        naming_banner,
        apply_status,
        apply_tags,
        apply_people,
        apply_all,
        picker_box,
        pick_rows: RefCell::new(Vec::new()),
        choices: RefCell::new(fallback_choices(default_kind)),
        catalog_request: RefCell::new(String::new()),
        download_card,
        download_bar,
        download_label,
        smart_card,
        smart_count,
        smart_list,
        review_btn,
        smart_revealer,
        proposed: RefCell::new(Vec::new()),
        starting_card,
        starting_subtitle,
        progress_card,
        progress_bar,
        progress_count,
        progress_eta,
        progress_file,
        progress_caption,
        completion_card,
        completion_title,
        completion_label,
        completion_icon,
        last_card,
        last_desc,
        last_inherited,
        last_name,
    });

    {
        let ui = ui.clone();
        naming_dismiss.connect_clicked(move |_| {
            ui.tip_dismissed.set(true);
            sync_run_state(&ui);
        });
    }
    let naming_card = {
        let weak = Rc::downgrade(&ui);
        super::naming::build(ui.engine.clone(), overlay.clone(), move || {
            weak.upgrade()
                .map(|ui| ui.proposed.borrow().iter().map(|row| row.id).collect())
                .unwrap_or_default()
        })
    };
    content.insert_child_after(&naming_card, Some(&ui.smart_card));
    render_picker(&ui);
    request_catalog(&ui);
    wire_actions(&ui, &folder_btn);
    sync_run_state(&ui);

    let rx = ui.engine.borrow_mut().subscribe();
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            while let Ok(ev) = rx.recv().await {
                apply_event(&ui, &ev);
            }
        }
    ));

    // Initial fill + a fresh read on every tab switch (startup reads can race
    // the engine's DB open; renames/analyzes finish while other tabs are up).
    refresh(&ui);
    {
        let ui = ui.clone();
        scroller.connect_map(move |_| refresh(&ui));
    }

    overlay.upcast()
}

struct PickRow {
    key: &'static str,
    btn: gtk::Button,
    indicator: gtk::Label,
    title: gtk::Label,
}

struct DeepUi {
    engine: Rc<RefCell<EngineClient>>,
    in_flight: Cell<bool>,
    apply_in_flight: Cell<bool>,
    apply_generation: Cell<u64>,
    active_kind: Cell<&'static str>,
    user_picked: Cell<bool>,
    counts: Cell<StatusCounts>,
    tip_dismissed: Cell<bool>,

    lbl_active: gtk::Label,
    lbl_total: gtk::Label,
    lbl_pending: gtk::Label,
    lbl_eta_key: gtk::Label,
    lbl_eta: gtk::Label,
    status_empty: gtk::Label,

    run_btn: gtk::Button,
    cancel_btn: gtk::Button,
    skip_check: gtk::CheckButton,
    run_meta: gtk::Label,
    naming_banner: gtk::Box,

    picker_box: gtk::Box,
    pick_rows: RefCell<Vec<PickRow>>,
    choices: RefCell<Vec<VlmChoice>>,
    catalog_request: RefCell<String>,
    download_card: gtk::Box,
    download_bar: gtk::ProgressBar,
    download_label: gtk::Label,

    smart_card: gtk::Box,
    smart_count: gtk::Label,
    smart_list: gtk::ListBox,
    review_btn: gtk::Button,
    smart_revealer: crate::motion::SpringRevealer,
    proposed: RefCell<Vec<ProposedRow>>,

    starting_card: gtk::Box,
    starting_subtitle: gtk::Label,
    progress_card: gtk::Box,
    progress_bar: gtk::ProgressBar,
    progress_count: gtk::Label,
    progress_eta: gtk::Label,
    progress_file: gtk::Label,
    progress_caption: gtk::Label,
    completion_card: gtk::Box,
    completion_title: gtk::Label,
    completion_label: gtk::Label,
    completion_icon: gtk::Label,
    last_card: gtk::Box,
    last_desc: gtk::Label,
    last_inherited: gtk::Label,
    last_name: gtk::Label,

    apply_status: gtk::Label,
    apply_tags: gtk::Button,
    apply_people: gtk::Button,
    apply_all: gtk::Button,
}

fn send_cmd(ui: &Rc<DeepUi>, payload: CommandPayload) -> bool {
    let payload = match deep_scope::prepare(payload) {
        Ok(payload) => payload,
        Err(error) => {
            ui.completion_icon.set_text("!");
            ui.completion_title.set_text("Not started");
            ui.completion_label.set_text(&error);
            reveal(&ui.completion_card);
            return false;
        }
    };
    match ui.engine.borrow_mut().send(payload) {
        Ok(()) => true,
        Err(error) => {
            fileid_log::warn!(target: "deep_analyze", "send failed: {error}");
            end_run(ui);
            ui.completion_icon.set_text("!");
            ui.completion_title.set_text("Not started");
            ui.completion_label.set_text(NOT_READY);
            reveal(&ui.completion_card);
            false
        }
    }
}

fn wire_actions(ui: &Rc<DeepUi>, folder_btn: &gtk::Button) {
    ui.run_btn.connect_clicked(clone!(
        #[strong]
        ui,
        move |button| {
            if ui.in_flight.get() || run_blocker(&ui).is_some() {
                return;
            }
            // A restricted model (e.g. Gemma) needs license acceptance; the gate re-emits this click once accepted.
            let kind = ui.active_kind.get();
            if !crate::model_license::ensure_or_prompt(button, kind) {
                return;
            }
            let payload = CommandPayload::DeepAnalyzeAll(DeepAnalyzeAllPayload {
                model_kind: kind.to_string(),
                skip_existing: ui.skip_check.is_active(),
                tags_only: false,
                propose_renames: true,
                file_ids: None,
                excluded_folders: None,
            });
            if send_cmd(&ui, payload) {
                begin_run(&ui);
            }
        }
    ));

    folder_btn.connect_clicked(clone!(
        #[strong]
        ui,
        move |btn| {
            if ui.in_flight.get() {
                return;
            }
            // Same license gate as the run button, before the picker opens.
            if !crate::model_license::ensure_or_prompt(btn, ui.active_kind.get()) {
                return;
            }
            let dialog = gtk::FileDialog::builder()
                .title("Choose a folder to describe")
                .modal(true)
                .build();
            let parent = btn.root().and_downcast::<gtk::Window>();
            dialog.select_folder(
                parent.as_ref(),
                gio::Cancellable::NONE,
                clone!(
                    #[strong]
                    ui,
                    move |res| {
                        let Ok(file) = res else { return };
                        let Some(path) = file.path() else { return };
                        let payload = CommandPayload::DeepAnalyzeFolder(DeepAnalyzeFolderPayload {
                            path_prefix: path.to_string_lossy().into_owned(),
                            model_kind: ui.active_kind.get().to_string(),
                        });
                        if send_cmd(&ui, payload) {
                            begin_run(&ui);
                        }
                    }
                ),
            );
        }
    ));

    ui.cancel_btn.connect_clicked(clone!(
        #[strong]
        ui,
        move |_| {
            send_cmd(&ui, CommandPayload::DeepAnalyzeCancel(Empty {}));
        }
    ));

    ui.review_btn.connect_clicked(clone!(
        #[strong]
        ui,
        move |button| {
            let open = !ui.smart_revealer.reveals_child();
            ui.smart_revealer.set_reveal_child(open);
            button.set_label(if open {
                "Hide suggested names"
            } else {
                "Review suggested names…"
            });
        }
    ));

    ui.skip_check.connect_toggled(clone!(
        #[strong]
        ui,
        move |_| sync_run_state(&ui),
    ));

    ui.apply_all.connect_clicked(clone!(
        #[strong]
        ui,
        move |button| {
            let count = ui.proposed.borrow().len();
            if count == 0 {
                apply_file_tags_modes(&ui, &[false, true]);
                return;
            }
            let files = plural(count, "file");
            let dialog = adw::AlertDialog::new(
                Some(&format!("Rename {files} to the suggested names?")),
                Some(
                    "The files keep their folders; only their names change. Tags and people are added too. FileID can't undo renames yet.",
                ),
            );
            let confirm = format!("Rename {files}");
            dialog.add_responses(&[("cancel", "Cancel"), ("rename", confirm.as_str())]);
            dialog.set_response_appearance("rename", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let ui = ui.clone();
            dialog.connect_response(None, move |_, response| {
                if response == "rename" {
                    rename_all(&ui);
                }
            });
            dialog.present(Some(button));
        }
    ));

    ui.apply_tags.connect_clicked(clone!(
        #[strong]
        ui,
        move |_| apply_file_tags(&ui, false),
    ));
    ui.apply_people.connect_clicked(clone!(
        #[strong]
        ui,
        move |_| apply_file_tags(&ui, true),
    ));
}

fn rename_all(ui: &Rc<DeepUi>) {
    let renames: Vec<RenameEntry> = ui
        .proposed
        .borrow()
        .iter()
        .map(|r| RenameEntry {
            file_id: r.id,
            new_name: r.new_name(),
        })
        .collect();
    if renames.is_empty() {
        return;
    }
    if send_cmd(
        ui,
        CommandPayload::RenameFiles(RenameFilesPayload { renames }),
    ) {
        schedule_refresh(ui, 900);
    }
    apply_file_tags_modes(ui, &[false, true]);
}

fn apply_file_tags(ui: &Rc<DeepUi>, people: bool) {
    apply_file_tags_modes(ui, &[people]);
}

fn apply_file_tags_modes(ui: &Rc<DeepUi>, modes: &[bool]) {
    if ui.in_flight.get() || ui.apply_in_flight.replace(true) {
        return;
    }
    let generation = ui.apply_generation.get().wrapping_add(1);
    ui.apply_generation.set(generation);
    sync_apply_buttons(ui);
    ui.apply_status.set_text(if modes.len() == 1 && modes[0] {
        "Reading people's names…"
    } else if modes.len() == 1 {
        "Reading tags…"
    } else {
        "Reading tags and people's names…"
    });
    let modes = modes.to_vec();
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let mut expected_results = 0usize;
        let mut requested_files = 0usize;
        let mut groups = Vec::new();
        for people in modes {
            groups.extend(query_tag_groups(people).recv().await.unwrap_or_default());
        }
        // Listen only once the reads are done, and before the first command
        // goes out, so no result can be missed.
        let event_rx = ui.engine.borrow_mut().subscribe();
        for (tag, ids) in groups {
            if ids.is_empty() {
                continue;
            }
            let sent = ui.engine.borrow_mut().send(CommandPayload::ApplyTags(
                fileid_engine::ipc::ApplyTagsPayload {
                    file_ids: ids.clone(),
                    tags: vec![tag],
                    mode: fileid_engine::ipc::TagMode::Add,
                },
            ));
            if sent.is_ok() {
                requested_files += ids.len();
                expected_results += 1;
            } else {
                fileid_log::warn!(target: "deep_analyze", "applyTags command could not be sent");
            }
        }

        if expected_results == 0 {
            finish_apply_tags(&ui, generation, "Nothing to add yet.");
            return;
        }

        // A missing result must not strand the controls: the timeout ends the
        // wait itself, so this task and its subscription never outlive it.
        let deadline = event_rx.deadline(Duration::from_secs(APPLY_TAGS_TIMEOUT_SECS));

        let mut received_results = 0usize;
        let mut succeeded = 0u32;
        let mut failed = 0u32;
        while received_results < expected_results {
            let Ok(event) = event_rx.recv().await else {
                break;
            };
            match &*event {
                EngineEvent::BulkActionResult(result) if result.action == "applyTags" => {
                    received_results += 1;
                    succeeded = succeeded.saturating_add(result.succeeded);
                    failed = failed.saturating_add(result.failed);
                }
                EngineEvent::Exited => break,
                _ => {}
            }
        }
        if deadline.fired() {
            finish_apply_tags(
                &ui,
                generation,
                "FileID didn't finish adding tags. Try again in a moment.",
            );
            return;
        }
        if received_results == expected_results {
            let status = if failed == 0 {
                format!(
                    "Done: added {} to files.",
                    plural(succeeded as usize, "tag")
                )
            } else {
                format!(
                    "Added {}; {failed} of {requested_files} couldn't be written.",
                    plural(succeeded as usize, "tag")
                )
            };
            finish_apply_tags(&ui, generation, &status);
        } else if ui.apply_in_flight.get() && ui.apply_generation.get() == generation {
            finish_apply_tags(
                &ui,
                generation,
                "FileID restarted before the tags were added. Try again.",
            );
        }
    });
}

fn finish_apply_tags(ui: &Rc<DeepUi>, generation: u64, status: &str) {
    if ui.apply_generation.get() != generation || !ui.apply_in_flight.get() {
        return;
    }
    ui.apply_in_flight.set(false);
    sync_apply_buttons(ui);
    ui.apply_status.set_text(status);
}

fn sync_apply_buttons(ui: &DeepUi) {
    let idle = !ui.apply_in_flight.get();
    let named = ui.counts.get().named_people > 0;
    ui.apply_tags.set_sensitive(idle);
    ui.apply_people.set_sensitive(idle && named);
    ui.apply_people.set_tooltip_text(Some(if named {
        "Tag each photo with the names of the people in it"
    } else {
        "Name someone on the People page first"
    }));
    ui.apply_all.set_sensitive(idle);
    let renames = ui.proposed.borrow().len();
    if renames > 0 {
        ui.apply_all
            .set_label(&format!("Add tags and rename {}", plural(renames, "file")));
        ui.apply_all.set_tooltip_text(Some(
            "Adds tags and people, and renames files to their suggested names. You confirm first.",
        ));
    } else {
        ui.apply_all.set_label("Add tags and names");
        ui.apply_all
            .set_tooltip_text(Some("Adds tags and people's names to the files"));
    }
}

fn run_blocker(ui: &DeepUi) -> Option<String> {
    if !vlm_runtime_available() {
        return Some(
            "Describing needs the llama.cpp runtime (llama-server), which isn't in this installation. Packaged builds include it; for a source build, point FILEID_LLAMA_SERVER at a local llama-server."
                .into(),
        );
    }
    if !active_fits(ui) {
        return Some(format!(
            "{} needs more memory than this computer has. Choose a smaller model below.",
            active_display(ui)
        ));
    }
    if ui.in_flight.get() {
        return Some("FileID is already describing files.".into());
    }
    let counts = ui.counts.get();
    if counts.total_files == 0 {
        return Some("Scan a folder first.".into());
    }
    if ui.skip_check.is_active() && counts.pending == 0 {
        return Some(
            "Every file is already described. Turn off \"Only files not described yet\" to describe them again."
                .into(),
        );
    }
    None
}

fn sync_run_state(ui: &DeepUi) {
    let counts = ui.counts.get();
    let in_flight = ui.in_flight.get();
    let count = if ui.skip_check.is_active() {
        counts.pending
    } else {
        counts.total_files
    }
    .max(0) as usize;
    ui.run_btn.set_label(&if count > 0 {
        format!("Describe {}", plural(count, "file"))
    } else {
        "Describe files".to_string()
    });
    let names_waiting = !ui.proposed.borrow().is_empty();
    ui.run_btn.set_css_classes(if names_waiting {
        &["pill"]
    } else {
        &["gold-button"]
    });
    let blocker = run_blocker(ui);
    ui.run_btn.set_sensitive(blocker.is_none());
    ui.run_btn
        .set_tooltip_text(Some(blocker.as_deref().unwrap_or(
            "Write a description and a suggested name for each file. You can stop at any time.",
        )));
    ui.cancel_btn.set_visible(in_flight);
    match blocker.filter(|_| !in_flight) {
        Some(reason) => ui.run_meta.set_text(&reason),
        None => ui
            .run_meta
            .set_text("You can keep using your computer while this runs."),
    }
    ui.naming_banner.set_visible(
        counts.people > 0 && counts.named_people == 0 && !in_flight && !ui.tip_dismissed.get(),
    );
    sync_apply_buttons(ui);
}

fn plural(count: usize, noun: &str) -> String {
    format!(
        "{} {noun}{}",
        crate::shell::grouped(count as u64),
        if count == 1 { "" } else { "s" }
    )
}

fn rename_summary(
    succeeded: u32,
    failed: u32,
    messages: &[fileid_engine::ipc::BulkActionItem],
) -> String {
    if failed == 0 {
        return format!("Renamed {}.", plural(succeeded as usize, "file"));
    }
    let reason = messages
        .iter()
        .find(|item| !item.ok)
        .and_then(|item| item.message.as_deref())
        .filter(|message| !crate::engine_errors::looks_technical(message));
    let head = format!(
        "Renamed {}; {failed} couldn't be renamed.",
        plural(succeeded as usize, "file")
    );
    match reason {
        Some(reason) => format!("{head} {reason}"),
        None => head,
    }
}

/// Re-reads the DB shortly after a fire-and-forget command; `renameResult` events are not surfaced.
fn schedule_refresh(ui: &Rc<DeepUi>, ms: u64) {
    let ui = ui.clone();
    glib::timeout_add_local_once(Duration::from_millis(ms), move || refresh(&ui));
}

/// Shows the running state as soon as a run is requested, before the first engine event.
fn begin_run(ui: &Rc<DeepUi>) {
    ui.in_flight.set(true);
    ui.run_btn.set_sensitive(false);
    ui.cancel_btn.set_visible(true);
    ui.completion_card.set_visible(false);
    ui.progress_card.set_visible(false);
    ui.starting_subtitle.set_text(STARTING_SUBTITLE);
    reveal(&ui.starting_card);
    sync_run_state(ui);
}

/// Tears down the live cards on crash, cancel or clean exit.
fn end_run(ui: &Rc<DeepUi>) {
    ui.in_flight.set(false);
    ui.starting_card.set_visible(false);
    ui.progress_card.set_visible(false);
    ui.cancel_btn.set_visible(false);
    sync_run_state(ui);
}

fn apply_event(ui: &Rc<DeepUi>, ev: &EngineEvent) {
    match ev {
        EngineEvent::DeepAnalyzeStarting(s) => {
            ui.in_flight.set(true);
            ui.progress_card.set_visible(false);
            ui.completion_card.set_visible(false);
            ui.download_card.set_visible(false);
            ui.starting_subtitle.set_text(&s.message);
            reveal(&ui.starting_card);
            sync_run_state(ui);
        }
        EngineEvent::DeepAnalyzeProgress(p) => {
            let was_running = ui.in_flight.replace(true);
            ui.starting_card.set_visible(false);
            if !was_running {
                sync_run_state(ui);
            }
            let total = p.total.max(1) as f64;
            ui.progress_bar.set_fraction(p.processed as f64 / total);
            ui.progress_count.set_text(&format!(
                "{} of {} files",
                crate::shell::grouped(p.processed),
                crate::shell::grouped(p.total)
            ));
            match p.eta_seconds {
                Some(eta) => ui
                    .progress_eta
                    .set_text(&format!("about {} left", format_duration(eta))),
                None => ui.progress_eta.set_text(""),
            }
            match p.current_path.as_deref() {
                Some(path) => ui
                    .progress_file
                    .set_text(fileid_engine::util::display::basename(path)),
                None => ui.progress_file.set_text(""),
            }
            match p.current_caption.as_deref().filter(|s| !s.is_empty()) {
                Some(cap) => {
                    ui.progress_caption.set_text(cap);
                    ui.progress_caption.set_visible(true);
                }
                None => ui.progress_caption.set_visible(false),
            }
            reveal(&ui.progress_card);
        }
        EngineEvent::DeepAnalyzeFileDone(d) => {
            ui.last_desc.set_text(&d.description);
            ui.last_inherited
                .set_visible(d.inherited_from_file_id.is_some());
            match d.proposed_name.as_deref().filter(|s| !s.is_empty()) {
                Some(name) => {
                    ui.last_name.set_text(&format!("Suggested name: {name}"));
                    ui.last_name.set_visible(true);
                }
                None => ui.last_name.set_visible(false),
            }
            reveal(&ui.last_card);
        }
        EngineEvent::DeepAnalyzeComplete(c) => {
            end_run(ui);
            ui.completion_icon
                .set_text(if c.cancelled { "✗" } else { "✓" });
            ui.completion_icon.set_css_classes(if c.cancelled {
                &["lavender-accent"]
            } else {
                &["gold-accent"]
            });
            ui.completion_title
                .set_text(if c.cancelled { "Stopped" } else { "Finished" });
            let failed = if c.failed > 0 {
                format!(" · {} couldn't be read", c.failed)
            } else {
                String::new()
            };
            ui.completion_label.set_text(&format!(
                "{} described{failed} · took {}",
                plural(c.processed as usize, "file"),
                format_duration(c.total_seconds),
            ));
            reveal(&ui.completion_card);
            refresh(ui);
        }
        EngineEvent::ModelDownloadProgress(m) => {
            ui.download_label.set_text(&m.message);
            ui.download_bar.set_fraction(m.fraction.clamp(0.0, 1.0));
            ui.download_card.set_visible(true);
            if m.fraction >= 1.0
                && ui
                    .choices
                    .borrow()
                    .iter()
                    .any(|choice| choice.id == m.model_kind)
            {
                request_catalog(ui);
            }
        }
        EngineEvent::Ready => request_catalog(ui),
        EngineEvent::ModelCatalog(catalog)
            if catalog.request_id == *ui.catalog_request.borrow() =>
        {
            let shown =
                vlm_picker::choices(&catalog.models, ui.active_kind.get(), static_kind, |id| {
                    fileid_engine::models::license::policy_for(id).is_some()
                });
            if !shown.is_empty() {
                let recommended =
                    engine_recommended_kind(&shown, catalog.recommended_id.as_deref());
                if recommended.is_some() {
                    ENGINE_RECOMMENDED_KIND.with(|cell| cell.set(recommended));
                }
                ui.choices.replace(shown);
                if let Some(kind) = recommended.filter(|_| !ui.user_picked.get()) {
                    ui.active_kind.set(kind);
                    ui.skip_check
                        .set_tooltip_text(Some(&skip_tooltip(&active_display(ui))));
                }
                render_picker(ui);
                refresh(ui);
            }
        }
        EngineEvent::ScanComplete(_) => refresh(ui),
        EngineEvent::BulkActionResult(result) if result.action == "renameFiles" => {
            ui.apply_status.set_text(&rename_summary(
                result.succeeded,
                result.failed,
                &result.messages,
            ));
            ui.apply_status.set_visible(true);
            refresh(ui);
        }
        EngineEvent::Error { kind, .. } if error_ends_deep_run(kind) => end_run(ui),
        EngineEvent::Exited => end_run(ui),
        _ => {}
    }
}

/// A busy bounce means a run IS going, and a server-format fallback keeps the
/// run alive on the slower path; neither may tear down the live run.
pub(crate) fn error_ends_deep_run(kind: &str) -> bool {
    match kind {
        "deep_analyze_already_running" => false,
        "deep_load_failed"
        | "deep_source_changed"
        | "llama_cpp_missing"
        | "model_license_not_accepted"
        | "models_not_installed" => true,
        _ => kind.starts_with("deep_analyze"),
    }
}

fn refresh(ui: &Rc<DeepUi>) {
    let active = ui.active_kind.get().to_string();
    ui.lbl_active.set_text(&active_display(ui));

    let rx = query_status(active.clone());
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            if let Ok(c) = rx.recv().await {
                apply_status(&ui, c);
            }
        }
    ));

    let rx2 = query_proposed();
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            if let Ok(rows) = rx2.recv().await {
                apply_proposed(&ui, rows);
            }
        }
    ));
}

fn apply_status(ui: &Rc<DeepUi>, c: StatusCounts) {
    ui.counts.set(c);
    ui.lbl_total
        .set_text(&plural(c.total_files.max(0) as usize, "file"));
    ui.lbl_pending
        .set_text(&plural(c.pending.max(0) as usize, "file"));
    let secs = c.pending as f64 * active_secs_per_image(ui);
    ui.lbl_eta
        .set_text(&format!("about {}", format_duration(secs)));
    ui.lbl_eta_key.set_visible(c.pending > 0);
    ui.lbl_eta.set_visible(c.pending > 0);
    ui.status_empty.set_visible(c.total_files == 0);
    sync_run_state(ui);
}

fn apply_proposed(ui: &Rc<DeepUi>, rows: Vec<ProposedRow>) {
    while let Some(child) = ui.smart_list.first_child() {
        ui.smart_list.remove(&child);
    }
    ui.smart_count.set_text(&plural(rows.len(), "file"));
    for row in &rows {
        ui.smart_list.append(&build_proposed_row(ui, row));
    }
    ui.smart_card.set_visible(!rows.is_empty());
    *ui.proposed.borrow_mut() = rows;
    sync_run_state(ui);
}

fn build_proposed_row(ui: &Rc<DeepUi>, row: &ProposedRow) -> gtk::Box {
    let hbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();

    let names = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    let old = gtk::Label::builder()
        .label(&row.name)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .single_line_mode(true)
        .build();
    let new = gtk::Label::builder()
        .label(format!("→ {}", row.new_name()))
        .xalign(0.0)
        .css_classes(["gold-accent"])
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .single_line_mode(true)
        .build();
    names.append(&old);
    names.append(&new);
    if !row.description.is_empty() {
        let cap = gtk::Label::builder()
            .label(&row.description)
            .xalign(0.0)
            .css_classes(["tile-caption"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        names.append(&cap);
    }
    hbox.append(&names);

    let reanalyze = gtk::Button::builder()
        .label("Describe again")
        .css_classes(["pill"])
        .tooltip_text("Write a new description and suggested name for this file")
        .valign(gtk::Align::Center)
        .build();
    let id = row.id;
    reanalyze.connect_clicked(clone!(
        #[strong]
        ui,
        move |button| {
            if ui.in_flight.get() {
                return;
            }
            let kind = ui.active_kind.get();
            if !crate::model_license::ensure_or_prompt(button, kind) {
                return;
            }
            if send_cmd(
                &ui,
                CommandPayload::DeepAnalyzeFile(DeepAnalyzeFilePayload {
                    file_id: id,
                    model_kind: kind.to_string(),
                }),
            ) {
                begin_run(&ui);
            }
        }
    ));
    hbox.append(&reanalyze);

    let rename = gtk::Button::builder()
        .label("Rename")
        .css_classes(["gold-button"])
        .valign(gtk::Align::Center)
        .build();
    let new_name = row.new_name();
    rename.connect_clicked(clone!(
        #[strong]
        ui,
        move |_| {
            if send_cmd(
                &ui,
                CommandPayload::RenameFiles(RenameFilesPayload {
                    renames: vec![RenameEntry {
                        file_id: id,
                        new_name: new_name.clone(),
                    }],
                }),
            ) {
                schedule_refresh(&ui, 700);
            }
        }
    ));
    hbox.append(&rename);

    hbox
}

pub fn vlm_runtime_available() -> bool {
    fileid_engine::models::llama_server_available()
}

/// The engine-independent picker shown until `listModels` answers: the
/// built-in description models that fit this machine, plus the active one.
fn fallback_choices(active: &str) -> Vec<VlmChoice> {
    let ram = fileid_engine::platform::physical_memory_gb();
    VLMS.iter()
        .map(|vlm| {
            let (installed, gib) = model_install_info(vlm.key);
            VlmChoice {
                id: vlm.key,
                name: vlm.display.to_owned(),
                license: vlm.license.to_owned(),
                terms_required: fileid_engine::models::license::policy_for(vlm.key).is_some(),
                resident_gb: vlm.ram_gb,
                download_gb: gib * 1.073_741_824,
                installed,
                curated: true,
                fits: ram <= 0.0 || vlm_fits(vlm.key, ram, 0.0, None),
                measured_secs_per_image: None,
            }
        })
        .filter(|choice| choice.fits || choice.id == active)
        .collect()
}

/// The engine's `'static` key for a model id (curated or runnable catalog).
fn static_kind(id: &str) -> Option<&'static str> {
    match registry::lookup_full(id) {
        LookupResult::Found(model) => Some(model.id),
        LookupResult::Unknown => None,
    }
}

fn kind_display(key: &str) -> String {
    VLMS.iter()
        .find(|vlm| vlm.key == key)
        .map(|vlm| vlm.display.to_owned())
        .or_else(|| match registry::lookup_full(key) {
            LookupResult::Found(model) => Some(model.display_name.to_owned()),
            LookupResult::Unknown => None,
        })
        .unwrap_or_else(|| key.to_owned())
}

fn active_choice(ui: &DeepUi) -> Option<VlmChoice> {
    let active = ui.active_kind.get();
    ui.choices
        .borrow()
        .iter()
        .find(|choice| choice.id == active)
        .cloned()
}

fn active_display(ui: &DeepUi) -> String {
    active_choice(ui).map_or_else(|| kind_display(ui.active_kind.get()), |choice| choice.name)
}

fn active_fits(ui: &DeepUi) -> bool {
    active_choice(ui).is_none_or(|choice| choice.fits)
}

fn active_secs_per_image(ui: &DeepUi) -> f64 {
    let active = ui.active_kind.get();
    match active_choice(ui) {
        Some(choice) if choice.measured_secs_per_image.is_some() => choice.secs_per_image(),
        choice => VLMS
            .iter()
            .find(|vlm| vlm.key == active)
            .map(|vlm| vlm.secs_per_image)
            .or(choice.map(|choice| choice.secs_per_image()))
            .unwrap_or(VLMS[0].secs_per_image),
    }
}

fn request_catalog(ui: &DeepUi) {
    if !ui.engine.borrow().is_ready() {
        return;
    }
    let id = format!("describe-models-{}", glib::monotonic_time());
    if ui
        .engine
        .borrow_mut()
        .list_models(&id, Some("vision"))
        .is_ok()
    {
        ui.catalog_request.replace(id);
    }
}

fn render_picker(ui: &Rc<DeepUi>) {
    while let Some(child) = ui.picker_box.first_child() {
        ui.picker_box.remove(&child);
    }
    ui.pick_rows.borrow_mut().clear();
    let choices = ui.choices.borrow().clone();
    let active = ui.active_kind.get();
    let leading = vlm_picker::leading_count(&choices, active);
    for choice in &choices[..leading] {
        let row = pick_row(ui, choice);
        ui.picker_box.append(&row);
    }
    if leading < choices.len() {
        let more = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .build();
        for choice in &choices[leading..] {
            more.append(&pick_row(ui, choice));
        }
        let expander = gtk::Expander::builder()
            .label(format!(
                "More models that fit this computer ({})",
                choices.len() - leading
            ))
            .child(&more)
            .build();
        ui.picker_box.append(&expander);
    }
    ui.picker_box.append(&wrap_caption(
        "Only models that fit this computer's memory and are free for commercial use are listed. Catalog models haven't been measured here yet; Settings → Model catalog can benchmark them.",
    ));
}

fn pick_row(ui: &Rc<DeepUi>, choice: &VlmChoice) -> gtk::Button {
    let is_active = choice.id == ui.active_kind.get();
    let indicator = gtk::Label::builder()
        .label(if is_active { "●" } else { "○" })
        .valign(gtk::Align::Start)
        .build();
    let title = gtk::Label::builder()
        .label(&choice.name)
        .xalign(0.0)
        .build();
    if is_active {
        indicator.add_css_class("gold-accent");
        title.add_css_class("gold-accent");
    }
    let badge = gtk::Label::builder()
        .label(choice.badge())
        .css_classes(if choice.installed {
            ["kind-badge"]
        } else {
            ["dim-label"]
        })
        .valign(gtk::Align::Center)
        .build();
    let title_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    title_row.append(&title);
    title_row.append(&badge);
    let stats = gtk::Label::builder()
        .label(choice.stats())
        .xalign(0.0)
        .wrap(true)
        .css_classes(["tile-caption"])
        .build();
    let text_col = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    text_col.append(&title_row);
    text_col.append(&stats);
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(10)
        .margin_end(10)
        .build();
    inner.append(&indicator);
    inner.append(&text_col);
    let btn = gtk::Button::builder()
        .css_classes(["glass-card"])
        .child(&inner)
        .sensitive(vlm_runtime_available())
        .build();
    if is_active {
        btn.add_css_class("file-tile-selected");
    }
    btn.update_property(&[gtk::accessible::Property::Label(&format!(
        "{}, {}, {}",
        choice.name,
        choice.badge(),
        choice.stats()
    ))]);
    let key = choice.id;
    let name = choice.name.clone();
    btn.connect_clicked(clone!(
        #[strong]
        ui,
        move |_| {
            ui.active_kind.set(key);
            ui.user_picked.set(true);
            for row in ui.pick_rows.borrow().iter() {
                let active = row.key == key;
                if active {
                    row.btn.add_css_class("file-tile-selected");
                    row.indicator.set_text("●");
                    row.indicator.add_css_class("gold-accent");
                    row.title.add_css_class("gold-accent");
                } else {
                    row.btn.remove_css_class("file-tile-selected");
                    row.indicator.set_text("○");
                    row.indicator.remove_css_class("gold-accent");
                    row.title.remove_css_class("gold-accent");
                }
            }
            ui.skip_check.set_tooltip_text(Some(&skip_tooltip(&name)));
            refresh(&ui);
        }
    ));
    ui.pick_rows.borrow_mut().push(PickRow {
        key,
        btn: btn.clone(),
        indicator,
        title,
    });
    btn
}

/// (installed, approx-GB) for a VLM kind, read from the shared engine registry.
fn model_install_info(key: &str) -> (bool, f64) {
    match registry::lookup_full(key) {
        LookupResult::Found(model) => {
            let bytes: u64 = model.files.iter().map(|f| f.approx_bytes).sum();
            let installed = registry::installation_complete(&model);
            (installed, bytes as f64 / 1_073_741_824.0)
        }
        LookupResult::Unknown => (false, 0.0),
    }
}

#[derive(Clone, Copy, Default)]
struct StatusCounts {
    total_files: i64,
    pending: i64,
    named_people: i64,
    people: i64,
}

#[derive(Clone)]
struct ProposedRow {
    id: i64,
    name: String,
    extension: String,
    proposed: String,
    description: String,
}

impl ProposedRow {
    fn new_name(&self) -> String {
        if self.extension.is_empty() {
            self.proposed.clone()
        } else {
            format!("{}.{}", self.proposed, self.extension)
        }
    }
}

fn query_status(active: String) -> crate::channel::Receiver<StatusCounts> {
    crate::engine_client::read_db(move |conn| status_counts(conn, &active))
}

fn status_counts(conn: &fileid_sqlite::Connection, active: &str) -> StatusCounts {
    let total_files: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE kind IN ('image','video','pdf','doc','audio','model') \
             AND failed = 0 AND (kind != 'model' OR lower(path_text) LIKE '%.obj')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let pending: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE kind IN ('image','video','pdf','doc','audio','model') \
             AND failed = 0 AND (kind != 'model' OR lower(path_text) LIKE '%.obj') \
             AND (vlm_full_model IS NULL OR vlm_full_model <> ?1
                  OR length(trim(coalesce(vlm_description, ''), char(9,10,13,32))) = 0)",
            fileid_sqlite::params![active],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let named_people: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM persons WHERE (name IS NOT NULL AND TRIM(name) <> '') \
             OR (first_name IS NOT NULL AND TRIM(first_name) <> '') \
             OR (last_name IS NOT NULL AND TRIM(last_name) <> '')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let people: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM persons WHERE IFNULL(is_unknown, 0) = 0",
            [],
            |r| r.get(0),
        )
        .or_else(|_| conn.query_row("SELECT COUNT(*) FROM persons", [], |r| r.get(0)))
        .unwrap_or(0);
    StatusCounts {
        total_files,
        pending,
        named_people,
        people,
    }
}

fn query_proposed() -> crate::channel::Receiver<Vec<ProposedRow>> {
    crate::engine_client::read_db(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT id, path_text, extension, vlm_proposed_name, vlm_description FROM files \
             WHERE vlm_proposed_name IS NOT NULL AND vlm_proposed_name <> '' \
             ORDER BY vlm_analyzed_at DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let mapped = stmt.query_map(fileid_sqlite::params![PROPOSED_LIMIT], |r| {
            let path: String = r.get(1)?;
            let name = std::path::Path::new(&path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            Ok(ProposedRow {
                id: r.get(0)?,
                name,
                extension: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                proposed: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                description: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            })
        });
        match mapped {
            Ok(iter) => iter
                .collect::<fileid_sqlite::Result<Vec<_>>>()
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    })
}

fn query_tag_groups(people: bool) -> crate::channel::Receiver<Vec<(String, Vec<i64>)>> {
    crate::engine_client::read_db(move |conn| {
        let sql = if people {
            "SELECT fp.file_id, p.title, p.first_name, p.middle_name, p.last_name, p.suffix, p.name \
             FROM face_prints fp INNER JOIN persons p ON p.id = fp.person_id \
             INNER JOIN files f ON f.id = fp.file_id \
             WHERE f.failed = 0 AND IFNULL(p.is_unknown, 0) = 0 \
             AND (p.name IS NOT NULL OR p.title IS NOT NULL OR p.first_name IS NOT NULL \
                  OR p.middle_name IS NOT NULL OR p.last_name IS NOT NULL OR p.suffix IS NOT NULL)"
        } else {
            "SELECT file_id, tag, NULL, NULL, NULL, NULL, NULL FROM tags \
             INNER JOIN files ON files.id = tags.file_id \
             WHERE files.failed = 0 AND tag IS NOT NULL AND tag <> ''"
        };
        let Ok(mut stmt) = conn.prepare(sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |row| {
            let file_id = row.get::<_, i64>(0)?;
            if people {
                let mut parts = Vec::new();
                for index in 1..=5 {
                    if let Ok(Some(value)) = row.get::<_, Option<String>>(index) {
                        let value = value.trim();
                        if !value.is_empty() {
                            parts.push(value.to_string());
                        }
                    }
                }
                let legacy = row.get::<_, Option<String>>(6)?.unwrap_or_default();
                Ok((file_id, person_tag_name(&parts, &legacy)))
            } else {
                Ok((file_id, row.get::<_, String>(1)?))
            }
        }) else {
            return Vec::new();
        };
        group_tag_rows(rows.flatten())
    })
}

fn group_tag_rows(rows: impl IntoIterator<Item = (i64, String)>) -> Vec<(String, Vec<i64>)> {
    let mut grouped: std::collections::BTreeMap<String, std::collections::BTreeSet<i64>> =
        std::collections::BTreeMap::new();
    for (file_id, raw_tag) in rows {
        let tag = raw_tag.trim();
        if tag.is_empty() {
            continue;
        }
        grouped.entry(tag.to_string()).or_default().insert(file_id);
    }
    grouped
        .into_iter()
        .map(|(tag, ids)| (tag, ids.into_iter().collect()))
        .collect()
}

fn person_tag_name(parts: &[String], legacy: &str) -> String {
    if parts.is_empty() {
        legacy.trim().to_string()
    } else {
        parts.join(" ")
    }
}

const STARTING_SUBTITLE: &str =
    "Loading the model on this computer. The first description usually appears within 15 seconds.";
const NOT_READY: &str = "FileID is still getting ready. Try again in a moment.";

fn skip_tooltip(display: &str) -> String {
    format!("Leave this on to skip files that already have a description from {display}")
}

fn build_header() -> gtk::Label {
    wrap_caption(
        "FileID's local AI looks at each file, writes a sentence about it and suggests a clearer name. Nothing is renamed until you approve it.",
    )
}

fn build_explainer() -> gtk::Box {
    let card = glass_card();
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    let icon = gtk::Image::from_icon_name("starred-symbolic");
    icon.add_css_class("gold-accent");
    icon.set_valign(gtk::Align::Start);
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .build();
    text.append(&heading("Tags and descriptions"));
    text.append(&wrap_caption(
        "Tags like sunset, beach or dog are added automatically during the scan, so search \
         already works. Describing is an optional extra step: the AI writes a full sentence about \
         each file and suggests a clearer name, using the names you gave people. It is slower, so \
         it runs only when you ask.",
    ));
    let dismiss = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Start)
        .tooltip_text("Hide this explanation")
        .build();
    dismiss.update_property(&[gtk::accessible::Property::Label("Hide this explanation")]);
    dismiss.connect_clicked(clone!(
        #[weak]
        card,
        move |_| card.set_visible(false)
    ));
    row.append(&icon);
    row.append(&text);
    row.append(&dismiss);
    card.append(&row);
    card
}

fn build_status_card(
    empty: &gtk::Label,
    active: &gtk::Label,
    total: &gtk::Label,
    pending: &gtk::Label,
    eta_key: &gtk::Label,
    eta: &gtk::Label,
) -> gtk::Box {
    let card = glass_card();
    card.append(&heading("This library"));
    card.append(empty);
    let grid = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(16)
        .build();
    grid.attach(&dim_key("Can be described"), 0, 0, 1, 1);
    grid.attach(total, 1, 0, 1, 1);
    grid.attach(&dim_key("Not described yet"), 0, 1, 1, 1);
    grid.attach(pending, 1, 1, 1, 1);
    grid.attach(eta_key, 0, 2, 1, 1);
    grid.attach(eta, 1, 2, 1, 1);
    grid.attach(&dim_key("AI model"), 0, 3, 1, 1);
    grid.attach(active, 1, 3, 1, 1);
    card.append(&grid);
    card
}

fn build_picker_card(picker_box: &gtk::Box, download_card: &gtk::Box) -> gtk::Box {
    let card = glass_card();
    card.append(&heading("Description model"));
    let runtime_note = if vlm_runtime_available() {
        "The model downloads the first time you describe."
    } else {
        "This installation has no llama.cpp runtime (llama-server), so don't download a model for it yet."
    };
    card.append(&wrap_caption(&format!(
        "The AI that writes descriptions and suggested names. Bigger models write better but need more memory. {runtime_note}"
    )));
    card.append(picker_box);
    card.append(download_card);
    card
}

fn build_actions_card(
    naming_banner: &gtk::Box,
    skip_check: &gtk::CheckButton,
    run_btn: &gtk::Button,
    folder_btn: &gtk::Button,
    cancel_btn: &gtk::Button,
    run_meta: &gtk::Label,
) -> gtk::Box {
    let card = glass_card();
    card.append(&heading("Describe files"));
    card.append(naming_banner);
    card.append(skip_check);
    let actions = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .build();
    actions.append(run_btn);
    actions.append(folder_btn);
    actions.append(cancel_btn);
    card.append(&actions);
    card.append(run_meta);
    card
}

fn build_apply_card(
    status: &gtk::Label,
    tags: &gtk::Button,
    people: &gtk::Button,
    all: &gtk::Button,
) -> gtk::Box {
    let card = glass_card();
    card.append(&heading("Save to your files"));
    card.append(&wrap_caption(
        "Add what FileID found to the files themselves as Linux file tags, so file managers that read them can find them too. Your own tags are kept.",
    ));
    let actions = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .homogeneous(true)
        .build();
    actions.append(tags);
    actions.append(people);
    card.append(&actions);
    card.append(all);
    card.append(status);
    card
}

fn build_naming_banner() -> (gtk::Box, gtk::Button) {
    let banner = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .css_classes(["glass-card"])
        .build();
    banner.set_visible(false);
    let icon = gtk::Image::from_icon_name("avatar-default-symbolic");
    icon.add_css_class("lavender-accent");
    icon.set_valign(gtk::Align::Start);
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .build();
    text.append(&heading("Tip: name people first"));
    text.append(&wrap_caption(
        "With names, descriptions read \"Mia playing piano\" instead of \"a person playing piano\". \
         You can also describe now and again later.",
    ));
    let dismiss = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Start)
        .tooltip_text("Hide this tip")
        .build();
    dismiss.update_property(&[gtk::accessible::Property::Label("Hide this tip")]);
    banner.append(&icon);
    banner.append(&text);
    banner.append(&dismiss);
    (banner, dismiss)
}

fn build_smart_card(
    count: &gtk::Label,
    review_btn: &gtk::Button,
    revealer: &crate::motion::SpringRevealer,
) -> gtk::Box {
    let card = glass_card();
    let head = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    head.append(&heading("Suggested names"));
    let spacer = gtk::Box::builder().hexpand(true).build();
    head.append(&spacer);
    head.append(count);
    card.append(&head);
    card.append(&wrap_caption(
        "FileID suggested clearer names for these files. Check them and choose which to use; nothing is renamed until you do.",
    ));
    card.append(review_btn);
    card.append(revealer);
    card
}

fn build_starting_card(subtitle: &gtk::Label) -> gtk::Box {
    let card = glass_card();
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    let spinner = gtk::Spinner::builder().spinning(true).build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .build();
    text.append(&heading("Getting the AI ready…"));
    text.append(subtitle);
    row.append(&spinner);
    row.append(&text);
    card.append(&row);
    card
}

fn build_progress_card(
    bar: &gtk::ProgressBar,
    count: &gtk::Label,
    eta: &gtk::Label,
    file: &gtk::Label,
    caption: &gtk::Label,
) -> gtk::Box {
    let card = glass_card();
    let head = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    head.append(&heading("Describing files…"));
    let spacer = gtk::Box::builder().hexpand(true).build();
    head.append(&spacer);
    head.append(eta);
    card.append(&head);
    card.append(bar);
    card.append(count);
    card.append(file);
    card.append(caption);
    card
}

fn build_completion_card(icon: &gtk::Label, title: &gtk::Label, label: &gtk::Label) -> gtk::Box {
    let card = glass_card();
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    row.append(icon);
    row.append(title);
    card.append(&row);
    card.append(label);
    card
}

fn build_last_card(desc: &gtk::Label, inherited: &gtk::Label, name: &gtk::Label) -> gtk::Box {
    let card = glass_card();
    card.append(&heading("Latest description"));
    card.append(desc);
    card.append(inherited);
    card.append(name);
    card
}

fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["title-4"])
        .build()
}

fn wrap_caption(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build()
}

fn dim_key(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build()
}

fn value_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["numeric"])
        .build()
}

fn reveal(card: &gtk::Box) {
    if card.is_visible() {
        return;
    }
    card.set_visible(true);
    let weak = card.downgrade();
    let _ = crate::spring::animate(card, 0.0, 1.0, move |v| {
        if let Some(c) = weak.upgrade() {
            c.set_opacity(v);
        }
    });
}

fn format_duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as i64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {sec}s")
    } else {
        format!("{sec}s")
    }
}

#[cfg(test)]
mod recommendation_tests {
    use super::*;

    const PLENTY: u64 = 200 * 1024 * 1024 * 1024;

    #[test]
    fn fit_is_the_engines_memory_rule() {
        assert!(vlm_fits("gemma_3_4b", 8.0, 6.0, None));
        assert!(
            !vlm_fits("qwen2_5_vl_7b", 8.0, 6.0, None),
            "a 7B model never fits an 8 GB machine"
        );
        assert!(
            vlm_fits("qwen2_5_vl_7b", 16.0, 0.0, None),
            "unknown free memory asks only about installed memory"
        );
        assert!(
            !vlm_fits("qwen2_5_vl_7b", 16.0, 3.0, None),
            "a busy 16 GB machine cannot load it now"
        );
        assert!(
            !vlm_fits("qwen2_5_vl_7b", 16.0, 12.0, Some(1024)),
            "disk still counts"
        );
        assert!(!vlm_fits("unknown_model", 64.0, 60.0, None));
    }

    #[test]
    fn low_ram_default_is_never_terms_gated() {
        for (total, available) in [(8.0, 6.0), (4.0, 3.0), (15.5, 2.0), (64.0, 1.0)] {
            let kind = recommended_vlm_kind(total, available, Some(PLENTY));
            assert!(
                fileid_engine::models::license::policy_for(kind).is_none(),
                "{kind} is terms-gated at {total} GB"
            );
        }
        assert_eq!(recommended_vlm_kind(8.0, 6.0, Some(PLENTY)), SMALL_VLM_KIND);
    }

    fn choice(id: &'static str, terms_required: bool) -> VlmChoice {
        VlmChoice {
            id,
            name: id.to_owned(),
            license: String::new(),
            terms_required,
            resident_gb: 1.0,
            download_gb: 1.0,
            installed: false,
            curated: false,
            fits: true,
            measured_secs_per_image: None,
        }
    }

    #[test]
    fn default_follows_the_engines_recommended_id() {
        let shown = [
            choice("qwen2_5_vl_7b", false),
            choice("gemma_3_4b", true),
            choice(SMALL_VLM_KIND, false),
        ];
        assert_eq!(
            engine_recommended_kind(&shown, Some(SMALL_VLM_KIND)),
            Some(SMALL_VLM_KIND)
        );
        assert_eq!(
            engine_recommended_kind(&shown, Some("qwen2_5_vl_7b")),
            Some("qwen2_5_vl_7b")
        );
        assert_eq!(engine_recommended_kind(&shown, None), None);
        assert_eq!(engine_recommended_kind(&shown, Some("not_offered")), None);
    }

    #[test]
    fn engine_recommendation_is_never_a_terms_gated_model() {
        let shown = [choice("gemma_3_4b", true), choice("qwen2_5_vl_7b", false)];
        assert_eq!(engine_recommended_kind(&shown, Some("gemma_3_4b")), None);
    }

    #[test]
    fn balanced_cpu_machine_uses_qwen() {
        assert_eq!(
            recommended_vlm_kind(15.5, 12.0, Some(PLENTY)),
            "qwen2_5_vl_7b"
        );
    }

    #[test]
    fn cpu_only_linux_reserves_mistral_for_very_large_memory_hosts() {
        assert_eq!(
            recommended_vlm_kind(30.9, 24.0, Some(PLENTY)),
            "qwen2_5_vl_7b"
        );
        assert_eq!(
            recommended_vlm_kind(48.0, 40.0, Some(PLENTY)),
            "mistral_small_3_2"
        );
    }

    #[test]
    fn a_typical_8_gb_pc_gets_the_2b_model_that_loads_now() {
        assert_eq!(recommended_vlm_kind(8.0, 4.6, Some(PLENTY)), SMALL_VLM_KIND);
        assert_eq!(
            recommended_vlm_kind(8.0, 3.7, Some(PLENTY)),
            SMALLEST_VLM_KIND,
            "45% of 8 GB is free: only the Q4_K_M loads"
        );
        assert_eq!(
            recommended_vlm_kind(8.0, 1.0, Some(PLENTY)),
            SMALLEST_VLM_KIND,
            "nothing loads now: the smallest that could ever run"
        );
        assert!(
            vlm_fits(SMALLEST_VLM_KIND, 8.0, 3.7, None)
                && !vlm_fits(SMALL_VLM_KIND, 8.0, 3.7, None)
        );
    }

    #[test]
    fn the_hundred_billion_model_leads_only_hosts_that_can_hold_it() {
        assert!(!vlm_fits(LARGE_VLM_KIND, 64.0, 0.0, None));
        assert!(vlm_fits(LARGE_VLM_KIND, 96.0, 0.0, None));
        assert_eq!(
            recommended_vlm_kind(64.0, 50.0, Some(PLENTY)),
            "mistral_small_3_2"
        );
        assert_eq!(
            recommended_vlm_kind(96.0, 60.0, Some(PLENTY)),
            "mistral_small_3_2"
        );
        assert_eq!(
            recommended_vlm_kind(96.0, 90.0, Some(PLENTY)),
            LARGE_VLM_KIND
        );
        assert_eq!(
            recommended_vlm_kind(128.0, 100.0, Some(PLENTY)),
            LARGE_VLM_KIND
        );
        assert_eq!(vlm_by_key(LARGE_VLM_KIND).license, "MIT");
    }

    #[test]
    fn status_pending_uses_full_completion_model() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (
                id INTEGER PRIMARY KEY,
                kind TEXT NOT NULL,
                path_text TEXT NOT NULL DEFAULT '',
                failed INTEGER NOT NULL DEFAULT 0,
                vlm_description TEXT,
                vlm_model TEXT,
                vlm_full_model TEXT
            );
            CREATE TABLE persons (
                name TEXT,
                first_name TEXT,
                last_name TEXT
            );
            INSERT INTO files VALUES
                (1, 'image', 'a.jpg', 0, NULL, 'model-a', 'model-a'),
                (2, 'image', 'b.jpg', 0, 'legacy', 'model-a', NULL),
                (3, 'image', 'c.jpg', 0, 'other', 'model-b', 'model-b'),
                (4, 'video', 'd.mp4', 0, 'done', 'model-a', 'model-a'),
                (5, 'image', 'e.jpg', 0, char(9,10,13,32), 'model-a', 'model-a');
            INSERT INTO persons VALUES (NULL, 'Ada', NULL);",
        )
        .unwrap();

        let counts = status_counts(&conn, "model-a");
        assert_eq!(counts.total_files, 5);
        assert_eq!(counts.pending, 4);
        assert_eq!(counts.named_people, 1);
    }

    #[test]
    fn person_tag_name_prefers_structured_fields_and_trims_legacy() {
        assert_eq!(
            person_tag_name(&["Dr".into(), "Ada".into(), "Lovelace".into()], " old "),
            "Dr Ada Lovelace"
        );
        assert_eq!(person_tag_name(&[], "  old name  "), "old name");
        assert_eq!(person_tag_name(&[], "   "), "");
    }

    #[test]
    fn non_terminal_engine_errors_keep_a_live_run() {
        assert!(!error_ends_deep_run("deep_analyze_already_running"));
        assert!(!error_ends_deep_run("vlm_server_payload_rejected"));
        assert!(error_ends_deep_run("deep_analyze_failed"));
        assert!(error_ends_deep_run("llama_cpp_missing"));
        for unrelated in [
            "prewarm_failed",
            "list_roots_failed",
            "folder_access_denied",
        ] {
            assert!(!error_ends_deep_run(unrelated));
        }
    }

    #[test]
    fn group_tag_rows_is_sorted_and_deduplicates_file_ids() {
        assert_eq!(
            group_tag_rows(vec![
                (9, " Ada Lovelace ".into()),
                (3, "Ada Lovelace".into()),
                (9, "Ada Lovelace".into()),
                (3, "".into()),
                (4, "Beach".into()),
            ]),
            vec![
                ("Ada Lovelace".into(), vec![3, 9]),
                ("Beach".into(), vec![4]),
            ]
        );
    }
}
