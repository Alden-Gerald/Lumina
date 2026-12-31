use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};
use gtk::prelude::*;
use tokio::sync::watch;

use crate::{
    github::{self, Comment, FixRequest, PullRequest},
    model::{self, Completion, Message},
    review::{self, Attachment, Finding, Report, ReviewInput, SavedReview, Source},
    store::{self, Trigger},
};

use super::{App, button, choose, clipboard, column, entry, label, markdown, row, scroll, text_of};

struct ReviewPage {
    app: Rc<App>,
    source: RefCell<Option<ReviewInput>>,
    selected: RefCell<Vec<gtk::CheckButton>>,
    attached: RefCell<Vec<Attachment>>,
    report: RefCell<Option<Draft>>,
    finding_cards: RefCell<Vec<FindingCard>>,
    posted: RefCell<Option<Comment>>,
    running: Cell<bool>,
    cancel: RefCell<Option<watch::Sender<bool>>>,
    controls: gtk::Box,
    source_title: gtk::Label,
    archive: gtk::ComboBoxText,
    add_local_file: gtk::Button,
    save_draft: gtk::Button,
    discuss: gtk::Button,
    patches: gtk::Box,
    files: gtk::Box,
    prompt: gtk::ComboBoxText,
    remote_path: gtk::Entry,
    add_remote_file: gtk::Button,
    outcome: gtk::Box,
    findings: gtk::Box,
    token_count: gtk::Label,
    publish: gtk::Button,
    copy: gtk::Button,
    request: gtk::Button,
    check: gtk::Button,
    run: gtk::Button,
    stop: gtk::Button,
    post_status: gtk::Label,
}

#[derive(Clone)]
struct Draft {
    id: String,
    title: String,
    source: Source,
    omitted: Vec<String>,
}

struct FindingCard {
    frame: gtk::Box,
    severity: gtk::ComboBoxText,
    path: gtk::Entry,
    line: gtk::SpinButton,
    title: gtk::Entry,
    evidence: gtk::TextView,
    impact: gtk::TextView,
}

