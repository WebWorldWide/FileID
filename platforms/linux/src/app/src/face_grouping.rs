// Face grouping is opt-in: the card that offers it, installs it after the note is confirmed, and removes it with the
// face data it made. The People tab and Settings both show this card.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;

use adw::prelude::*;
use fileid_engine::ipc::{CatalogRequestPayload, CommandPayload};
use fileid_engine::models::face_grouping as engine;
use gtk::glib;

use crate::engine_client::{EngineClient, EngineState};

pub(crate) const MODEL_KIND: &str = "face_grouping";
const INSTALL_KINDS: [&str; 2] = engine::INSTALL_KINDS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    Offer,
    Installing,
    Ready,
    Choose,
}

pub(crate) fn card_for(installed: bool, accepted: bool, installing: bool) -> Card {
    match (installed, accepted, installing) {
        (_, _, true) if !installed => Card::Installing,
        (true, false, _) => Card::Choose,
        (true, true, _) => Card::Ready,
        (false, _, _) => Card::Offer,
    }
}

pub(crate) fn groups_hidden(card: Card) -> bool {
    matches!(card, Card::Offer | Card::Installing)
}

pub(crate) fn note() -> &'static str {
    engine::TERMS_TEXT
}

pub(crate) const REMOVE_WARNING: &str = "This deletes the face models and every face vector, person and name FileID made from your photos. Your photos and other tags are not touched. You can turn face grouping on again later.";

pub(crate) fn size_label() -> String {
    format!(
        "about {}",
        fileid_engine::util::display::file_size(engine::download_bytes())
    )
}

fn state_root() -> Option<std::path::PathBuf> {
    fileid_engine::paths::root().ok()
}

fn accepted() -> bool {
    state_root().is_some_and(|root| engine::accepted(&root))
}

pub(crate) struct FaceCard {
    pub root: gtk::Box,
    engine: std::rc::Weak<RefCell<EngineClient>>,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    install: gtk::Button,
    cancel: gtk::Button,
    keep: gtk::Button,
    remove: gtk::Button,
    state: Cell<Card>,
    installing: Cell<bool>,
    removing: RefCell<Option<String>>,
    revision: Cell<u64>,
    on_change: Rc<dyn Fn(Card)>,
}

