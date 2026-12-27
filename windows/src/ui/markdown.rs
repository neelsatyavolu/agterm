//! An agent's reply: Markdown drawn in the terminal's font, as the Mac app's chat does.

use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{FontFamily, FontId, Label, Sense, Stroke, Ui, Vec2};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// `depth` counts the lists and quotes it's in; `mark` is a list item's bullet or number.
    Text { spans: Vec<Span>, heading: u8, depth: usize, mark: Option<String>, quote: bool },
    Code(String),
    Table(Vec<Vec<String>>),
    Rule,
}

#[derive(Default)]
struct Reader {
    pieces: Vec<Piece>,
    spans: Vec<Span>,
    style: Span,
    heading: u8,
    /// The next number of each open list; None for bullets.
    lists: Vec<Option<u64>>,
    mark: Option<String>,
    quotes: usize,
    code: Option<String>,
    table: Vec<Vec<String>>,
}

impl Reader {
    fn text(&mut self, text: &str) {
        match &mut self.code {
            Some(code) => code.push_str(text),
            None => self.spans.push(Span { text: text.into(), ..self.style.clone() }),
        }
    }

    fn flush(&mut self) {
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        self.pieces.push(Piece::Text { spans, heading: self.heading, depth: self.lists.len() + self.quotes, mark: self.mark.take(), quote: self.quotes > 0 });
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => self.heading = if level == HeadingLevel::H1 { 1 } else { 2 },
            Tag::Strong => self.style.bold = true,
            Tag::Emphasis => self.style.italic = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => self.style.link = Some(dest_url.to_string()),
            Tag::BlockQuote(_) => self.quotes += 1,
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.mark = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".into(),
                });
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::TableHead | Tag::TableRow => self.table.push(Vec::new()),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = 0;
            }
            TagEnd::Strong => self.style.bold = false,
            TagEnd::Emphasis => self.style.italic = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => self.style.link = None,
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes -= 1;
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::CodeBlock => self.pieces.extend(self.code.take().map(|c| Piece::Code(c.trim_end().into()))),
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.spans).into_iter().map(|s| s.text).collect();
                if let Some(row) = self.table.last_mut() {
                    row.push(cell);
                }
            }
            TagEnd::Table => self.pieces.push(Piece::Table(std::mem::take(&mut self.table))),
            _ => {}
        }
    }
}

pub fn parse(text: &str) -> Vec<Piece> {
    let mut r = Reader::default();
    for event in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS) {
        match event {
            Event::Start(tag) => r.start(tag),
            Event::End(tag) => r.end(tag),
            Event::Code(code) => r.spans.push(Span { text: code.into(), code: true, ..r.style.clone() }),
            Event::SoftBreak | Event::HardBreak => r.text("\n"),
            Event::TaskListMarker(done) => r.mark = Some(if done { "[x]" } else { "[ ]" }.into()),
            Event::Rule => r.pieces.push(Piece::Rule),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => r.text(&t),
            _ => {}
        }
    }
    r.flush();
    r.pieces
}

pub fn font(size: f32, bold: bool) -> FontId {
    FontId::new(size, FontFamily::Name(if bold { "mono-bold" } else { "mono" }.into()))
}

fn job(spans: &[Span], heading: u8, quote: bool, size: f32, p: &Palette) -> LayoutJob {
    let size = match heading { 1 => size * 1.2, _ => size };
    let mut job = LayoutJob::default();
    for s in spans {
        let color = if s.link.is_some() { p.accent.color() } else if quote { p.fg2() } else { p.fg.color() };
        job.append(&s.text, 0.0, TextFormat {
            font_id: font(size, s.bold || heading > 0),
            line_height: Some((size * 1.5).round()),
            color,
            background: if s.code { p.fg.over(p.bg, 0.10) } else { egui::Color32::TRANSPARENT },
            italics: s.italic,
            underline: if s.link.is_some() { Stroke::new(1.0, p.accent.over(p.bg, 0.5)) } else { Stroke::NONE },
            strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..TextFormat::default()
        });
    }
    job
}