pub fn page(app: &Rc<App>, follow_up: impl Fn(String) + 'static) -> gtk::Box {
    let root = column(12);
    root.add_css_class("content");
    let heading = row(12);
    let title = label("Code review", "title");
    title.set_hexpand(true);
    heading.append(&title);
    let token_count = label("Context usage appears after a check", "muted");
    heading.append(&token_count);
    root.append(&heading);

    let body = row(16);
    body.set_vexpand(true);
    root.append(&body);

    let controls = column(11);
    controls.add_css_class("surface");
    controls.set_size_request(365, -1);
    let controls_scroll = scroll(&controls);
    controls_scroll.set_size_request(370, -1);
    controls_scroll.set_hexpand(false);
    body.append(&controls_scroll);
    controls.append(&label("Review scope", "subtitle"));
    let archive_row = row(6);
    let archive = gtk::ComboBoxText::new();
    archive.set_hexpand(true);
    let reopen = button("Reopen", "secondary");
    archive_row.append(&archive);
    archive_row.append(&reopen);
    controls.append(&archive_row);
    let pr_box = row(6);
    let pr_url = entry("https://github.com/owner/repo/pull/…");
    let load_pr = button("Load PR", "secondary");
    pr_box.append(&pr_url);
    pr_box.append(&load_pr);
    controls.append(&pr_box);
    let local = button("Open local repository", "secondary");
    controls.append(&local);
    let source_title = label("Choose an open PR or local repository.", "muted");
    controls.append(&source_title);
    controls.append(&label("Changed files", "eyebrow"));
    let patches = column(4);
    controls.append(&patches);

    controls.append(&label("Supporting files", "eyebrow"));
    let add_file = button("Choose local text file", "secondary");
    controls.append(&add_file);
    let remote_path = entry("Path at the PR’s head commit");
    let remote_box = row(6);
    let add_remote_file = button("Add", "secondary");
    remote_path.set_sensitive(false);
    add_remote_file.set_sensitive(false);
    remote_box.append(&remote_path);
    remote_box.append(&add_remote_file);
    controls.append(&remote_box);
    let files = column(5);
    controls.append(&files);
    controls.append(&label("Review prompt", "eyebrow"));
    let prompt = gtk::ComboBoxText::new();
    controls.append(&prompt);

    let outcome = column(12);
    outcome.add_css_class("surface");
    let outcome_scroll = scroll(&outcome);
    outcome_scroll.set_hexpand(true);
    body.append(&outcome_scroll);
    outcome.append(&label("Findings", "subtitle"));
    let post_status = label("Run a review to draft findings.", "muted");
    outcome.append(&post_status);
    let review_actions = row(8);
    let save_draft = button("Save draft", "secondary");
    let discuss = button("Discuss in chat", "secondary");
    review_actions.append(&save_draft);
    review_actions.append(&discuss);
    outcome.append(&review_actions);
    let findings = column(11);
    outcome.append(&findings);

    let toolbar = row(8);
    root.append(&toolbar);
    let check = button("Check tokens", "secondary");
    let run = button("Run review", "primary");
    let stop = button("Stop", "secondary");
    let publish = button("Publish findings", "primary");
    let copy = button("Copy link", "secondary");
    let request = button("Request fixes", "secondary");
    toolbar.append(&check);
    toolbar.append(&run);
    toolbar.append(&stop);
    let spacer = row(0);
    spacer.set_hexpand(true);
    toolbar.append(&spacer);
    toolbar.append(&publish);
    toolbar.append(&copy);
    toolbar.append(&request);

    let ui = Rc::new(ReviewPage {
        app: app.clone(),
        source: RefCell::new(None),
        selected: RefCell::new(Vec::new()),
        attached: RefCell::new(Vec::new()),
        report: RefCell::new(None),
        finding_cards: RefCell::new(Vec::new()),
        posted: RefCell::new(None),
        running: Cell::new(false),
        cancel: RefCell::new(None),
        controls,
        source_title,
        archive,
        save_draft,
        discuss,
        add_local_file: add_file.clone(),
        patches,
        files,
        prompt,
        remote_path,
        add_remote_file,
        outcome,
        findings,
        token_count,
        publish,
        copy,
        request,
        check: check.clone(),
        run: run.clone(),
        stop,
        post_status,
    });
    root.connect_map({
        let ui = ui.clone();
        move |_| {
            ui.update_prompts();
            ui.update_actions();
        }
    });
    load_pr.connect_clicked({
        let ui = ui.clone();
        move |_| ui.load_pr(pr_url.text().as_str())
    });
    local.connect_clicked({
        let ui = ui.clone();
        move |_| {
            let page = ui.clone();
            choose(
                &ui.app,
                "Choose a Git repository",
                gtk::FileChooserAction::SelectFolder,
                move |folder| {
                    page.load(review::local_input(folder));
                },
            );
        }
    });
    add_file.connect_clicked({
        let ui = ui.clone();
        move |_| ui.pick_file()
    });
    ui.add_remote_file.connect_clicked({
        let ui = ui.clone();
        move |_| ui.add_pr_file()
    });
    run.connect_clicked({
        let ui = ui.clone();
        move |_| ui.run()
    });
    check.connect_clicked({
        let ui = ui.clone();
        move |_| ui.count()
    });
    ui.stop.connect_clicked({
        let ui = ui.clone();
        move |_| {
            if let Some(cancel) = ui.cancel.borrow().as_ref() {
                let _ = cancel.send(true);
                ui.app.message("Stopping Qwen…");
            }
        }
    });
    ui.publish.connect_clicked({
        let ui = ui.clone();
        move |_| ui.publish()
    });
    ui.copy.connect_clicked({
        let ui = ui.clone();
        move |widget| {
            if let Some(comment) = ui.posted.borrow().as_ref() {
                clipboard(widget, &comment.html_url);
                ui.app.message("Findings link copied");
            }
        }
    });
    ui.request.connect_clicked({
        let ui = ui.clone();
        move |_| ui.request_fix()
    });
    reopen.connect_clicked({
        let ui = ui.clone();
        move |_| ui.reopen()
    });
    ui.save_draft.connect_clicked({
        let ui = ui.clone();
        move |_| ui.save_current()
    });
    ui.discuss.connect_clicked({
        let ui = ui.clone();
        move |_| {
            let draft = ui.report.borrow();
            if let Some(draft) = draft.as_ref() {
                let result = serde_json::to_string_pretty(&ui.edited_report());
                match result {
                    Ok(findings) => follow_up(format!(
                        "Follow-up on the review of {}. Use these findings as context.\n\n{}\n\nMy question: ",
                        draft.title, findings
                    )),
                    Err(error) => ui.app.error(&error.into()),
                }
            }
        }
    });
    ui.update_prompts();
    ui.update_archive();
    ui.update_actions();
    root
}

