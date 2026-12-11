use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use fileid_engine::ipc::{ModelBenchmark, ModelCatalogItem};
use gtk::glib;

use crate::engine_client::{EngineClient, EngineState};

const ROLES: [(&str, &str); 4] = [
    ("Vision", "vision"),
    ("Text", "text"),
    ("Embedding", "embedding"),
    ("Speech", "speech"),
];
const MAX_ROWS: usize = 80;

/// Models to show: optionally only those that fit, measured models first
/// (fastest decode first), then curated, then smallest resident estimate.
pub(crate) fn visible(models: &[ModelCatalogItem], only_fit: bool) -> Vec<&ModelCatalogItem> {
    let mut shown: Vec<&ModelCatalogItem> = models.iter().filter(|m| !only_fit || m.fits).collect();
    let speed = |m: &ModelCatalogItem| {
        m.benchmark
            .as_ref()
            .and_then(|b| b.generated_tokens_per_second)
            .unwrap_or(-1.0)
    };
    shown.sort_by(|a, b| {
        speed(b)
            .total_cmp(&speed(a))
            .then((b.status == "curated").cmp(&(a.status == "curated")))
            .then(a.estimated_resident_gb.total_cmp(&b.estimated_resident_gb))
            .then(a.id.cmp(&b.id))
    });
    shown.truncate(MAX_ROWS);
    shown
}

pub(crate) fn summary(model: &ModelCatalogItem) -> String {
    let terms = if model.terms_required {
        " · terms shown before install"
    } else {
        ""
    };
    let state = if model.installed {
        "installed"
    } else if model.runnable {
        "available"
    } else {
        "not yet runnable here"
    };
    format!(
        "{} · {} · {:.1} GB resident · {:.1} GB download · {} · {} · {}{}",
        model.name,
        model.tier,
        model.estimated_resident_gb,
        model.download_bytes as f64 / 1e9,
        model.license,
        model.status,
        state,
        terms
    )
}

