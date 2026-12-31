//! Convert model Markdown to GTK text tags. No HTML or remote resources are loaded.

use std::cell::LazyCell;

use gtk::{pango, prelude::*};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use syntect::{
    easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet, util::LinesWithEndings,
};

thread_local! {
    static SYNTAX: LazyCell<SyntaxSet> = LazyCell::new(SyntaxSet::load_defaults_newlines);
    static THEMES: LazyCell<ThemeSet> = LazyCell::new(ThemeSet::load_defaults);
}

pub fn view() -> gtk::TextView {
    let view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .pixels_below_lines(3)
        .build();
    let table = view.buffer().tag_table();
    let tags = [
        gtk::TextTag::builder().name("strong").weight(700).build(),
        gtk::TextTag::builder()
            .name("em")
            .style(pango::Style::Italic)
            .build(),
        gtk::TextTag::builder()
            .name("heading")
            .weight(700)
            .scale(1.25)
            .build(),
        gtk::TextTag::builder()
            .name("mono")
            .family("monospace")
            .background("#202833")
            .build(),
        gtk::TextTag::builder()
            .name("link")
            .foreground("#a3d8f1")
            .build(),
        gtk::TextTag::builder()
            .name("quote")
            .foreground("#adbbc9")
            .left_margin(16)
            .build(),
    ];
    for tag in tags {
        table.add(&tag);
    }
    view
}

pub fn render(buffer: &gtk::TextBuffer, source: &str) {
    buffer.set_text("");
    let mut style = Vec::<&str>::new();
    let mut code = None::<(String, String)>;
    let mut list = Vec::<Option<u64>>::new();
    let parser = Parser::new_ext(
        source,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    );
    for event in parser {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((language, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, text)) = code.take() {
                    insert_code(buffer, &language, &text);
                    push(buffer, "\n", &[]);
                }
            }
            Event::Text(text) => {
                if let Some((_, code)) = code.as_mut() {
                    code.push_str(&text);
                } else {
                    push(buffer, &text, &style);
                }
            }
            Event::Code(text) => push(buffer, &text, &["mono"]),
            Event::InlineHtml(html) | Event::Html(html) => push(buffer, &html, &style),
            Event::Start(Tag::Heading { .. }) => style.push("heading"),
            Event::Start(Tag::Strong) => style.push("strong"),
            Event::Start(Tag::Emphasis) => style.push("em"),
            Event::Start(Tag::Link { .. }) => style.push("link"),
            Event::Start(Tag::BlockQuote(_)) => style.push("quote"),
            Event::Start(Tag::List(next)) => list.push(next),
            Event::Start(Tag::Item) => {
                let indent = "  ".repeat(list.len().saturating_sub(1));
                let marker = if let Some(Some(next)) = list.last_mut() {
                    let marker = format!("{next}. ");
                    *next += 1;
                    marker
                } else {
                    "• ".to_owned()
                };
                push(buffer, &(indent + &marker), &[]);
            }
            Event::End(TagEnd::List(_)) => {
                list.pop();
            }
            Event::End(TagEnd::Heading(_)) => {
                style.pop();
                push(buffer, "\n\n", &[]);
            }
            Event::End(
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Link | TagEnd::BlockQuote(_),
            ) => {
                style.pop();
            }
            Event::End(TagEnd::Paragraph) if list.is_empty() => push(buffer, "\n\n", &[]),
            Event::End(TagEnd::Item | TagEnd::TableRow) | Event::HardBreak => {
                push(buffer, "\n", &[])
            }
            Event::End(TagEnd::TableCell) => push(buffer, "   ", &[]),
            Event::SoftBreak => push(buffer, " ", &[]),
            Event::Rule => push(buffer, "\n──────────\n", &[]),
            _ => {}
        }
    }
}

fn push(buffer: &gtk::TextBuffer, text: &str, tags: &[&str]) {
    buffer.insert_with_tags_by_name(&mut buffer.end_iter(), text, tags);
}

fn insert_code(buffer: &gtk::TextBuffer, language: &str, code: &str) {
    SYNTAX.with(|set| {
        THEMES.with(|themes| {
            let syntax = set
                .find_syntax_by_token(language)
                .unwrap_or_else(|| set.find_syntax_plain_text());
            let theme = &themes.themes["base16-ocean.dark"];
            let mut highlighter = HighlightLines::new(syntax, theme);
            for line in LinesWithEndings::from(code) {
                if let Ok(spans) = highlighter.highlight_line(line, set) {
                    for (style, span) in spans {
                        let f = style.foreground;
                        let name = format!("syntax-{:02x}{:02x}{:02x}", f.r, f.g, f.b);
                        let table = buffer.tag_table();
                        if table.lookup(&name).is_none() {
                            let tag = gtk::TextTag::builder()
                                .name(&name)
                                .foreground(format!("#{:02x}{:02x}{:02x}", f.r, f.g, f.b))
                                .build();
                            table.add(&tag);
                        }
                        push(buffer, span, &["mono", &name]);
                    }
                } else {
                    push(buffer, line, &["mono"]);
                }
            }
        })
    });
}