impl ReviewPage {
    fn load_pr(self: &Rc<Self>, url: &str) {
        match PullRequest::parse(url) {
            Ok(pr) => self.load(review::github_input(pr)),
            Err(error) => self.app.error(&error),
        }
    }

    fn load<F>(self: &Rc<Self>, work: F)
    where
        F: std::future::Future<Output = Result<ReviewInput>> + Send + 'static,
    {
        if self.running.get() {
            return;
        }
        self.set_busy(true);
        self.app.message("Loading changes…");
        let ui = self.clone();
        self.app.spawn(work, move |result| {
            ui.set_busy(false);
            match result {
                Ok(input) => {
                    ui.show_source(input);
                    ui.app
                        .message("Select the changed files and supporting context to review.");
                }
                Err(error) => ui.app.error(&error),
            }
        });
    }

    fn show_source(self: &Rc<Self>, input: ReviewInput) {
        self.clear_findings();
        self.attached.replace(Vec::new());
        self.show_attachments();
        self.token_count
            .set_text("Context usage appears after a check");
        self.source_title.set_text(&input.title());
        clear(&self.patches);
        self.selected.borrow_mut().clear();
        for patch in &input.patches {
            let item = row(5);
            let check = gtk::CheckButton::new();
            check.set_active(true);
            let caption = label(&patch.name, "muted");
            caption.set_hexpand(true);
            item.append(&check);
            item.append(&caption);
            let preview = button("View", "secondary");
            preview.connect_clicked({
                let app = self.app.clone();
                let patch = patch.clone();
                move |_| preview_text(&app, &patch.name, &patch.body, "diff")
            });
            item.append(&preview);
            self.patches.append(&item);
            self.selected.borrow_mut().push(check);
        }
        if input.patches.is_empty() {
            self.patches
                .append(&label("No text patches available.", "muted"));
        }
        if !input.omitted.is_empty() {
            let detail = gtk::Expander::new(Some(&format!(
                "{} files or patches unavailable",
                input.omitted.len()
            )));
            detail.set_child(Some(&label(&input.omitted.join("\n"), "muted")));
            self.patches.append(&detail);
        }
        let github = matches!(input.source, Source::GitHub { .. });
        self.add_local_file.set_sensitive(!github);
        self.remote_path.set_sensitive(github);
        self.add_remote_file.set_sensitive(github);
        self.remote_path.set_text("");
        self.source.replace(Some(input));
        self.update_actions();
    }

    fn show_attachments(self: &Rc<Self>) {
        clear(&self.files);
        for (index, file) in self.attached.borrow().iter().enumerate() {
            let item = row(6);
            let name = label(&file.name, "muted");
            name.set_hexpand(true);
            item.append(&name);
            let remove = button("Remove", "secondary");
            let ui = self.clone();
            remove.connect_clicked(move |_| {
                ui.attached.borrow_mut().remove(index);
                ui.show_attachments();
                ui.token_count
                    .set_text("Check context after changing the selection");
            });
            item.append(&remove);
            self.files.append(&item);
        }
    }

    fn pick_file(self: &Rc<Self>) {
        let ui = self.clone();
        choose(
            &self.app,
            "Select a supporting text file",
            gtk::FileChooserAction::Open,
            move |path| match store::text_file(&path) {
                Ok(body) => ui.add_attachment(Attachment {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    body,
                }),
                Err(error) => ui.app.error(&error),
            },
        );
    }

    fn add_pr_file(self: &Rc<Self>) {
        let Some(Source::GitHub { metadata, .. }) =
            self.source.borrow().as_ref().map(|s| s.source.clone())
        else {
            return;
        };
        let path = self.remote_path.text().trim().to_owned();
        if path.is_empty() {
            self.app
                .message("Enter the file path in the PR’s head repository.");
            return;
        }
        self.set_busy(true);
        let ui = self.clone();
        self.app.spawn(
            async move {
                let body = github::file_at(&metadata.head, &path).await?;
                Ok(Attachment { name: path, body })
            },
            move |result| {
                ui.set_busy(false);
                match result {
                    Ok(file) => {
                        ui.add_attachment(file);
                        ui.remote_path.set_text("");
                    }
                    Err(error) => ui.app.error(&error),
                }
            },
        );
    }

