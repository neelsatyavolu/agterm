//! Draws a terminal's visible grid with egui and turns mouse input into selection and scrolling.
//! Keys are handled by the app (`ui::keys`), which owns the shortcuts.

use super::backend::Terminal;
use super::colors::{readable, resolve};
use crate::theme::{Palette, Rgb};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::Match;
use super::mouse::{self, Pointer};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::CursorShape;
use egui::{Color32, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Vec2};

pub const PADDING: f32 = 8.0;

/// A tab's terminal area: it holds keyboard focus while you type into it.
pub fn view_id(tab: &str) -> egui::Id {
    egui::Id::new(("agterm-terminal-view", tab))
}

/// How one pane is drawn.
pub struct View<'a> {
    pub id: egui::Id,
    pub focused: bool,
    pub font_size: f32,
    /// Search matches, and which one you're at.
    pub matches: &'a [Match],
    pub current: Option<usize>,
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono".into()))
}

pub fn mono_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono-bold".into()))
}

/// What the mouse asked for this frame.
#[derive(Default)]
pub struct ViewOutput {
    pub clicked: bool,
    /// Right-click with a selection: copy it.
    pub copy: Option<String>,
    /// Right-click without one: paste.
    pub paste: bool,
    /// Where the cursor is.
    pub caret: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    fg: Rgb,
    bold: bool,
    underline: bool,
    strike: bool,
}

struct Cell {
    c: char,
    style: Style,
    bg: Option<Rgb>,
    wide: bool,
    spacer: bool,
}

/// The visible cells, read under the terminal's lock and drawn after it is released.
/// Row, column and shape of the cursor when it is on screen.
type Cursor = Option<(usize, usize, CursorShape)>;

fn snapshot<T: alacritty_terminal::event::EventListener>(term: &Term<T>, p: &Palette, view: &View) -> (Vec<Vec<Cell>>, Cursor) {
    let (cols, lines) = (term.grid().columns(), term.grid().screen_lines());
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let minimum = if p.is_dark { 1.0 } else { 3.0 };
    let mut rows: Vec<Vec<Cell>> = Vec::with_capacity(lines);
    for _ in 0..lines {
        rows.push(Vec::with_capacity(cols));
    }
    let cursor_point = content.cursor.point;
    let cursor = {
        let line = cursor_point.line.0 + offset;
        (content.cursor.shape != CursorShape::Hidden && line >= 0 && (line as usize) < lines)
            .then_some((line as usize, cursor_point.column.0, content.cursor.shape))
    };
    for indexed in content.display_iter {
        let line = indexed.point.line.0 + offset;
        if line < 0 || line as usize >= rows.len() {
            continue;
        }
        let cell = indexed.cell;
        let mut fg = resolve(p, content.colors, cell.fg, true);
        let mut bg = resolve(p, content.colors, cell.bg, false);
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags.contains(Flags::DIM) {
            fg = fg.mixed(bg, 0.34);
        }
        let selected = content.selection.is_some_and(|s| s.contains(indexed.point));
        let found = view.matches.partition_point(|m| m.end() < &indexed.point);
        let found = view.matches.get(found).filter(|m| m.contains(&indexed.point)).map(|_| view.current == Some(found));
        if found == Some(true) {
            fg = p.bg;
        }
        let bg = if let Some(here) = found {
            Some(if here { p.warn() } else { p.bg.mixed(p.warn(), 0.35) })
        } else if selected { Some(p.accent.mixed(p.bg, 0.65)) } else { (bg != p.bg).then_some(bg) };
        let hidden = cell.flags.contains(Flags::HIDDEN);
        let fg = readable(fg, bg.unwrap_or(p.bg), p.fg, minimum);
        rows[line as usize].push(Cell {
            c: if hidden { ' ' } else { cell.c },
            style: Style {
                fg,
                bold: cell.flags.contains(Flags::BOLD),
                underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
                strike: cell.flags.contains(Flags::STRIKEOUT),
            },
            bg,
            wide: cell.flags.contains(Flags::WIDE_CHAR),
            spacer: cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
        });
    }
    (rows, cursor)
}

/// Cell width and height for the font.
pub fn cell_size(ctx: &egui::Context, size: f32) -> Vec2 {
    let font = mono(size);
    // egui rounds each advance to a physical pixel when laying out a run.
    let pixels = ctx.pixels_per_point();
    ctx.fonts(|f| Vec2::new((f.glyph_width(&font, 'M') * pixels).round().max(1.0) / pixels, f.row_height(&font).ceil().max(1.0)))
}

