mod github;
mod model;
mod review;
mod search;
mod store;
mod ui;

use gtk::prelude::*;

const APP_NAME: &str = "local AI Agent";

fn main() -> gtk::glib::ExitCode {
    gtk::glib::set_application_name(APP_NAME);
    let app = gtk::Application::builder()
        .application_id("io.github.AldenGerald.Lumina")
        .build();
    app.connect_activate(ui::activate);
    app.run()
}
