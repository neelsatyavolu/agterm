//! The changes panel, right of the terminal: what the agent, you, or the branch changed, the files
//! on top and the chosen one's diff below. As the Mac app's (⇧⌘E); Ctrl+Shift+E here.

use super::facts::Facts;
use super::icons::{self, Icon};
use super::tabbar::fit;
use crate::changes::diff::{Document, FileChange, Kind};
use crate::changes::{Listing, Repo, Scope, SCOPES};
use crate::theme::Palette;
use egui::{Align2, CursorIcon, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(3);
const HEADER: f32 = 42.0;
const FILE_ROW: f32 = 26.0;
const LINE: f32 = 17.0;

/// Which changes are shown: the tab, its folder, the scope and the file.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    tab: String,
    cwd: String,
    scope: Scope,
    file: Option<String>,
}

#[derive(Default)]
struct Shown {
    key: Option<Key>,
    listing: Option<Result<Listing, String>>,
    file: Option<FileChange>,
    document: Document,
    /// The longest line, in characters.
    widest: usize,
}

#[derive(Default)]
pub struct Panel {
    /// The scope you picked; until then the agent's changes when there's an agent.
    scope: Option<Scope>,
    file: Option<String>,
    shown: Arc<Mutex<Shown>>,
    loading: Arc<AtomicBool>,
    loaded: Option<Instant>,
    /// Commit was clicked.
    pub commit: bool,
}

/// The tab whose changes to show.
pub struct Subject<'a> {
    pub tab: &'a str,
    pub cwd: Option<&'a str>,
    pub distro: Option<&'a str>,
    pub facts: Option<&'a Facts>,
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono".into()))
}

fn load(key: &Key, distro: Option<&str>, facts: Option<&Facts>) -> Shown {
    let mut shown = Shown { key: Some(key.clone()), ..Shown::default() };
    let start = facts.and_then(|f| f.start.as_ref());
    // The agent's changes are in the repository it started in, wherever the shell is now.
    let repo = match start.filter(|_| key.scope == Scope::Agent) {
        Some((repo, _)) => Ok(repo.clone()),
        None => Repo::find(&key.cwd, distro),
    };
    let listing = repo.as_ref().map_err(|e| e.to_string()).and_then(|r| r.listing(key.scope, start.map(|s| &s.1)));
    if let (Ok(repo), Ok(listing)) = (&repo, &listing) {
        shown.file = listing.files.iter().find(|f| Some(&f.path) == key.file.as_ref()).or(listing.files.first()).cloned();
        if let Some(file) = &shown.file {
            shown.document = repo.document(listing, file);
            shown.document.lines.iter_mut().for_each(|l| l.text = l.text.replace('\t', "    "));
            shown.widest = shown.document.lines.iter().map(|l| l.text.chars().count()).max().unwrap_or(0);
        }
    }
    shown.listing = Some(listing);
    shown
}

impl Panel {
    pub fn is_loaded(&self) -> bool {
        self.shown.lock().unwrap().listing.is_some() && !self.loading.load(Ordering::SeqCst)
    }

    pub fn pick(&mut self, scope: Scope) {
        self.scope = Some(scope);
        self.file = None;
    }

    fn refresh(&mut self, subject: &Subject, scope: Scope, repaint: &Arc<dyn Fn() + Send + Sync>) {
        let key = Key { tab: subject.tab.into(), cwd: subject.cwd.unwrap_or_default().into(), scope, file: self.file.clone() };
        let current = self.shown.lock().unwrap().key.as_ref() == Some(&key);
        if (current && self.loaded.is_some_and(|t| t.elapsed() < EVERY)) || self.loading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.loaded = Some(Instant::now());
        let (shown, loading, repaint) = (self.shown.clone(), self.loading.clone(), repaint.clone());
        let (distro, facts) = (subject.distro.map(String::from), subject.facts.cloned());
        std::thread::spawn(move || {
            let new = load(&key, distro.as_deref(), facts.as_ref());
            *shown.lock().unwrap() = new;
            loading.store(false, Ordering::SeqCst);
            repaint();
        });
    }

