use std::rc::Rc;

use anyhow::{Result, ensure};
use gtk::prelude::*;
use uuid::Uuid;

use crate::{
    github,
    model::{Message, Model},
    search::{self, Search},
    store::{Preset, Provider, Trigger},
};

use super::{App, button, column, entry, label, row, scroll, text_of};

pub fn page(app: &Rc<App>) -> gtk::ScrolledWindow {
    let body = column(18);
    body.add_css_class("content");
    body.append(&label("Settings", "title"));
    model_panel(app, &body);
    search_panel(app, &body);
    providers_panel(app, &body);
    prompts_panel(app, &body);
    scroll(&body)
}

fn field(container: &gtk::Box, title: &str, widget: &impl IsA<gtk::Widget>) {
    let block = column(5);
    block.append(&label(title, "muted"));
    block.append(widget);
    container.append(&block);
}

fn model_panel(app: &Rc<App>, body: &gtk::Box) {
    let settings = app.data.borrow().settings.clone();
    let panel = column(10);
    panel.add_css_class("surface");
    panel.append(&label("Local Qwen", "subtitle"));
    let fields = row(14);
    let endpoint = entry("http://127.0.0.1:11434/v1");
    endpoint.set_text(&settings.endpoint);
    field(&fields, "llama.cpp URL", &endpoint);
    let name = entry("Model ID");
    name.set_text(&settings.model);
    field(&fields, "Model", &name);
    let context = gtk::SpinButton::with_range(512.0, 1_048_576.0, 1.0);
    context.set_value(f64::from(settings.context));
    field(&fields, "Context limit", &context);
    let output = gtk::SpinButton::with_range(64.0, 131_072.0, 1.0);
    output.set_value(f64::from(settings.output));
    field(&fields, "Reply budget", &output);
    panel.append(&fields);
    let save = button("Save model settings", "primary");
    let check = button("Test connection", "secondary");
    let controls = row(8);
    controls.append(&save);
    controls.append(&check);
    panel.append(&controls);

    let read = move || {
        (
            endpoint.text().trim().to_owned(),
            name.text().trim().to_owned(),
            context.value_as_int() as u32,
            output.value_as_int() as u32,
        )
    };
    save.connect_clicked({
        let app = app.clone();
        let read = read.clone();
        move |_| {
            let (endpoint, name, context, output) = read();
            let result = Model::new(&endpoint, name.clone(), context, output).and_then(|_| {
                app.save(move |data| {
                    data.settings.endpoint = endpoint;
                    data.settings.model = name;
                    data.settings.context = context;
                    data.settings.output = output;
                })
            });
            match result {
                Ok(()) => app.message("Model settings saved"),
                Err(error) => app.error(&error),
            }
        }
    });
    check.connect_clicked({
        let app = app.clone();
        move |button| {
            let (endpoint, name, context, output) = read();
            let model = match Model::new(&endpoint, name, context, output) {
                Ok(model) => model,
                Err(error) => {
                    app.error(&error);
                    return;
                }
            };
            app.message("Connecting to llama.cpp…");
            button.set_sensitive(false);
            let button = button.clone();
            let listener = app.clone();
            app.spawn(
                async move {
                    let tokens = model
                        .token_count(&[Message::new("user", "Connection check")])
                        .await?;
                    Ok((model.name, tokens))
                },
                move |reply| {
                    button.set_sensitive(true);
                    match reply {
                        Ok((model, tokens)) => listener.message(&format!(
                            "Connected to {model} · token counter returned {tokens}"
                        )),
                        Err(error) => listener.error(&error),
                    }
                },
            );
        }
    });
    body.append(&panel);
}

fn search_panel(app: &Rc<App>, body: &gtk::Box) {
    let panel = column(10);
    panel.add_css_class("surface");
    panel.append(&label("Web search", "subtitle"));
    panel.append(&label(
        "Chat searches the web only when you turn on Web search for a message. SearXNG on this PC passes the query to public search engines.",
        "muted",
    ));
    let endpoint = entry(search::DEFAULT_ENDPOINT);
    endpoint.set_text(&app.data.borrow().settings.search_endpoint);
    field(&panel, "SearXNG URL", &endpoint);
    let save = button("Save search settings", "primary");
    let check = button("Test search", "secondary");
    let controls = row(8);
    controls.append(&save);
    controls.append(&check);
    panel.append(&controls);

    save.connect_clicked({
        let app = app.clone();
        let endpoint = endpoint.clone();
        move |_| {
            let url = endpoint.text().trim().to_owned();
            let result = Search::new(&url)
                .and_then(|_| app.save(move |data| data.settings.search_endpoint = url));
            match result {
                Ok(()) => app.message("Search settings saved"),
                Err(error) => app.error(&error),
            }
        }
    });
    check.connect_clicked({
        let app = app.clone();
        move |button| {
            let search = match Search::new(&endpoint.text()) {
                Ok(search) => search,
                Err(error) => {
                    app.error(&error);
                    return;
                }
            };
            app.message("Searching for Fedora Linux…");
            button.set_sensitive(false);
            let button = button.clone();
            let listener = app.clone();
            app.spawn(
                async move { search.query("Fedora Linux").await },
                move |reply| {
                    button.set_sensitive(true);
                    match reply {
                        Ok(sources) if sources.is_empty() => listener
                            .message("SearXNG answered, but its search engines returned nothing"),
                        Ok(sources) => listener
                            .message(&format!("SearXNG works · {} usable results", sources.len())),
                        Err(error) => listener.error(&error),
                    }
                },
            );
        }
    });
    body.append(&panel);
}