/// The emulator may be showing a paired Mac's grid. Shrink only the display font
/// so the PC's own preferred size is ready when the user types here.
struct Grid {
    cell: Vec2,
    size: f32,
    cols: usize,
    lines: usize,
}

impl Grid {
    fn fit(ctx: &egui::Context, room: Vec2, mut size: f32, cols: usize, lines: usize) -> Self {
        let mut cell = cell_size(ctx, size);
        let scale = (room.x / (cell.x * cols as f32)).min(room.y / (cell.y * lines as f32));
        if scale < 1.0 {
            // Check the measured result too: font metrics round at pixel boundaries.
            size = (size * scale).max(1.0);
            cell = cell_size(ctx, size);
            while size > 1.0 && (cell.x * cols as f32 > room.x || cell.y * lines as f32 > room.y) {
                size = (size - 0.5).max(1.0);
                cell = cell_size(ctx, size);
            }
        }
        Self { cell, size, cols, lines }
    }

    fn cell_at(&self, rel: Vec2) -> (usize, usize) {
        (((rel.y / self.cell.y) as usize).min(self.lines - 1), ((rel.x / self.cell.x) as usize).min(self.cols - 1))
    }

    fn contains(&self, rel: Vec2) -> bool {
        rel.x >= 0.0 && rel.x < self.cols as f32 * self.cell.x && rel.y >= 0.0 && rel.y < self.lines as f32 * self.cell.y
    }
}

/// Gives the terminal the rows and columns that fit in `rect`.
pub fn resize(ctx: &egui::Context, rect: Rect, t: &mut Terminal, font_size: f32) {
    let (cell, inner) = (cell_size(ctx, font_size), rect.shrink(PADDING));
    let cols = (inner.width() / cell.x).floor().max(2.0) as usize;
    let lines = (inner.height() / cell.y).floor().max(1.0) as usize;
    t.resize(cols, lines, (cell.x.round() as u16, cell.y as u16));
}

pub fn show(ui: &mut egui::Ui, rect: Rect, t: &mut Terminal, p: &Palette, view: View) -> ViewOutput {
    let (font_size, focused) = (view.font_size, view.focused);
    let response = ui.interact(rect, view.id, Sense::click_and_drag());
    let inner = rect.shrink(PADDING);
    resize(ui.ctx(), rect, t, font_size);
    let mut out = ViewOutput { clicked: response.clicked() || response.drag_started() || response.secondary_clicked(), ..Default::default() };
    let (rows, cursor) = snapshot(&*t.term.lock(), p, &view);
    let grid = Grid::fit(ui.ctx(), inner.size(), font_size, rows[0].len(), rows.len());
    let (cell, font_size) = (grid.cell, grid.size);
    handle_mouse(ui, t, &response, inner, &grid, &mut out);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.bg.color());
    let origin = inner.min;
    for (line, row) in rows.iter().enumerate() {
        let y = origin.y + line as f32 * cell.y;
        paint_row(&painter, ui.ctx(), row, origin.x, y, cell, font_size);
    }
    if let Some((line, col, shape)) = cursor {
        let at = Pos2::new(origin.x + col as f32 * cell.x, origin.y + line as f32 * cell.y);
        let block = Rect::from_min_size(at, cell);
        let color = p.fg.color();
        out.caret = Some(block);
        if focused {
            // Where Chinese, Japanese and Korean input windows open.
            ui.ctx().output_mut(|o| o.ime = Some(egui::output::IMEOutput { rect: block, cursor_rect: block }));
        }
        match (focused, shape) {
            (true, CursorShape::Beam) => { painter.rect_filled(Rect::from_min_size(at, Vec2::new(2.0, cell.y)), 0.0, color); }
            (true, CursorShape::Underline) => {
                painter.rect_filled(Rect::from_min_size(at + Vec2::new(0.0, cell.y - 2.0), Vec2::new(cell.x, 2.0)), 0.0, color);
            }
            (true, _) => {
                painter.rect_filled(block, 0.0, p.fg.over(p.bg, 0.55));
                if let Some(c) = rows.get(line).and_then(|r| r.get(col)).map(|c| c.c).filter(|c| *c != ' ') {
                    painter.text(at, egui::Align2::LEFT_TOP, c, mono(font_size), p.bg.color());
                }
            }
            (false, _) => { painter.rect_stroke(block.shrink(0.5), 0.0, Stroke::new(1.0, p.fg3()), egui::StrokeKind::Inside); }
        }
        let composing = ui.data(|d| d.get_temp::<String>(composing_id())).unwrap_or_default();
        if focused && !composing.is_empty() {
            paint_composing(&painter, composing, at, cell, inner, font_size, p);
        }
    }
    out
}