/// Text you can select; a click on a link opens it.
fn text(ui: &mut Ui, spans: &[Span], job: LayoutJob) {
    let has_link = spans.iter().any(|s| s.link.is_some());
    let label = Label::new(job).wrap();
    if !has_link {
        ui.add(label);
        return;
    }
    let (at, galley, response) = label.sense(Sense::click()).layout_in_ui(ui);
    ui.painter().galley(at, galley.clone(), ui.visuals().text_color());
    let Some(pointer) = response.hover_pos() else { return };
    let mut left = galley.cursor_from_pos(pointer - at).ccursor.index;
    let link = spans.iter().find(|s| {
        let length = s.text.chars().count();
        let here = left < length;
        left = left.saturating_sub(length);
        here
    }).and_then(|s| s.link.clone()).filter(|l| l.starts_with("https://") || l.starts_with("http://"));
    if let Some(url) = link {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
}

/// Lines in a box that scrolls sideways.
pub fn code_box(ui: &mut Ui, id: impl std::hash::Hash, job: LayoutJob, p: &Palette) {
    let frame = egui::Frame::NONE.fill(p.fg.over(p.bg, 0.04)).stroke(Stroke::new(1.0, p.border())).corner_radius(5.0).inner_margin(egui::Margin::symmetric(12, 9));
    frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| ui.add(Label::new(job).extend()));
    });
}

pub fn plain(text: &str, size: f32, color: egui::Color32) -> LayoutJob {
    let format = TextFormat { font_id: font(size, false), color, line_height: Some((size * 1.4).round()), ..TextFormat::default() };
    LayoutJob { wrap: egui::text::TextWrapping::no_max_width(), ..LayoutJob::single_section(text.replace('\t', "    "), format) }
}

fn table(rows: &[Vec<String>], size: f32, p: &Palette) -> LayoutJob {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |c: usize| rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(width).collect();
    let mut job = LayoutJob::default();
    for (i, row) in rows.iter().enumerate() {
        let line: String = row.iter().zip(&widths).map(|(cell, w)| format!("{cell}{}   ", " ".repeat(w - cell.chars().count()))).collect();
        let end = if i + 1 < rows.len() { "\n" } else { "" };
        let format = TextFormat { font_id: font(size, i == 0), color: p.fg.color(), line_height: Some((size * 1.55).round()), ..TextFormat::default() };
        job.append(&format!("{}{end}", line.trim_end()), 0.0, format);
    }
    job
}

pub fn show(ui: &mut Ui, markdown: &str, size: f32, p: &Palette) {
    ui.spacing_mut().item_spacing.y = size * 0.6;
    for (i, piece) in parse(markdown).iter().enumerate() {
        match piece {
            Piece::Text { spans, heading, depth, mark, quote } => {
                let indent = (*depth as f32 - f32::from(u8::from(mark.is_some()))).max(0.0) * size * 1.6;
                let job = job(spans, *heading, *quote, size, p);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(indent);
                    if let Some(mark) = mark {
                        let width = size * 0.6 * (mark.chars().count() as f32 + 1.0).max(2.67);
                        let mut format = plain(mark, size, p.fg3());
                        format.sections[0].format.line_height = Some((size * 1.5).round());
                        ui.allocate_ui(Vec2::new(width, size * 1.5), |ui| {
                            ui.set_min_width(width);
                            ui.label(format);
                        });
                    }
                    ui.vertical(|ui| text(ui, spans, job));
                });
            }
            Piece::Code(code) => code_box(ui, i, plain(code, size * 0.93, p.fg.color()), p),
            Piece::Table(rows) => code_box(ui, i, table(rows, size * 0.93, p), p),
            Piece::Rule => {
                ui.separator();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_markdown_agents_write() {
        let pieces = parse("# Done\n\nFixed `a` and **b**, see [docs](https://x.y).\n\n1. one\n2. two\n   - deep\n\n```rust\nlet a = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | `2` |\n\n- [x] ok\n\n> said");
        let shape: Vec<String> = pieces.iter().map(|p| match p {
            Piece::Text { spans, heading, depth, mark, quote } => format!("{}{heading}{depth}{}{}", mark.clone().unwrap_or_default(), if *quote { "q" } else { "" }, spans.iter().map(|s| s.text.as_str()).collect::<String>()),
            Piece::Code(c) => format!("code {c}"),
            Piece::Table(rows) => format!("table {rows:?}"),
            Piece::Rule => "rule".into(),
        }).collect();
        assert_eq!(shape, ["10Done", "00Fixed a and b, see docs.", "1.01one", "2.01two", "•02deep", "code let a = 1;", "table [[\"a\", \"b\"], [\"1\", \"2\"]]", "[x]01ok", "01qsaid"]);
        let Piece::Text { spans, .. } = &pieces[1] else { panic!() };
        assert!(spans[1].code && spans[3].bold && spans[5].link.as_deref() == Some("https://x.y"));
    }
}
