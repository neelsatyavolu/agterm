//! Icons drawn with lines, so they look the same whatever fonts a PC has.

use crate::theme::Palette;
use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Plus,
    Close,
    ChevronDown,
    ChevronUp,
    Settings,
    Panel,
    Refresh,
    Chat,
}

pub fn draw(painter: &Painter, icon: Icon, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let at = |x: f32, y: f32| center + Vec2::new(x, y);
    let line = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), stroke));
    };
    match icon {
        Icon::Plus => {
            line(&[(-5.5, 0.0), (5.5, 0.0)]);
            line(&[(0.0, -5.5), (0.0, 5.5)]);
        }
        Icon::Close => {
            line(&[(-3.5, -3.5), (3.5, 3.5)]);
            line(&[(-3.5, 3.5), (3.5, -3.5)]);
        }
        Icon::ChevronDown => line(&[(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)]),
        Icon::ChevronUp => line(&[(-4.0, 2.0), (0.0, -2.0), (4.0, 2.0)]),
        Icon::Settings => {
            for (y, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
                line(&[(-7.0, y), (knob - 2.4, y)]);
                line(&[(knob + 2.4, y), (7.0, y)]);
                painter.circle_stroke(at(knob, y), 2.4, stroke);
            }
        }
        Icon::Panel => {
            painter.rect_stroke(Rect::from_center_size(center, Vec2::new(14.0, 11.0)), 2.0, stroke, StrokeKind::Middle);
            line(&[(2.0, -5.5), (2.0, 5.5)]);
        }
        Icon::Chat => line(&[(-6.5, -5.0), (6.5, -5.0), (6.5, 3.0), (-1.0, 3.0), (-4.0, 6.0), (-4.0, 3.0), (-6.5, 3.0), (-6.5, -5.0)]),
        Icon::Refresh => {
            let arc: Vec<(f32, f32)> = (0..=20).map(|i| {
                let a = -0.6 + i as f32 / 20.0 * 5.2;
                (5.0 * a.cos(), 5.0 * a.sin())
            }).collect();
            line(&arc);
            line(&[(1.2, -3.4), (4.4, -2.6), (5.2, -5.8)]);
        }
    }
}

/// An icon with a hover background; `on` keeps it lit.
pub fn button(ui: &mut Ui, rect: Rect, icon: Icon, p: &Palette, on: bool, tip: &str) -> Response {
    let response = ui.interact(rect, ui.id().with(("icon", tip)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() || on {
        ui.painter().rect_filled(rect, 4.0, p.fg.over(p.chrome(), if response.hovered() { 0.09 } else { 0.06 }));
    }
    draw(ui.painter(), icon, rect.center(), if on { p.accent.color() } else if response.hovered() { p.fg.color() } else { p.fg2() });
    response.on_hover_text(tip)
}