    /// Draws the panel; false once it's closed.
    pub fn show(&mut self, ui: &mut Ui, subject: &Subject, p: &Palette, repaint: &Arc<dyn Fn() + Send + Sync>) -> bool {
        let agent = subject.facts.is_some_and(|f| f.start.is_some());
        let scope = self.scope.filter(|s| *s != Scope::Agent || agent).unwrap_or(if agent { Scope::Agent } else { Scope::Uncommitted });
        self.refresh(subject, scope, repaint);
        let area = ui.max_rect();
        // egui sizes a side panel to what it holds; this one keeps the width you gave it.
        ui.expand_to_include_rect(area);
        let open = self.header(ui, Rect::from_min_size(area.min, Vec2::new(area.width(), HEADER)), scope, agent, p);
        let body = Rect::from_min_max(Pos2::new(area.left(), area.top() + HEADER), area.max);
        let shown = self.shown.clone();
        let shown = shown.lock().unwrap();
        if shown.key.as_ref().is_some_and(|k| k.tab != subject.tab) {
            return open;
        }
        match &shown.listing {
            None => {}
            Some(Err(problem)) => message(ui, body, problem, p),
            Some(Ok(listing)) if listing.files.is_empty() => message(ui, body, &format!("No changes {}.", listing.since), p),
            Some(Ok(listing)) => {
                let rows = listing.files.len() as f32 * FILE_ROW + 8.0;
                let files = Rect::from_min_size(body.min, Vec2::new(body.width(), rows.min(body.height() * 0.38)));
                self.files(ui, files, listing, shown.file.as_ref(), p);
                ui.painter().hline(body.x_range(), files.bottom(), Stroke::new(1.0, p.border()));
                document(ui, Rect::from_min_max(files.left_bottom() + Vec2::new(0.0, 1.0), body.max), &shown, p);
            }
        }
        open
    }

    fn header(&mut self, ui: &mut Ui, bar: Rect, scope: Scope, agent: bool, p: &Palette) -> bool {
        ui.painter().rect_filled(bar, 0.0, p.chrome().color());
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border()));
        let mut x = bar.left() + 8.0;
        for item in SCOPES.into_iter().filter(|s| *s != Scope::Agent || agent) {
            let font = FontId::proportional(13.0);
            let width = ui.fonts(|f| f.layout_no_wrap(item.title().into(), font.clone(), p.fg.color()).size().x) + 18.0;
            let rect = Rect::from_min_size(Pos2::new(x, bar.center().y - 13.0), Vec2::new(width, 26.0));
            let response = ui.interact(rect, ui.id().with(item.title()), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(item.help());
            if item == scope || response.hovered() {
                ui.painter().rect_filled(rect, 4.0, p.fg.over(p.chrome(), if item == scope { 0.10 } else { 0.05 }));
            }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, item.title(), font, if item == scope { p.fg.color() } else { p.fg2() });
            if response.clicked() {
                self.pick(item);
            }
            x += width + 2.0;
        }
        let close = Rect::from_center_size(Pos2::new(bar.right() - 20.0, bar.center().y), Vec2::splat(26.0));
        let refresh = close.translate(Vec2::new(-29.0, 0.0));
        if icons::button(ui, refresh, Icon::Refresh, p, false, "Read the changes again").clicked() {
            self.loaded = None;
        }
        let commit = Rect::from_min_max(Pos2::new(refresh.left() - 72.0, refresh.top()), Pos2::new(refresh.left() - 6.0, refresh.bottom()));
        if commit.left() > x {
            let button = ui.put(commit, egui::Button::new(egui::RichText::new("Commit").size(12.5))).on_hover_text("Commit what's changed in this repository");
            self.commit |= button.clicked();
        }
        !icons::button(ui, close, Icon::Close, p, false, "Hide changes (Ctrl+Shift+E)").clicked()
    }

    fn files(&mut self, ui: &mut Ui, area: Rect, listing: &Listing, chosen: Option<&FileChange>, p: &Palette) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink2(Vec2::new(0.0, 4.0))).id_salt("files"));
        child.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(&mut child, FILE_ROW, listing.files.len(), |ui, range| {
            for file in &listing.files[range] {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), FILE_ROW), Sense::click());
                file_row(ui, rect, file, chosen.is_some_and(|c| c.path == file.path), response.hovered(), p);
                if response.on_hover_text(file.old_path.as_ref().map_or(file.path.clone(), |old| format!("{old} → {}", file.path))).clicked() {
                    self.file = Some(file.path.clone());
                }
            }
        });
    }
}