/// Where the text being composed with an input method (Chinese, Japanese, Korean) is kept.
pub fn composing_id() -> egui::Id {
    egui::Id::new("composing")
}

/// Text still being composed, underlined over the cursor; it's sent once it's chosen.
fn paint_composing(painter: &egui::Painter, text: String, at: Pos2, cell: Vec2, inner: Rect, size: f32, p: &Palette) {
    let galley = painter.layout_no_wrap(text, mono(size), p.fg.color());
    let at = Pos2::new(at.x.min(inner.right() - galley.size().x).max(inner.left()), at.y);
    let area = Rect::from_min_size(at, Vec2::new(galley.size().x, cell.y));
    painter.rect_filled(area, 0.0, p.bg.color());
    painter.galley(at, galley, p.fg.color());
    painter.hline(area.x_range(), area.bottom() - 1.0, Stroke::new(1.0, p.fg.color()));
}

/// One row: background runs as rectangles, then text runs of one style each. A run ends at a wide
/// character, so the text after it starts on its own column whatever the fallback font's width.
fn paint_row(painter: &egui::Painter, ctx: &egui::Context, row: &[Cell], x0: f32, y: f32, cell: Vec2, size: f32) {
    for (col, c) in row.iter().enumerate() {
        if let Some(bg) = c.bg {
            let w = if c.wide { 2.0 } else { 1.0 };
            painter.rect_filled(Rect::from_min_size(Pos2::new(x0 + col as f32 * cell.x, y), Vec2::new(cell.x * w, cell.y)), 0.0, bg.color());
        }
    }
    let mut col = 0;
    while col < row.len() {
        let start = col;
        let style = row[col].style;
        let mut text = String::new();
        while col < row.len() && row[col].style == style {
            let c = &row[col];
            col += 1;
            if c.spacer {
                break;
            }
            let ch = if c.c == '\0' || c.c == '\t' { ' ' } else { c.c };
            // Only ASCII is sure to advance exactly one cell; anything else (box drawing,
            // symbols from a fallback font, wide characters) is placed at its own column.
            if !ch.is_ascii() {
                if text.is_empty() {
                    text.push(ch);
                    col += usize::from(c.wide && col < row.len() && row[col].spacer);
                } else {
                    col -= 1;
                }
                break;
            }
            text.push(ch);
        }
        if text.trim().is_empty() && !style.underline {
            continue;
        }
        let font = if style.bold { mono_bold(size) } else { mono(size) };
        let color = style.fg.color();
        let at = Pos2::new(x0 + start as f32 * cell.x, y);
        let galley = ctx.fonts(|f| f.layout_no_wrap(text.clone(), font, color));
        let width = (col - start) as f32 * cell.x;
        painter.galley(at, galley, color);
        if style.underline {
            painter.hline(at.x..=at.x + width, y + cell.y - 1.5, Stroke::new(1.0, color));
        }
        if style.strike {
            painter.hline(at.x..=at.x + width, y + cell.y / 2.0, Stroke::new(1.0, color));
        }
    }
}

fn handle_mouse(ui: &egui::Ui, t: &mut Terminal, response: &egui::Response, inner: Rect, grid: &Grid, out: &mut ViewOutput) {
    let cell = grid.cell;
    let cell_at = |pos: Pos2| grid.cell_at(pos - inner.min);
    let held = ui.input(|i| i.modifiers);
    let hover = response.hover_pos().filter(|pos| held.command && grid.contains(*pos - inner.min));
    if let Some(url) = hover.map(cell_at).and_then(|(line, col)| t.link_at(line, col)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            let _ = open::that_detached(url);
            return;
        }
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let mut pointer: Pointer = ui.data(|d| d.get_temp(response.id)).unwrap_or_default();
    let before = pointer;
    let taken = mouse_to_program(ui, t, response, grid, inner.min, &mut pointer);
    if !taken && response.hovered() {
        let lines = pointer.lines(ui.input(|i| i.raw_scroll_delta.y), cell.y);
        if lines != 0 {
            t.scroll(lines);
        }
    }
    if pointer != before {
        ui.data_mut(|d| d.insert_temp(response.id, pointer));
    }
    if taken {
        return;
    }
    if let Some(pos) = response.interact_pointer_pos() {
        let (line, col) = cell_at(pos);
        let side = if (pos.x - inner.left()) / cell.x > col as f32 + 0.5 { Side::Right } else { Side::Left };
        // Selection updates apply to the next snapshot.
        if response.clicked() || response.dragged() || response.secondary_clicked() {
            ui.ctx().request_repaint();
        }
        if response.triple_clicked() && grid.contains(pos - inner.min) {
            t.start_selection(SelectionType::Lines, line, col, side);
        } else if response.double_clicked() && grid.contains(pos - inner.min) {
            t.start_selection(SelectionType::Semantic, line, col, side);
        } else if response.drag_started_by(egui::PointerButton::Primary) {
            t.start_selection(SelectionType::Simple, line, col, side);
        } else if response.dragged_by(egui::PointerButton::Primary) {
            t.update_selection(line, col, side);
        } else if response.clicked() {
            t.clear_selection();
        }
    }
    if response.secondary_clicked() {
        match t.selected_text() {
            Some(text) => {
                out.copy = Some(text);
                t.clear_selection();
            }
            None => out.paste = true,
        }
    }
}