impl FaceCard {
    pub(crate) fn new(engine: &Rc<RefCell<EngineClient>>, on_change: Rc<dyn Fn(Card)>) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .css_classes(["fileid-glass"])
            .build();
        root.append(
            &gtk::Label::builder()
                .label("Face grouping")
                .xalign(0.0)
                .css_classes(["heading"])
                .build(),
        );
        root.append(
            &gtk::Label::builder()
                .label("Groups photos by who is in them, on this computer.")
                .xalign(0.0)
                .wrap(true)
                .build(),
        );
        root.append(
            &gtk::Label::builder()
                .label(note())
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
        );
        root.append(
            &gtk::Label::builder()
                .label(format!(
                    "Downloads {} from huggingface.co when you confirm.",
                    size_label()
                ))
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
        );
        let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
        root.append(&status);
        let progress = gtk::ProgressBar::new();
        progress.set_visible(false);
        root.append(&progress);
        let actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        let install = gtk::Button::builder()
            .label("Download and agree")
            .css_classes(["suggested-action"])
            .build();
        let cancel = gtk::Button::with_label("Cancel");
        let keep = gtk::Button::builder()
            .label("Keep")
            .css_classes(["suggested-action"])
            .build();
        let remove = gtk::Button::builder()
            .label("Remove face grouping")
            .css_classes(["destructive-action"])
            .build();
        for button in [&install, &cancel, &keep, &remove] {
            actions.append(button);
        }
        root.append(&actions);
        let card = Rc::new(Self {
            root,
            engine: Rc::downgrade(engine),
            status,
            progress,
            install: install.clone(),
            cancel: cancel.clone(),
            keep: keep.clone(),
            remove: remove.clone(),
            state: Cell::new(Card::Offer),
            installing: Cell::new(false),
            removing: RefCell::new(None),
            revision: Cell::new(0),
            on_change,
        });
        card.render(Card::Offer);
        let weak = Rc::downgrade(&card);
        install.connect_clicked(move |button| {
            if let Some(card) = weak.upgrade() {
                card.start_install(button);
            }
        });
        let weak = Rc::downgrade(&card);
        cancel.connect_clicked(move |_| {
            if let Some(card) = weak.upgrade() {
                card.cancel_install();
            }
        });
        let weak = Rc::downgrade(&card);
        keep.connect_clicked(move |_| {
            if let Some(card) = weak.upgrade() {
                card.keep();
            }
        });
        let weak = Rc::downgrade(&card);
        remove.connect_clicked(move |button| {
            if let Some(card) = weak.upgrade() {
                card.confirm_remove(button);
            }
        });
        card.subscribe(engine);
        card.refresh();
        card
    }

    fn render(&self, card: Card) {
        self.state.set(card);
        let installing = card == Card::Installing;
        self.install.set_visible(card == Card::Offer);
        self.cancel.set_visible(installing);
        self.keep.set_visible(card == Card::Choose);
        self.remove
            .set_visible(matches!(card, Card::Ready | Card::Choose));
        self.remove.set_label(if card == Card::Choose {
            "Remove face data"
        } else {
            "Remove face grouping"
        });
        self.progress.set_visible(installing);
        if !installing {
            self.status.set_label(match card {
                Card::Offer => "Not installed",
                Card::Ready => "On. Faces are grouped on this computer.",
                Card::Choose => "Face grouping is already on from an earlier version. Keep it, or remove the face data.",
                Card::Installing => "",
            });
        }
        if let Some(message) = self.removing.borrow().as_deref() {
            self.status.set_label(message);
        }
        (self.on_change)(card);
    }

    pub(crate) fn refresh(self: &Rc<Self>) {
        let revision = self.revision.get().wrapping_add(1);
        self.revision.set(revision);
        let (tx, rx) = crate::channel::bounded(1);
        thread::spawn(move || {
            let _ = tx.send_blocking(engine::installed());
        });
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let Ok(installed) = rx.recv().await else {
                return;
            };
            let Some(card) = weak.upgrade() else { return };
            if card.revision.get() != revision {
                return;
            }
            if installed {
                card.installing.set(false);
            }
            card.render(card_for(installed, accepted(), card.installing.get()));
        });
    }

    fn start_install(self: &Rc<Self>, button: &gtk::Button) {
        if !crate::model_license::ensure_or_prompt(button, MODEL_KIND) {
            return;
        }
        let Some(engine) = self.engine.upgrade() else {
            return;
        };
        let mut sent = Ok(());
        for kind in INSTALL_KINDS {
            sent = sent.and_then(|()| engine.borrow_mut().prewarm_model(kind));
        }
        match sent {
            Ok(()) => {
                self.installing.set(true);
                self.removing.replace(None);
                self.status
                    .set_label("Queued. Waiting for FileID to get ready…");
                self.progress.set_fraction(0.0);
                self.render(Card::Installing);
            }
            Err(error) => {
                self.status
                    .set_label("FileID is still getting ready. Try again in a moment.");
                self.status
                    .set_tooltip_text(Some(&format!("Could not start download: {error}")));
            }
        }
    }

    fn cancel_install(&self) {
        if let Some(engine) = self.engine.upgrade() {
            for kind in INSTALL_KINDS {
                let _ = engine.borrow_mut().cancel_prewarm(kind);
            }
        }
    }

    fn keep(self: &Rc<Self>) {
        match state_root().map(|root| engine::accept(&root)) {
            Some(Ok(())) => self.refresh(),
            _ => self.status.set_label("FileID couldn't save your choice. Check the app data folder permissions and try again."),
        }
    }

    fn confirm_remove(self: &Rc<Self>, button: &gtk::Button) {
        let dialog = adw::AlertDialog::new(Some("Remove face grouping?"), Some(REMOVE_WARNING));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("remove", "Remove");
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if response == "remove"
                && let Some(card) = weak.upgrade()
            {
                card.send_remove();
            }
        });
        dialog.present(Some(button));
    }

    pub(crate) fn send_remove(self: &Rc<Self>) {
        let Some(engine) = self.engine.upgrade() else {
            return;
        };
        let request = crate::tabs::workbench_state::catalog_request(engine::REMOVE_ACTION);
        let id = request.request_id.clone();
        let sent = engine
            .borrow_mut()
            .send(CommandPayload::CatalogRequest(Box::new(
                CatalogRequestPayload { request },
            )));
        match sent {
            Ok(()) => {
                self.removing.replace(Some(id));
                self.status.set_label("Removing face grouping…");
            }
            Err(_) => self
                .status
                .set_label("FileID is still getting ready. Try again in a moment."),
        }
    }

    fn subscribe(self: &Rc<Self>, engine: &Rc<RefCell<EngineClient>>) {
        let rx = engine.borrow_mut().subscribe();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(event) = rx.recv().await {
                let Some(card) = weak.upgrade() else { return };
                match &*event {
                    EngineState::ModelDownloadProgress(progress)
                        if INSTALL_KINDS.contains(&progress.model_kind.as_str()) =>
                    {
                        if progress.model_kind == "arcface" && card.installing.get() {
                            if progress.fraction >= 1.0 {
                                card.refresh();
                            } else {
                                card.progress
                                    .set_fraction(progress.fraction.clamp(0.0, 0.999));
                                card.status.set_label(&progress.message);
                            }
                        }
                    }
                    EngineState::Error {
                        kind,
                        message,
                        model_kind: Some(model),
                    } if INSTALL_KINDS.contains(&model.as_str()) && card.installing.get() => {
                        card.installing.set(false);
                        card.status
                            .set_label(&crate::engine_errors::sentence(kind, message));
                        card.render(card_for(false, accepted(), false));
                    }
                    EngineState::CatalogResponse(reply)
                        if card.removing.borrow().as_deref() == Some(reply.request_id.as_str()) =>
                    {
                        card.removing.replace(None);
                        if reply.status != "ok" {
                            card.status.set_label(
                                reply
                                    .message
                                    .as_deref()
                                    .unwrap_or("Face grouping wasn't removed."),
                            );
                        }
                        card.refresh();
                    }
                    _ => {}
                }
            }
        });
    }
}