struct ProviderForm {
    app: Rc<App>,
    list: gtk::ComboBoxText,
    name: gtk::Entry,
    repo: gtk::Entry,
    kind: gtk::ComboBoxText,
    value: gtk::Entry,
    reference: gtk::Entry,
    default_label: gtk::Label,
}

fn providers_panel(app: &Rc<App>, body: &gtk::Box) {
    let panel = column(10);
    panel.add_css_class("surface");
    panel.append(&label("Coding agents", "subtitle"));
    panel.append(&label(
        "Configure a provider’s existing GitHub integration. A workflow must accept pr_number, findings_url and head_sha as inputs.",
        "muted",
    ));
    let form = Rc::new(ProviderForm {
        app: app.clone(),
        list: gtk::ComboBoxText::new(),
        name: entry("e.g. Claude on GitHub"),
        repo: entry("owner/repo"),
        kind: gtk::ComboBoxText::new(),
        value: entry("@agent"),
        reference: entry("main"),
        default_label: label("", "muted"),
    });
    form.kind.append(Some("mention"), "Agent mention");
    form.kind.append(Some("workflow"), "GitHub Actions");
    form.kind.set_active_id(Some("mention"));
    form.reference.set_text("main");
    form.reference.set_sensitive(false);

    let pick = row(8);
    let set_default = button("Make default", "secondary");
    pick.append(&form.list);
    pick.append(&set_default);
    pick.append(&form.default_label);
    panel.append(&pick);
    let fields = row(14);
    field(&fields, "Display name", &form.name);
    field(&fields, "Repository", &form.repo);
    field(&fields, "Trigger", &form.kind);
    panel.append(&fields);
    let trigger = row(14);
    field(&trigger, "Agent handle or workflow file", &form.value);
    field(&trigger, "Workflow ref", &form.reference);
    panel.append(&trigger);
    let buttons = row(8);
    let save = button("Save provider", "primary");
    let remove = button("Remove provider", "secondary");
    buttons.append(&save);
    buttons.append(&remove);
    panel.append(&buttons);
    body.append(&panel);

    form.list.connect_changed({
        let form = form.clone();
        move |_| form.show_selected()
    });
    form.kind.connect_changed({
        let form = form.clone();
        move |kind| {
            let workflow = kind.active_id().as_deref() == Some("workflow");
            form.reference.set_sensitive(workflow);
            form.value.set_placeholder_text(Some(if workflow {
                "request-fix.yml"
            } else {
                "@agent"
            }));
        }
    });
    save.connect_clicked({
        let form = form.clone();
        move |_| match form.save() {
            Ok(id) => {
                form.reload(Some(&id));
                form.app.message("Coding agent saved");
            }
            Err(error) => form.app.error(&error),
        }
    });
    remove.connect_clicked({
        let form = form.clone();
        move |_| {
            let Some(id) = form.selected_id() else { return };
            match form.app.save(|data| {
                data.settings.providers.retain(|provider| provider.id != id);
                if data.settings.default_provider.as_deref() == Some(id.as_str()) {
                    data.settings.default_provider = None;
                }
            }) {
                Ok(()) => {
                    form.reload(None);
                    form.app.message("Provider removed");
                }
                Err(error) => form.app.error(&error),
            }
        }
    });
    set_default.connect_clicked({
        let form = form.clone();
        move |_| {
            let Some(id) = form.selected_id() else {
                form.app.message("Save or select a provider first.");
                return;
            };
            match form
                .app
                .save(|data| data.settings.default_provider = Some(id.clone()))
            {
                Ok(()) => {
                    form.reload(Some(&id));
                    form.app.message("Default coding agent updated");
                }
                Err(error) => form.app.error(&error),
            }
        }
    });
    form.reload(
        app.data
            .borrow()
            .settings
            .default_provider
            .clone()
            .as_deref(),
    );
}

impl ProviderForm {
    fn selected_id(&self) -> Option<String> {
        self.list
            .active_id()
            .filter(|id| id != "new")
            .map(|id| id.to_string())
    }

    fn reload(&self, selected: Option<&str>) {
        let settings = self.app.data.borrow().settings.clone();
        self.list.remove_all();
        self.list.append(Some("new"), "＋ Add provider");
        for provider in &settings.providers {
            self.list.append(Some(&provider.id), &provider.name);
        }
        self.list.set_active_id(Some(selected.unwrap_or("new")));
        let name = settings
            .default_provider()
            .map_or("None", |p| p.name.as_str());
        self.default_label.set_text(&format!("Default: {name}"));
    }

