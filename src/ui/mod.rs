//! GTK application and shared UI state.

mod chat;
mod markdown;
mod reviews;
mod settings;

use std::{
    cell::{Cell, RefCell},
    future::Future,
    path::PathBuf,
    rc::Rc,
};

use anyhow::{Context, Result};
use gtk::{glib, prelude::*};
use tokio::runtime::Runtime;

use crate::{
    APP_NAME,
    model::Model,
    search::Search,
    store::{Data, Store},
};

pub struct App {
    runtime: Runtime,
    data: RefCell<Data>,
    store: Store,
    model_busy: Cell<bool>,
    window: gtk::ApplicationWindow,
    status: gtk::Label,
}

pub fn activate(application: &gtk::Application) {
    if let Some(window) = application.active_window() {
        window.present();
        return;
    }

    match build(application) {
        Ok(window) => window.present(),
        Err(error) => {
            let window = gtk::ApplicationWindow::builder()
                .application(application)
                .title(APP_NAME)
                .default_width(520)
                .build();
            let message = label(
                &format!("{APP_NAME} could not start\n\n{error:#}"),
                "notice",
            );
            message.set_margin_bottom(24);
            message.set_margin_top(24);
            message.set_margin_start(24);
            message.set_margin_end(24);
            window.set_child(Some(&message));
            window.present();
        }
    }
}

fn build(application: &gtk::Application) -> Result<gtk::ApplicationWindow> {
    let (store, data) = Store::open()?;
    let runtime = Runtime::new().context("Could not start background workers")?;
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .title(APP_NAME)
        .default_width(1160)
        .default_height(800)
        .build();
    window.set_size_request(730, 560);
    window.add_css_class("workspace");
    let css = gtk::CssProvider::new();
    css.load_from_data(include_str!("style.css"));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 22);
    header.add_css_class("masthead");
    let brand = label(APP_NAME, "wordmark");
    let nav = gtk::StackSwitcher::new();
    nav.add_css_class("navigation");
    header.append(&brand);
    header.append(&nav);
    root.append(&header);

    let stack = gtk::Stack::builder().vexpand(true).build();
    nav.set_stack(Some(&stack));
    let status = label("Ready", "status");
    let app = Rc::new(App {
        runtime,
        store,
        data: RefCell::new(data),
        model_busy: Cell::new(false),
        window: window.clone(),
        status,
    });
    let (chat_page, discuss) = chat::page(&app);
    stack.add_titled(&chat_page, Some("chat"), "Chat");
    let show_chat = stack.downgrade();
    let review_page = reviews::page(&app, move |draft| {
        if discuss(draft)
            && let Some(stack) = show_chat.upgrade()
        {
            stack.set_visible_child_name("chat");
        }
    });
    stack.add_titled(&review_page, Some("review"), "Review");
    stack.add_titled(&settings::page(&app), Some("settings"), "Settings");
    root.append(&stack);
    root.append(&app.status);
    window.set_child(Some(&root));
    Ok(window)
}

impl App {
    fn message(&self, text: &str) {
        self.status.remove_css_class("error");
        self.status.set_text(text);
    }

    fn error(&self, error: &anyhow::Error) {
        self.status.add_css_class("error");
        self.status.set_text(&format!("{error:#}"));
    }

    fn save(&self, change: impl FnOnce(&mut Data)) -> Result<()> {
        let mut next = self.data.borrow().clone();
        change(&mut next);
        self.store.save(&next).context("Could not save app data")?;
        self.data.replace(next);
        Ok(())
    }

    fn model(&self) -> Result<Model> {
        let data = self.data.borrow();
        let s = &data.settings;
        Model::new(&s.endpoint, s.model.clone(), s.context, s.output)
    }

    fn search(&self) -> Result<Search> {
        Search::new(&self.data.borrow().settings.search_endpoint)
    }

    fn claim_model(&self) -> bool {
        if self.model_busy.replace(true) {
            self.message("A local generation is already running. Finish or stop it first.");
            false
        } else {
            true
        }
    }

    fn spawn<T, F>(&self, work: F, done: impl FnOnce(Result<T>) + 'static)
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let task = self.runtime.spawn(work);
        glib::spawn_future_local(async move {
            done(
                task.await
                    .context("Background operation failed")
                    .and_then(|result| result),
            );
        });
    }
}

fn label(text: &str, class: &str) -> gtk::Label {
    let widget = gtk::Label::new(Some(text));
    widget.set_xalign(0.0);
    widget.set_wrap(!matches!(class, "eyebrow" | "wordmark"));
    widget.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    widget.add_css_class(class);
    widget
}

fn button(text: &str, class: &str) -> gtk::Button {
    let widget = gtk::Button::with_label(text);
    widget.add_css_class(class);
    widget
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn scroll(widget: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(widget)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build()
}

fn entry(placeholder: &str) -> gtk::Entry {
    gtk::Entry::builder()
        .placeholder_text(placeholder)
        .hexpand(true)
        .build()
}

fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

fn choose(
    app: &App,
    title: &str,
    action: gtk::FileChooserAction,
    done: impl Fn(PathBuf) + 'static,
) {
    let dialog = gtk::FileChooserNative::builder()
        .title(title)
        .transient_for(&app.window)
        .modal(true)
        .action(action)
        .accept_label("Select")
        .build();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept
            && let Some(path) = dialog.file().and_then(|file| file.path())
        {
            done(path);
        }
        dialog.destroy();
    });
    dialog.show();
}

fn clipboard(widget: &impl IsA<gtk::Widget>, value: &str) {
    widget.clipboard().set_text(value);
}