/// Programs that take the mouse get clicks, drags and the wheel; Shift selects text instead, as in
/// other terminals. False when the mouse is ours.
fn mouse_to_program(ui: &egui::Ui, t: &Terminal, response: &egui::Response, grid: &Grid, origin: Pos2, pointer: &mut Pointer) -> bool {
    let mode = t.mode();
    if !mode.intersects(TermMode::MOUSE_MODE) {
        pointer.let_go();
        return false;
    }
    if ui.input(|i| i.modifiers.shift) && !mouse::is_held(pointer) {
        return false;
    }
    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
        let rel = pos - origin;
        let inside = response.contains_pointer() && grid.contains(rel);
        if !inside && !mouse::is_held(pointer) {
            return true;
        }
        let bytes = ui.input(|i| mouse::reports(i, mode, grid.cell_at(rel), inside, grid.cell.y, pointer));
        if !bytes.is_empty() {
            t.write(bytes);
        }
    }
    true
}

/// The tab's background, for areas around the grid.
pub fn background(p: &Palette) -> Color32 {
    p.bg.color()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::{test::TermSize, Config, Term};
    use alacritty_terminal::vte::ansi::Processor;

    #[test]
    fn a_larger_shared_grid_keeps_its_last_cell_and_cursor() {
        let mut term = Term::new(Config::default(), &TermSize::new(160, 50), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"\x1b[50;160HX");
        let view = View { id: view_id("test"), focused: true, font_size: 14.0, matches: &[], current: None };
        for theme in [crate::theme::ThemeId::Ink, crate::theme::ThemeId::Paper] {
            let (rows, cursor) = snapshot(&term, crate::theme::palette(theme), &view);
            assert_eq!(rows[49][159].c, 'X');
            assert_eq!(cursor.map(|(line, col, _)| (line, col)), Some((49, 159)));
        }
    }

    #[test]
    fn fitted_text_and_mouse_agree_at_both_edges() {
        for pixels in [1.0, 1.25, 1.5, 2.0] {
            check_fit(pixels);
        }
    }

    fn check_fit(pixels: f32) {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(pixels);
        crate::ui::style::install_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            assert_eq!(ctx.pixels_per_point(), pixels);
            let room = Vec2::new(900.0, 540.0);
            for (cols, lines) in [(80, 24), (160, 24), (80, 60), (200, 60)] {
                let grid = Grid::fit(ctx, room, 14.0, cols, lines);
                let width = grid.cell.x * cols as f32;
                let height = grid.cell.y * lines as f32;
                assert!(width <= room.x && height <= room.y);
                if cols == 80 && lines == 24 {
                    assert_eq!(grid.size, 14.0);
                }
                let text = ctx.fonts(|f| f.layout_no_wrap("M".repeat(cols), mono(grid.size), Color32::WHITE));
                assert!((text.size().x - width).abs() < 1.0);
                assert_eq!(grid.cell_at(Vec2::new(-2.0, -2.0)), (0, 0));
                assert_eq!(grid.cell_at(Vec2::new(width - 0.1, height - 0.1)), (lines - 1, cols - 1));
                assert_eq!(grid.cell_at(room), (lines - 1, cols - 1));
                assert!(grid.contains(Vec2::new(width - 0.1, height - 0.1)));
                assert!(!grid.contains(room));
            }
        });
    }
}