    fn add_attachment(self: &Rc<Self>, file: Attachment) {
        if self
            .attached
            .borrow()
            .iter()
            .map(|a| a.body.len())
            .sum::<usize>()
            + file.body.len()
            > 2 * 1024 * 1024
        {
            self.app
                .message("Supporting files are limited to 2 MiB total. Remove a file first.");
            return;
        }
        self.attached.borrow_mut().push(file);
        self.token_count
            .set_text("Check context after changing the selection");
        self.show_attachments();
    }

    fn update_prompts(&self) {
        let presets = self.app.data.borrow().settings.prompts.clone();
        let selected = self.prompt.active_id();
        self.prompt.remove_all();
        self.prompt.append(Some(""), "Default review instructions");
        for item in &presets {
            self.prompt.append(Some(&item.name), &item.name);
        }
        if selected.is_none() || !self.prompt.set_active_id(selected.as_deref()) {
            self.prompt.set_active(Some(0));
        }
    }

    fn prepare(&self) -> Result<(Draft, Vec<Message>)> {
        let source = self.source.borrow();
        let review = source
            .as_ref()
            .context("Choose a PR or local repository first")?;
        let mut chosen = Vec::new();
        let mut omitted = review.omitted.clone();
        for (patch, select) in review.patches.iter().zip(self.selected.borrow().iter()) {
            if select.is_active() {
                chosen.push(patch.clone());
            } else {
                omitted.push(format!("{} (deselected)", patch.name));
            }
        }
        let files = self.attached.borrow();
        ensure!(
            !chosen.is_empty() || !files.is_empty(),
            "Select a diff or add a supporting file"
        );
        let settings = self.app.data.borrow();
        let prompt = settings
            .settings
            .prompts
            .iter()
            .find(|p| self.prompt.active_id().as_deref() == Some(&p.name))
            .map_or("", |p| p.text.as_str());
        let messages = review::messages(&review.source, prompt, &chosen, &files);
        let draft = Draft {
            id: uuid::Uuid::new_v4().to_string(),
            title: review.title(),
            source: review.source.clone(),
            omitted,
        };
        Ok((draft, messages))
    }

    fn count(self: &Rc<Self>) {
        if self.running.get() {
            return;
        }
        let (local, messages) = match self
            .prepare()
            .and_then(|(_, messages)| Ok((self.app.model()?, messages)))
        {
            Ok(result) => result,
            Err(error) => {
                self.app.error(&error);
                return;
            }
        };
        self.set_busy(true);
        let ui = self.clone();
        self.app.message("Counting review context…");
        self.app.spawn(
            async move {
                let count = local.token_count(&messages).await?;
                let budget = local.check_budget(count);
                Ok((
                    format!(
                        "{count} input · {} reply · {} limit",
                        local.output, local.context
                    ),
                    budget,
                ))
            },
            move |result| {
                ui.set_busy(false);
                match result {
                    Ok((text, budget)) => {
                        ui.token_count.set_text(&text);
                        if let Err(error) = budget {
                            ui.app.error(&error);
                        } else {
                            ui.app.message("Review fits in context");
                        }
                    }
                    Err(error) => ui.app.error(&error),
                }
            },
        );
    }