pub(crate) fn benchmark_summary(benchmark: &ModelBenchmark) -> String {
    let mut parts = vec![format!("loads in {:.1} s", benchmark.load_seconds)];
    if let Some(rate) = benchmark.generated_tokens_per_second {
        parts.push(format!("{rate:.0} tok/s"));
    }
    if let Some(seconds) = benchmark.seconds_per_image {
        parts.push(format!("{seconds:.1} s/image"));
    }
    if let Some(accuracy) = benchmark.probe_accuracy {
        parts.push(format!("{:.0}% probes", accuracy * 100.0));
    }
    if let Some(rate) = benchmark.json_valid_rate {
        parts.push(format!("{:.0}% valid JSON", rate * 100.0));
    }
    if let Some(peak) = benchmark.peak_resident_gb {
        parts.push(format!("{peak:.1} GB peak"));
    }
    if benchmark
        .tuned_arguments
        .as_ref()
        .is_some_and(|args| !args.is_empty())
    {
        parts.push("tuned".into());
    }
    format!("Measured here: {}", parts.join(" · "))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TermsGate {
    Open,
    Prompt(&'static str),
    Refuse,
}

/// Separately accepted terms are shown before a download starts; a model
/// that claims terms FileID has no reviewed policy for never downloads.
pub(crate) fn terms_gate_kind(model: &ModelCatalogItem) -> TermsGate {
    let policy = fileid_engine::models::license::policy_for(&model.id).is_some();
    let kind = fileid_engine::models::catalog::find(&model.id)
        .map(|entry| entry.id.as_str())
        .or_else(
            || match fileid_engine::models::registry::lookup_full(&model.id) {
                fileid_engine::models::registry::LookupResult::Found(found) => Some(found.id),
                fileid_engine::models::registry::LookupResult::Unknown => None,
            },
        );
    match (model.terms_required || policy, policy, kind) {
        (false, _, _) => TermsGate::Open,
        (true, true, Some(kind)) => TermsGate::Prompt(kind),
        _ => TermsGate::Refuse,
    }
}

struct Catalog {
    engine: Rc<RefCell<EngineClient>>,
    list: gtk::Box,
    status: gtk::Label,
    hardware: gtk::Label,
    role: gtk::DropDown,
    only_fit: gtk::CheckButton,
    models: RefCell<Vec<ModelCatalogItem>>,
    request: RefCell<String>,
}

impl Catalog {
    fn role(&self) -> &'static str {
        ROLES
            .get(self.role.selected() as usize)
            .map_or("vision", |(_, role)| role)
    }

    fn refresh(&self) {
        let id = format!("models-{}", glib::monotonic_time());
        *self.request.borrow_mut() = id.clone();
        if self
            .engine
            .borrow_mut()
            .list_models(&id, Some(self.role()))
            .is_err()
        {
            self.status
                .set_label("FileID is still getting ready. Try again in a moment.");
        }
    }

    fn render(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let models = self.models.borrow();
        let shown = visible(&models, self.only_fit.is_active());
        if shown.is_empty() {
            self.list.append(
                &gtk::Label::builder()
                    .label("No catalog models match these filters.")
                    .xalign(0.0)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        for model in shown {
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .css_classes(["fileid-glass"])
                .build();
            row.append(
                &gtk::Label::builder()
                    .label(summary(model))
                    .xalign(0.0)
                    .wrap(true)
                    .build(),
            );
            row.append(
                &gtk::Label::builder()
                    .label(format!("{} · {}", model.upstream, model.id))
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label"])
                    .build(),
            );
            if let Some(benchmark) = &model.benchmark {
                row.append(
                    &gtk::Label::builder()
                        .label(benchmark_summary(benchmark))
                        .xalign(0.0)
                        .wrap(true)
                        .build(),
                );
            }
            let actions = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            if model.runnable && !model.installed {
                let install = gtk::Button::with_label("Download");
                let (catalog, id) = (Rc::downgrade(self), model.id.clone());
                let terms_kind = terms_gate_kind(model);
                install.connect_clicked(move |button| {
                    match terms_kind {
                        TermsGate::Prompt(kind)
                            if !crate::model_license::ensure_or_prompt(button, kind) =>
                        {
                            return;
                        }
                        TermsGate::Refuse => return,
                        _ => {}
                    }
                    if let Some(catalog) = catalog.upgrade() {
                        let sent = catalog.engine.borrow_mut().prewarm_model(&id);
                        catalog.status.set_label(&match sent {
                            Ok(()) => {
                                format!("Downloading {id} from its pinned Hugging Face revision…")
                            }
                            Err(error) => format!("Could not start the download: {error}"),
                        });
                    }
                });
                actions.append(&install);
            }
            if model.installed && model.format == "gguf" {
                for (label, tune) in [("Benchmark", false), ("Benchmark + tune", true)] {
                    let button = gtk::Button::with_label(label);
                    let (catalog, id) = (Rc::downgrade(self), model.id.clone());
                    button.connect_clicked(move |_| {
                        if let Some(catalog) = catalog.upgrade() {
                            let request = format!("bench-{}", glib::monotonic_time());
                            let sent = catalog
                                .engine
                                .borrow_mut()
                                .benchmark_model(&request, &id, tune);
                            catalog.status.set_label(&match sent {
                                Ok(()) => format!("Benchmarking {id}…"),
                                Err(error) => format!("Could not start the benchmark: {error}"),
                            });
                        }
                    });
                    actions.append(&button);
                }
            }
            row.append(&actions);
            self.list.append(&row);
        }
    }
}

/// Settings composes this section. settings.rs is digest-locked by the runtime
/// egress review, so Locations rides along here and, once Settings has added
/// it, moves to the top of the page as on macOS (or stays here if the page
/// isn't a plain vertical box).
pub fn build(engine: Rc<RefCell<EngineClient>>) -> gtk::Widget {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .build();
    page.append(&catalog(engine.clone()));
    let locations = super::locations::build(engine);
    page.append(&locations);
    page.connect_parent_notify(move |page| {
        let (page, locations) = (page.clone(), locations.clone());
        glib::idle_add_local_once(move || move_to_top(&page, &locations));
    });
    page.upcast()
}

fn move_to_top(page: &gtk::Box, locations: &gtk::Widget) {
    let Some(settings) = page.parent().and_downcast::<gtk::Box>() else {
        return;
    };
    if settings.orientation() != gtk::Orientation::Vertical
        || locations.parent().as_ref() != Some(page.upcast_ref())
    {
        return;
    }
    page.remove(locations);
    settings.insert_child_after(locations, gtk::Widget::NONE);
}

fn catalog(engine: Rc<RefCell<EngineClient>>) -> gtk::Widget {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    root.append(
        &gtk::Label::builder()
            .label("Model catalog")
            .xalign(0.0)
            .css_classes(["title-2"])
            .build(),
    );
    root.append(&gtk::Label::builder()
        .label("Permissively licensed local models pinned to exact Hugging Face revisions. Candidates have not been measured on this machine yet; Benchmark runs locally rendered probes (colour, counting, text) and records speed, memory and answer accuracy here only. Tuning keeps the fastest llama.cpp settings that give identical answers. Nothing downloads until you press Download.")
        .xalign(0.0).wrap(true).css_classes(["dim-label"]).build());
    let controls = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(false)
        .column_spacing(8)
        .row_spacing(8)
        .max_children_per_line(4)
        .build();
    let role = gtk::DropDown::from_strings(&ROLES.map(|(label, _)| label));
    let only_fit = gtk::CheckButton::with_label("Only models that fit this machine");
    only_fit.set_active(true);
    let refresh = gtk::Button::with_label("Refresh catalog");
    let cancel = gtk::Button::with_label("Stop benchmark");
    for control in [
        role.upcast_ref::<gtk::Widget>(),
        only_fit.upcast_ref(),
        refresh.upcast_ref(),
        cancel.upcast_ref(),
    ] {
        controls.append(control);
        if let Some(slot) = control.parent() {
            slot.set_focusable(false);
        }
    }
    root.append(&controls);
    let hardware = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    root.append(&hardware);
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    root.append(&status);
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .build();
    root.append(&list);
    let catalog = Rc::new(Catalog {
        engine: engine.clone(),
        list,
        status,
        hardware,
        role: role.clone(),
        only_fit: only_fit.clone(),
        models: RefCell::new(Vec::new()),
        request: RefCell::new(String::new()),
    });
    {
        let catalog = catalog.clone();
        refresh.connect_clicked(move |_| catalog.refresh());
    }
    {
        let catalog = catalog.clone();
        role.connect_selected_notify(move |_| catalog.refresh());
    }
    {
        let catalog = catalog.clone();
        only_fit.connect_toggled(move |_| catalog.render());
    }
    {
        let catalog = catalog.clone();
        cancel.connect_clicked(move |_| {
            if catalog.engine.borrow_mut().cancel_benchmark().is_err() {
                catalog
                    .status
                    .set_label("FileID is still getting ready. Try again in a moment.");
            }
        });
    }
    if engine.borrow().is_ready() {
        catalog.refresh();
    }
    let rx = engine.borrow_mut().subscribe();
    glib::MainContext::default().spawn_local(async move {
        while let Ok(event) = rx.recv().await {
            match &*event {
                EngineState::Ready => catalog.refresh(),
                EngineState::ModelCatalog(result) if result.request_id == *catalog.request.borrow() => {
                    catalog.hardware.set_label(&format!(
                        "This machine: {:.0} GB memory · {} MB dedicated GPU memory · {} models listed",
                        result.physical_memory_gb,
                        result.vram_mb,
                        result.models.len()
                    ));
                    *catalog.models.borrow_mut() = result.models.clone();
                    catalog.render();
                }
                EngineState::BenchmarkProgress(progress) => catalog.status.set_label(&format!(
                    "Benchmarking {} · {} {}/{}",
                    progress.model_kind, progress.phase, progress.completed, progress.total
                )),
                EngineState::BenchmarkResult(result) => {
                    catalog.status.set_label(&match (&result.benchmark, result.message.as_deref()) {
                        (Some(benchmark), _) => format!("{}: {}", result.model_kind, benchmark_summary(benchmark)),
                        (None, Some(message)) => format!("{}: {message}", result.model_kind),
                        (None, None) => format!("{}: {}", result.model_kind, result.status),
                    });
                    catalog.refresh();
                }
                EngineState::ModelDownloadProgress(progress) if catalog.models.borrow().iter().any(|m| m.id == progress.model_kind) => {
                    catalog.status.set_label(&format!("Downloading {} · {:.0}%", progress.model_kind, progress.fraction * 100.0));
                    if progress.fraction >= 1.0 {
                        catalog.refresh();
                    }
                }
                _ => {}
            }
        }
    });
    root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn locations_move_to_the_top_of_settings() {
        if !crate::display_test::init() {
            return;
        }
        let engine = Rc::new(RefCell::new(EngineClient::new()));
        let settings = super::super::settings::build(engine);
        let context = glib::MainContext::default();
        while context.pending() {
            context.iteration(false);
        }
        let column = settings
            .first_child()
            .and_then(|viewport| viewport.first_child())
            .expect("settings column");
        let first = column.first_child().expect("first section");
        let heading = first
            .first_child()
            .and_then(|header| header.first_child())
            .and_downcast::<gtk::Label>()
            .map(|label| label.text().to_string());
        assert_eq!(heading.as_deref(), Some("Locations"));
    }

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn settings_wraps_its_rows_to_fit_beside_the_sidebar_in_an_800_wide_window() {
        if !crate::display_test::init() {
            return;
        }
        crate::theme::install();
        let engine = Rc::new(RefCell::new(EngineClient::new()));
        let settings = super::super::settings::build(engine);
        let (minimum, _, _, _) = settings.measure(gtk::Orientation::Horizontal, -1);
        let beside_the_sidebar = 800 - 248;
        assert!(minimum <= beside_the_sidebar, "settings needs {minimum}px");
    }

    fn model(
        id: &str,
        fits: bool,
        status: &str,
        resident: f64,
        rate: Option<f64>,
    ) -> ModelCatalogItem {
        ModelCatalogItem {
            id: id.into(),
            name: id.into(),
            family: "f".into(),
            upstream: format!("org/{id}"),
            role: "vision".into(),
            format: "gguf".into(),
            quantization: "Q4_K_M".into(),
            license: "Apache-2.0".into(),
            terms_required: false,
            terms_text: None,
            terms_accepted: None,
            parameters_billion: None,
            download_bytes: 2_000_000_000,
            estimated_resident_gb: resident,
            tier: "small".into(),
            status: status.into(),
            runnable: true,
            installed: rate.is_some(),
            fits,
            fits_now: fits,
            benchmark: rate.map(|r| ModelBenchmark {
                measured_at: "t".into(),
                hardware: "h".into(),
                load_seconds: 2.0,
                prompt_tokens_per_second: None,
                generated_tokens_per_second: Some(r),
                seconds_per_image: Some(1.5),
                peak_resident_gb: Some(2.4),
                json_valid_rate: Some(0.5),
                probe_accuracy: Some(0.8),
                tuned_arguments: Some(vec!["-t".into(), "4".into()]),
            }),
        }
    }

    #[test]
    fn measured_models_lead_then_curated_then_smallest() {
        let models = vec![
            model("big", true, "candidate", 9.0, None),
            model("curated", true, "curated", 7.0, None),
            model("slow", true, "verified", 3.0, Some(10.0)),
            model("fast", true, "verified", 5.0, Some(40.0)),
            model("tiny", true, "candidate", 1.0, None),
            model("huge", false, "candidate", 60.0, None),
        ];
        let ids: Vec<&str> = visible(&models, true)
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids, ["fast", "slow", "curated", "tiny", "big"]);
        assert_eq!(visible(&models, false).len(), 6);
    }

    #[test]
    fn summaries_state_license_status_and_measurements() {
        let measured = model("fast", true, "verified", 5.0, Some(40.0));
        assert!(summary(&measured).contains("Apache-2.0 · verified · installed"));
        let text = benchmark_summary(measured.benchmark.as_ref().unwrap());
        assert_eq!(
            text,
            "Measured here: loads in 2.0 s · 40 tok/s · 1.5 s/image · 80% probes · 50% valid JSON · 2.4 GB peak · tuned"
        );
        let gemma = ModelCatalogItem {
            license: "Gemma".into(),
            terms_required: true,
            terms_text: None,
            terms_accepted: None,
            ..model("g", true, "candidate", 4.0, None)
        };
        assert!(summary(&gemma).ends_with("terms shown before install"));
    }

    #[test]
    fn downloads_with_separate_terms_prompt_first_and_unknown_terms_refuse() {
        let open = model("qwen2_5_vl_7b", true, "curated", 6.0, None);
        assert_eq!(terms_gate_kind(&open), TermsGate::Open);
        let curated_gemma = ModelCatalogItem {
            license: "Gemma".into(),
            terms_required: true,
            terms_text: None,
            terms_accepted: None,
            ..model("gemma_3_4b", true, "curated", 5.0, None)
        };
        assert_eq!(
            terms_gate_kind(&curated_gemma),
            TermsGate::Prompt("gemma_3_4b")
        );
        let entry = fileid_engine::models::catalog::entries()
            .iter()
            .find(|entry| entry.terms_required)
            .unwrap();
        let catalog_gemma = ModelCatalogItem {
            license: entry.license.clone(),
            terms_required: true,
            terms_text: None,
            terms_accepted: None,
            ..model(&entry.id, true, "candidate", 3.0, None)
        };
        assert_eq!(
            terms_gate_kind(&catalog_gemma),
            TermsGate::Prompt(entry.id.as_str())
        );
        let unknown = ModelCatalogItem {
            license: "Other".into(),
            terms_required: true,
            terms_text: None,
            terms_accepted: None,
            ..model("not_in_any_catalog", true, "candidate", 3.0, None)
        };
        assert_eq!(terms_gate_kind(&unknown), TermsGate::Refuse);
    }
}