    fn show_selected(&self) {
        let selected = self.selected_id();
        let data = self.app.data.borrow();
        let provider = data
            .settings
            .providers
            .iter()
            .find(|p| Some(&p.id) == selected.as_ref());
        if let Some(provider) = provider {
            self.name.set_text(&provider.name);
            self.repo.set_text(&provider.repository);
            match &provider.trigger {
                Trigger::Workflow { file, reference } => {
                    self.kind.set_active_id(Some("workflow"));
                    self.value.set_text(file);
                    self.reference.set_text(reference);
                }
                Trigger::Mention { handle } => {
                    self.kind.set_active_id(Some("mention"));
                    self.value.set_text(handle);
                    self.reference.set_text("main");
                }
            }
        } else {
            self.name.set_text("");
            self.repo.set_text("");
            self.kind.set_active_id(Some("mention"));
            self.value.set_text("");
            self.reference.set_text("main");
        }
    }

    fn save(&self) -> Result<String> {
        let value = self.value.text().trim().to_owned();
        let trigger = if self.kind.active_id().as_deref() == Some("workflow") {
            Trigger::Workflow {
                file: value,
                reference: self.reference.text().trim().to_owned(),
            }
        } else {
            Trigger::Mention { handle: value }
        };
        let provider = Provider {
            id: self
                .selected_id()
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            name: self.name.text().trim().to_owned(),
            repository: self.repo.text().trim().to_ascii_lowercase(),
            trigger,
        };
        github::validate_provider(&provider)?;
        let id = provider.id.clone();
        self.app.save(|data| {
            let settings = &mut data.settings;
            if let Some(current) = settings.providers.iter_mut().find(|p| p.id == id) {
                *current = provider;
            } else {
                settings.providers.push(provider);
            }
            if settings.default_provider.is_none() {
                settings.default_provider = Some(id.clone());
            }
        })?;
        Ok(id)
    }
}

fn prompts_panel(app: &Rc<App>, body: &gtk::Box) {
    let panel = column(10);
    panel.add_css_class("surface");
    panel.append(&label("Saved review prompts", "subtitle"));
    let list = gtk::ComboBoxText::new();
    let name = entry("Preset name");
    let prompt = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let editor = scroll(&prompt);
    editor.set_min_content_height(85);
    editor.set_vexpand(false);
    let options = row(10);
    options.append(&list);
    options.append(&name);
    panel.append(&options);
    panel.append(&editor);
    let controls = row(8);
    let save = button("Save prompt", "primary");
    let delete = button("Remove prompt", "secondary");
    controls.append(&save);
    controls.append(&delete);
    panel.append(&controls);
    body.append(&panel);

    let refresh = {
        let app = app.clone();
        let list = list.clone();
        move |which: &str| {
            let saved = app.data.borrow().settings.prompts.clone();
            list.remove_all();
            list.append(Some(""), "＋ New prompt");
            for preset in &saved {
                list.append(Some(&preset.name), &preset.name);
            }
            list.set_active_id(Some(which));
        }
    };
    list.connect_changed({
        let app = app.clone();
        let name = name.clone();
        let prompt = prompt.clone();
        move |list| {
            let Some(id) = list.active_id() else { return };
            let data = app.data.borrow();
            let preset = data
                .settings
                .prompts
                .iter()
                .find(|preset| preset.name == id);
            name.set_text(preset.map_or("", |preset| &preset.name));
            prompt
                .buffer()
                .set_text(preset.map_or("", |preset| &preset.text));
        }
    });
    refresh("");
    save.connect_clicked({
        let app = app.clone();
        let list = list.clone();
        let refresh = refresh.clone();
        move |_| {
            let new = name.text().trim().to_owned();
            let text = text_of(&prompt);
            let old = list.active_id().unwrap_or_default();
            let result = (|| {
                ensure!(
                    !new.is_empty() && !text.trim().is_empty(),
                    "Enter a prompt name and instructions"
                );
                ensure!(
                    new == old
                        || !app
                            .data
                            .borrow()
                            .settings
                            .prompts
                            .iter()
                            .any(|p| p.name == new),
                    "A prompt already uses this name"
                );
                app.save(|data| {
                    data.settings.prompts.retain(|p| p.name != old);
                    data.settings.prompts.push(Preset {
                        name: new.clone(),
                        text,
                    });
                })
            })();
            match result {
                Ok(()) => {
                    refresh(&new);
                    app.message("Review prompt saved");
                }
                Err(error) => app.error(&error),
            }
        }
    });
    delete.connect_clicked({
        let app = app.clone();
        move |_| {
            let Some(id) = list.active_id().filter(|id| !id.is_empty()) else {
                return;
            };
            match app.save(|data| data.settings.prompts.retain(|p| p.name != id)) {
                Ok(()) => {
                    refresh("");
                    app.message("Review prompt removed");
                }
                Err(error) => app.error(&error),
            }
        }
    });
}