fn message(ui: &Ui, area: Rect, text: &str, p: &Palette) {
    let galley = ui.fonts(|f| f.layout(text.into(), FontId::proportional(13.0), p.fg2(), area.width() - 32.0));
    ui.painter().galley(area.min + Vec2::new(16.0, 16.0), galley, p.fg2());
}

fn file_row(ui: &Ui, rect: Rect, file: &FileChange, chosen: bool, hovered: bool, p: &Palette) {
    if chosen || hovered {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 1.0)), 4.0, if chosen { p.accent.over(p.bg, 0.18) } else { p.fg.over(p.bg, 0.05) });
    }
    let mut right = rect.right() - 16.0;
    let mut figure = |text: String, color| right = ui.painter().text(Pos2::new(right, rect.center().y), Align2::RIGHT_CENTER, text, mono(11.5), color).left() - 7.0;
    if file.binary {
        figure("binary".into(), p.fg3());
    } else {
        figure(format!("−{}", file.removed), if file.removed > 0 { p.danger.color() } else { p.fg3() });
        figure(format!("+{}", file.added), if file.added > 0 { p.ok.color() } else { p.fg3() });
    }
    if file.untracked {
        figure("new".into(), p.fg3());
    }
    let (folder, name) = file.path.rsplit_once('/').map_or(("", file.path.as_str()), |(f, n)| (f, n));
    let left = rect.left() + 16.0;
    let font = FontId::proportional(13.0);
    let name = fit(ui, name, &font, right - left);
    let end = ui.painter().text(Pos2::new(left, rect.center().y), Align2::LEFT_CENTER, name, font, p.fg.color()).right() + 8.0;
    let folder = fit(ui, folder, &mono(11.0), (right - end).max(0.0));
    ui.painter().text(Pos2::new(end, rect.center().y), Align2::LEFT_CENTER, folder, mono(11.0), p.fg3());
}

fn document(ui: &mut Ui, area: Rect, shown: &Shown, p: &Palette) {
    let font = mono(12.0);
    let cell = ui.fonts(|f| f.glyph_width(&font, 'M'));
    let digits = shown.document.lines.iter().filter_map(|l| l.number).max().unwrap_or(0).to_string().len().max(3) as f32;
    let gutter = digits * cell + 26.0;
    let lines = shown.document.lines.len() + usize::from(shown.document.truncated);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("diff"));
    child.set_clip_rect(area);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    let file = shown.file.as_ref().map(|f| f.path.clone());
    egui::ScrollArea::both().id_salt(file).auto_shrink(false).show_rows(&mut child, LINE, lines, |ui, range| {
        let width = (gutter + shown.widest as f32 * cell + 16.0).max(area.width());
        for i in range {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, LINE), Sense::hover());
            let Some(line) = shown.document.lines.get(i) else {
                ui.painter().text(rect.left_center() + Vec2::new(gutter, 0.0), Align2::LEFT_CENTER, "The rest is too long to show here", FontId::proportional(12.0), p.fg3());
                continue;
            };
            let (sign, tint, color) = match line.kind {
                Kind::Added => ("+", Some(p.ok.over(p.bg, 0.16)), p.fg.color()),
                Kind::Removed => ("−", Some(p.danger.over(p.bg, 0.16)), p.fg.color()),
                Kind::Hunk => ("", Some(p.fg.over(p.bg, 0.04)), p.fg3()),
                Kind::Note => ("", None, p.fg3()),
                Kind::Context => ("", None, p.fg2()),
            };
            if let Some(tint) = tint {
                ui.painter().rect_filled(rect, 0.0, tint);
            }
            if let Some(number) = line.number {
                ui.painter().text(rect.left_center() + Vec2::new(gutter - 18.0, 0.0), Align2::RIGHT_CENTER, number.to_string(), mono(11.0), p.fg3());
            }
            let sign_color = if line.kind == Kind::Added { p.ok.color() } else { p.danger.color() };
            ui.painter().text(rect.left_center() + Vec2::new(gutter - 13.0, 0.0), Align2::LEFT_CENTER, sign, font.clone(), sign_color);
            ui.painter().text(rect.left_center() + Vec2::new(gutter, 0.0), Align2::LEFT_CENTER, &line.text, font.clone(), color);
        }
    });
}
