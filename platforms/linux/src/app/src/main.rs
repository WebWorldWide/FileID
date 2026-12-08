#![allow(clippy::type_complexity)]

mod app_settings;
mod changes;
mod channel;
#[cfg(test)]
mod display_test;
mod engine_client;
mod engine_errors;
mod event_queue;
mod face_grouping;
mod fonts;
mod job_replay;
mod lavalamp;
mod model_license;
mod motion;
mod read_only_gate;
mod shell;
mod spring;
mod tabs;
mod theme;
mod thumb_cache;
mod v3;
mod welcome;
mod window;

use adw::prelude::*;
use fileid_engine::logging;
use gtk::glib;

const APP_ID: &str = "io.github.fileid.FileID";

fn main() -> glib::ExitCode {
    window::note_launch();

    // Local-only structured logging.
    let filter = logging::log_filter(std::env::var("RUST_LOG").ok().as_deref());
    logging::install(logging::Logger::new(filter).text(
        logging::Stdout,
        fileid_log::level_filters::LevelFilter::TRACE,
        false,
    ))
    .expect("installing the logger");
    fonts::register();

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gtk::gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    app.connect_startup(|_| {
        theme::install();
        // Wayland matches the app_id to the installed .desktop icon; X11/KDE need this.
        gtk::Window::set_default_icon_name(APP_ID);
    });

    app.connect_activate(window::on_activate);
    app.connect_open(|app, files, _| window::on_open(app, files));

    app.run()
}