/// Asks, once, about face models an earlier version installed: keep them, or remove them with the face data.
pub(crate) fn ask_existing_users(
    window: &adw::ApplicationWindow,
    engine: &Rc<RefCell<EngineClient>>,
) {
    let weak_window = window.downgrade();
    let engine = engine.clone();
    let (tx, rx) = crate::channel::bounded(1);
    thread::spawn(move || {
        let _ = tx.send_blocking(engine::installed() && !accepted());
    });
    glib::MainContext::default().spawn_local(async move {
        if !rx.recv().await.unwrap_or(false) {
            return;
        }
        let Some(window) = weak_window.upgrade() else {
            return;
        };
        let dialog = adw::AlertDialog::new(
            Some("Face grouping"),
            Some(&format!(
                "{}\n\nYour faces and people are still here. Keep them, or remove them now.",
                note()
            )),
        );
        dialog.add_response("remove", "Remove face data");
        dialog.add_response("keep", "Keep");
        dialog.set_response_appearance("keep", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("keep"));
        dialog.set_close_response("keep");
        dialog.connect_response(None, move |_, response| match response {
            "remove" => {
                let request = crate::tabs::workbench_state::catalog_request(engine::REMOVE_ACTION);
                let _ = engine
                    .borrow_mut()
                    .send(CommandPayload::CatalogRequest(Box::new(
                        CatalogRequestPayload { request },
                    )));
            }
            _ => {
                if let Some(root) = state_root() {
                    let _ = engine::accept(&root);
                }
            }
        });
        dialog.present(Some(&window));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_follows_install_and_acceptance() {
        assert_eq!(card_for(false, false, false), Card::Offer);
        assert_eq!(
            card_for(false, true, false),
            Card::Offer,
            "removed models offer the card again"
        );
        assert_eq!(card_for(false, false, true), Card::Installing);
        assert_eq!(card_for(true, true, false), Card::Ready);
        assert_eq!(
            card_for(true, false, false),
            Card::Choose,
            "an install made before the opt-in asks Keep or Remove once"
        );
        assert_eq!(
            card_for(true, true, true),
            Card::Ready,
            "a finished install is ready even if the flag is stale"
        );
    }

    #[test]
    fn people_shows_the_card_instead_of_groups_until_it_is_installed() {
        assert!(groups_hidden(Card::Offer) && groups_hidden(Card::Installing));
        assert!(
            !groups_hidden(Card::Ready) && !groups_hidden(Card::Choose),
            "existing groups stay visible while the choice is pending"
        );
    }

    #[test]
    fn the_note_is_the_engines_and_says_what_the_owner_decided() {
        assert_eq!(note(), engine::TERMS_TEXT);
        assert!(note().contains("public research datasets"));
        assert!(note().contains("only on this device"));
        assert!(note().contains("remove face grouping at any time"));
        assert!(REMOVE_WARNING.contains("Your photos"));
    }

    fn visible_buttons(card: &FaceCard) -> Vec<String> {
        [&card.install, &card.cancel, &card.keep, &card.remove]
            .into_iter()
            .filter(|button| button.is_visible())
            .filter_map(|button| button.label().map(|label| label.to_string()))
            .collect()
    }

    #[test]
    #[ignore = "requires a display; run alone with XDG_DATA_HOME pointing at scratch"]
    fn each_state_shows_its_own_controls() {
        if !crate::display_test::init() {
            return;
        }
        let engine = Rc::new(RefCell::new(EngineClient::new()));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let card = FaceCard::new(&engine, Rc::new(move |state| log.borrow_mut().push(state)));
        card.render(Card::Offer);
        assert_eq!(visible_buttons(&card), ["Download and agree"]);
        card.render(Card::Installing);
        assert_eq!(visible_buttons(&card), ["Cancel"]);
        assert!(card.progress.is_visible());
        card.render(Card::Ready);
        assert_eq!(visible_buttons(&card), ["Remove face grouping"]);
        card.render(Card::Choose);
        assert_eq!(visible_buttons(&card), ["Keep", "Remove face data"]);
        assert!(seen.borrow().contains(&Card::Choose));
    }
}
