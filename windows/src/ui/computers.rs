//! Settings → Computers: the computers this PC sends tasks to (`agterm-remote`).

use crate::remote::computers;
use crate::teams::links::Computer;
use crate::theme::Palette;
use agterm_worker::config::Pairing;
use eframe::egui::{self, RichText, Ui};
use std::path::PathBuf;

pub struct Computers {
    file: PathBuf,
    list: Vec<Pairing>,
    code: String,
    error: Option<String>,
    /// Added to or removed from since `take_changed`.
    changed: bool,
}

impl Computers {
    pub fn load(file: PathBuf) -> Computers {
        Computers { list: computers::load(&file), file, code: String::new(), error: None, changed: false }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn apply(&mut self, result: Result<Vec<Pairing>, String>) {
        match result {
            Ok(list) => {
                self.list = list;
                self.changed = true;
                self.code.clear();
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn add(&mut self, code: &str) {
        self.apply(computers::add(&self.file, code));
    }

    /// Whether a computer of that name is here with another code.
    pub fn is_known_differently(&self, new: &Pairing) -> bool {
        self.list.iter().any(|c| c.name.eq_ignore_ascii_case(&new.name) && c.secret != new.secret)
    }

    pub fn names(&self) -> Vec<String> {
        self.list.iter().map(|c| c.name.clone()).collect()
    }

    /// The list, your signed-in computers that could join it (`connect` is the one clicked) and the
    /// row to add one; what went wrong, if anything did.
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, others: &[Computer], connect: &mut Option<Computer>) -> Option<String> {
        let mut removed = None;
        for (i, computer) in self.list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(&computer.name);
                let kind = if computers::is_windows(computer) { "Windows PC" } else { "Mac" };
                ui.label(RichText::new(if i == 0 && self.list.len() > 1 { format!("{kind}, used by default") } else { kind.into() }).color(p.fg2()));
                if ui.button("Remove").clicked() {
                    removed = Some(computer.name.clone());
                }
            });
        }
        for computer in others {
            ui.horizontal(|ui| {
                ui.label(&computer.name);
                let kind = if computer.system == "windows" { "Windows PC" } else { "Mac" };
                ui.label(RichText::new(format!("{kind}, signed in to your account")).color(p.fg2()));
                if ui.button("Connect…").clicked() {
                    *connect = Some(computer.clone());
                }
            });
        }
        if let Some(name) = removed {
            self.apply(computers::remove(&self.file, &name));
        }
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.code).password(true).desired_width(300.0).background_color(p.chrome().color());
            let edit = ui.add(field.hint_text(RichText::new("Pairing code from the other computer").color(p.fg3())));
            let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let clicked = ui.add_enabled(!self.code.trim().is_empty(), egui::Button::new("Add")).clicked();
            if clicked || (entered && !self.code.trim().is_empty()) {
                let code = self.code.clone();
                self.add(&code);
            }
        });
        self.error.clone()
    }
}