    fn run(self: &Rc<Self>) {
        if self.running.get() {
            return;
        }
        let (draft, messages, local) = match self
            .prepare()
            .and_then(|(draft, messages)| Ok((draft, messages, self.app.model()?)))
        {
            Ok(result) => result,
            Err(error) => {
                self.app.error(&error);
                return;
            }
        };
        if !self.app.claim_model() {
            return;
        }
        let (cancel, mut stopped) = watch::channel(false);
        self.cancel.replace(Some(cancel));
        self.set_busy(true);
        self.app.message("Counting context before review…");
        let ui = self.clone();
        let (updates, receiver) = async_channel::bounded::<String>(1);
        gtk::glib::spawn_future_local(async move {
            if let Ok(text) = receiver.recv().await {
                ui.token_count.set_text(&text);
                ui.app.message("Qwen is reviewing the selected code…");
            }
        });
        let ui = self.clone();
        self.app.spawn(async move {
            if let Source::GitHub { pr, metadata } = &draft.source {
                github::metadata(pr).await?.compare(metadata)?;
            }
            let count = tokio::select! {
                _ = model::stopped(&mut stopped) => return Ok(None),
                count = local.token_count(&messages) => count?,
            };
            let _ = updates.try_send(format!("{count} input · {} reply · {} limit", local.output, local.context));
            local.check_budget(count)?;
            let mut output = String::new();
            match local.complete(&messages, Some(Report::schema()), &mut stopped, |part| output.push_str(part)).await? {
                Completion::Complete => {
                    let report: Report = serde_json::from_str(&output)
                        .context("Qwen did not return a complete findings report. Try a smaller selection.")?;
                    report.validate()?;
                    Ok(Some((draft, report)))
                }
                Completion::Limited => anyhow::bail!("Review reached its output limit. Use a smaller selection or increase the reply budget."),
                Completion::Stopped => Ok(None),
            }
        }, move |result| {
            ui.app.model_busy.set(false);
            ui.cancel.replace(None);
            ui.set_busy(false);
            match result {
                Ok(Some((draft, report))) => {
                    ui.show_report(draft, report, None);
                    ui.save_current();
                    if ui.app.status.text() == "Review draft saved" {
                        ui.app.message("Review complete · draft saved");
                    }
                }
                Ok(None) => ui.app.message("Review stopped"),
                Err(error) => ui.app.error(&error),
            }
        });
    }

    fn show_report(&self, draft: Draft, report: Report, published: Option<Comment>) {
        self.clear_findings();
        if report.findings.is_empty() {
            self.findings.append(&label(
                "Qwen reported no findings in the selected changes.",
                "muted",
            ));
        }
        for item in report.findings {
            let card = FindingCard::new(item);
            self.findings.append(&card.frame);
            self.finding_cards.borrow_mut().push(card);
        }
        if !draft.omitted.is_empty() {
            let omitted = gtk::Expander::new(Some(&format!(
                "Outside this review · {}",
                draft.omitted.len()
            )));
            omitted.set_child(Some(&label(&draft.omitted.join("\n"), "muted")));
            self.findings.append(&omitted);
        }
        let status = match &draft.source {
            Source::GitHub { pr, metadata } => format!(
                "PR #{} · reviewed {} · edit findings before publishing",
                pr.number,
                metadata.head.sha.chars().take(12).collect::<String>()
            ),
            Source::Local { .. } => "Local review · findings stay on this PC".into(),
        };
        self.post_status.set_text(&status);
        self.report.replace(Some(draft));
        if let Some(comment) = published {
            self.show_published(comment);
        }
        self.update_actions();
    }

    fn clear_findings(&self) {
        self.report.replace(None);
        self.posted.replace(None);
        self.finding_cards.borrow_mut().clear();
        clear(&self.findings);
        self.findings.set_sensitive(true);
        self.post_status.set_text("Run a review to draft findings.");
    }

    fn publish(self: &Rc<Self>) {
        let Some(Draft {
            source: Source::GitHub { pr, metadata },
            omitted,
            ..
        }) = self.report.borrow().clone()
        else {
            return;
        };
        let report = self.edited_report();
        let body = match report.markdown(&metadata, &omitted) {
            Ok(body) => body,
            Err(error) => {
                self.app.error(&error);
                return;
            }
        };
        self.set_busy(true);
        self.app
            .message("Checking the PR revision and publishing findings…");
        let ui = self.clone();
        self.app.spawn(
            async move { github::publish(&pr, &metadata, &body).await },
            move |result| {
                ui.set_busy(false);
                match result {
                    Ok(comment) => {
                        ui.show_published(comment);
                        if let Err(error) = ui.persist_current() {
                            ui.app.error(&error.context(
                                "Findings were published, but the link could not be saved locally",
                            ));
                        } else {
                            ui.app.message("Findings published on GitHub");
                        }
                    }
                    Err(error) => ui.app.error(&error),
                }
            },
        );
    }

    fn show_published(&self, comment: Comment) {
        self.post_status
            .set_text(&format!("Published · {}", comment.html_url));
        self.post_status.set_selectable(true);
        self.findings.set_sensitive(false);
        self.posted.replace(Some(comment));
        self.update_actions();
    }

    fn edited_report(&self) -> Report {
        Report {
            findings: self
                .finding_cards
                .borrow()
                .iter()
                .filter(|card| card.frame.is_visible())
                .map(FindingCard::read)
                .collect(),
        }
    }

    fn persist_current(&self) -> Result<()> {
        let draft = self.report.borrow();
        let current = draft.as_ref().context("Run or reopen a review first")?;
        let report = self.edited_report();
        report.validate()?;
        let snapshot = SavedReview {
            id: current.id.clone(),
            title: current.title.clone(),
            source: current.source.clone(),
            omitted: current.omitted.clone(),
            report,
            published: self.posted.borrow().clone(),
        };
        let id = snapshot.id.clone();
        self.app.save(|data| {
            data.reviews.retain(|review| review.id != id);
            data.reviews.insert(0, snapshot);
        })?;
        self.update_archive();
        self.archive.set_active_id(Some(&id));
        Ok(())
    }

    fn save_current(&self) {
        match self.persist_current() {
            Ok(()) => self.app.message("Review draft saved"),
            Err(error) => self.app.error(&error),
        }
    }

    fn update_archive(&self) {
        self.archive.remove_all();
        self.archive.append(Some(""), "Saved reviews");
        for item in &self.app.data.borrow().reviews {
            self.archive.append(Some(&item.id), &item.title);
        }
        self.archive.set_active(Some(0));
    }

    fn reopen(&self) {
        let Some(id) = self.archive.active_id() else {
            return;
        };
        let saved = self
            .app
            .data
            .borrow()
            .reviews
            .iter()
            .find(|review| review.id == id)
            .cloned();
        let Some(item) = saved else {
            self.app.message("Choose a saved review first.");
            return;
        };
        let draft = Draft {
            id: item.id,
            title: item.title,
            source: item.source,
            omitted: item.omitted,
        };
        self.show_report(draft, item.report, item.published);
        self.app.message("Saved review reopened");
    }

    fn request_fix(self: &Rc<Self>) {
        let Some(Draft {
            source: Source::GitHub { pr, metadata },
            ..
        }) = self.report.borrow().clone()
        else {
            return;
        };
        let Some(findings) = self.posted.borrow().clone() else {
            return;
        };
        let Some(provider) = self.app.data.borrow().settings.default_provider().cloned() else {
            self.app
                .message("Set a default coding agent in Settings or copy the findings link.");
            return;
        };
        let request = FixRequest {
            pr,
            revision: metadata,
            findings,
            provider,
        };
        let key = request.key();
        let workflow = matches!(request.provider.trigger, Trigger::Workflow { .. });
        if workflow && self.app.data.borrow().workflow_requests.contains(&key) {
            self.app.message(
                "This workflow request is already recorded. Check the repository’s Actions tab.",
            );
            return;
        }
        self.set_busy(true);
        self.app.message(&format!(
            "Checking the PR before requesting fixes from {}…",
            request.provider.name
        ));
        let check = request.clone();
        let ui = self.clone();
        self.app
            .spawn(async move { check.check().await }, move |result| {
                if let Err(error) = result {
                    ui.set_busy(false);
                    ui.app.error(&error);
                } else {
                    ui.dispatch(request, workflow.then_some(key));
                }
            });
    }

    fn dispatch(self: &Rc<Self>, request: FixRequest, journal_key: Option<String>) {
        if let Some(key) = &journal_key
            && let Err(error) = self
                .app
                .save(|data| data.workflow_requests.push(key.clone()))
        {
            self.set_busy(false);
            self.app.error(&error);
            return;
        }

        let name = request.provider.name.clone();
        self.app
            .message(&format!("Sending the fix request to {name}…"));
        let ui = self.clone();
        self.app
            .spawn(async move { request.send().await }, move |result| {
                ui.set_busy(false);
                match result {
                    Ok(url) => {
                        ui.post_status
                            .set_text(&format!("Fix request sent to {name} · {url}"));
                        ui.app.message("GitHub accepted the request");
                    }
                    Err(error) => {
                        if let Some(key) = journal_key {
                            if !github::dispatch_rejected(&error) {
                                ui.app.error(&error.context(
                                    "Check Actions to see whether GitHub received the request",
                                ));
                                return;
                            }
                            if let Err(save_error) = ui
                                .app
                                .save(|data| data.workflow_requests.retain(|saved| saved != &key))
                            {
                                ui.app.error(&save_error);
                                return;
                            }
                        }
                        ui.app.error(&error);
                    }
                }
            });
    }

    fn set_busy(&self, busy: bool) {
        self.running.set(busy);
        self.controls.set_sensitive(!busy);
        self.outcome.set_sensitive(!busy);
        self.findings.set_sensitive(self.posted.borrow().is_none());
        self.update_actions();
    }

    fn update_actions(&self) {
        let busy = self.running.get();
        let can_review = !busy && self.source.borrow().is_some();
        self.check.set_sensitive(can_review);
        self.run.set_sensitive(can_review);
        let posted = self.posted.borrow();
        let github = self
            .report
            .borrow()
            .as_ref()
            .is_some_and(|d| matches!(d.source, Source::GitHub { .. }));
        let has_report = self.report.borrow().is_some();
        self.save_draft
            .set_sensitive(!busy && has_report && posted.is_none());
        self.discuss.set_sensitive(!busy && has_report);
        self.publish
            .set_sensitive(!busy && github && posted.is_none());
        self.copy.set_sensitive(posted.is_some());
        self.stop.set_sensitive(self.cancel.borrow().is_some());
        let data = self.app.data.borrow();
        if let Some(provider) = data.settings.default_provider() {
            self.request
                .set_label(&format!("Request fixes · {}", provider.name));
            self.request.set_sensitive(!busy && posted.is_some());
            self.request.set_tooltip_text(None);
        } else {
            self.request.set_label("Request fixes");
            self.request.set_sensitive(false);
            self.request
                .set_tooltip_text(Some("Choose a default coding agent in Settings."));
        }
    }
}

impl FindingCard {
    fn new(item: Finding) -> Self {
        let frame = column(7);
        frame.add_css_class("surface");
        let header = row(7);
        let severity = gtk::ComboBoxText::new();
        for choice in ["high", "medium", "low"] {
            severity.append(Some(choice), choice);
        }
        severity.set_active_id(Some(&item.severity));
        let path = entry("File path");
        path.set_text(&item.file);
        let line = gtk::SpinButton::with_range(0.0, f64::from(u32::MAX), 1.0);
        line.set_value(f64::from(item.line));
        line.set_tooltip_text(Some("File line. Use 0 when unknown."));
        let remove = button("Remove", "secondary");
        remove.connect_clicked({
            let frame = frame.clone();
            move |_| frame.set_visible(false)
        });
        header.append(&severity);
        header.append(&path);
        header.append(&line);
        header.append(&remove);
        frame.append(&header);
        let title = entry("Finding title");
        title.set_text(&item.title);
        frame.append(&title);
        let evidence = finding_text(&frame, "Evidence", &item.evidence);
        let impact = finding_text(&frame, "Impact", &item.impact);
        Self {
            frame,
            severity,
            path,
            line,
            title,
            evidence,
            impact,
        }
    }

    fn read(&self) -> Finding {
        Finding {
            severity: self.severity.active_id().unwrap_or_default().into(),
            file: self.path.text().trim().to_owned(),
            line: self.line.value().round() as u32,
            title: self.title.text().trim().to_owned(),
            evidence: text_of(&self.evidence),
            impact: text_of(&self.impact),
        }
    }
}

fn finding_text(frame: &gtk::Box, title: &str, text: &str) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(8)
        .right_margin(8)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    view.buffer().set_text(text);
    frame.append(&label(title, "muted"));
    let editor = scroll(&view);
    editor.set_min_content_height(58);
    editor.set_vexpand(false);
    frame.append(&editor);
    view
}

fn preview_text(app: &App, name: &str, content: &str, language: &str) {
    let window = gtk::Window::builder()
        .title(name)
        .transient_for(&app.window)
        .modal(true)
        .default_width(850)
        .default_height(570)
        .build();
    let view = markdown::view();
    markdown::render(
        &view.buffer(),
        &format!("\x60\x60\x60{language}\n{content}\n\x60\x60\x60"),
    );
    window.set_child(Some(&scroll(&view)));
    window.present();
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
