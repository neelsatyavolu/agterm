//! Files dropped on the window and images pasted into it, both given to the agent as paths. As the
//! Mac app does: an agent can open a path, and Claude Code and Codex attach an image from one.

use egui::{Event, Key};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Drops {
    /// The V being held arrived as a key or a paste.
    seen: bool,
}

impl Drops {
    /// This frame's dropped files, or the clipboard's image when Ctrl+V found no text in it.
    pub fn take(&mut self, ctx: &egui::Context, images: &Path) -> Vec<PathBuf> {
        let (dropped, pasted) = ctx.input(|i| {
            let files: Vec<PathBuf> = i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect();
            (files, self.image_was_pasted(&i.events))
        });
        if !dropped.is_empty() || !pasted {
            return dropped;
        }
        save_image(images).into_iter().collect()
    }

    /// egui drops a Ctrl+V when the clipboard has no text: only V's release arrives.
    fn image_was_pasted(&mut self, events: &[Event]) -> bool {
        let mut pasted = false;
        for event in events {
            match event {
                Event::Paste(_) | Event::Key { key: Key::V, pressed: true, .. } => self.seen = true,
                Event::Key { key: Key::V, pressed: false, .. } => pasted |= !std::mem::take(&mut self.seen),
                _ => {}
            }
        }
        pasted
    }
}

/// The clipboard's image as a PNG in `dir`; None when it has none.
fn save_image(dir: &Path) -> Option<PathBuf> {
    let image = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let path = dir.join(format!("pasted-{}.png", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir).ok()?;
    image::save_buffer(&path, &image.bytes, image.width as u32, image.height as u32, image::ExtendedColorType::Rgba8).ok()?;
    Some(path)
}

/// Paths as you'd type them in the tab's shell, with a space after.
pub fn typed(paths: &[PathBuf], wsl: bool) -> String {
    let one = |path: &PathBuf| {
        let text = if wsl { crate::paths::to_wsl_path(path) } else { None }.unwrap_or_else(|| path.to_string_lossy().into_owned());
        let plain = text.chars().all(|c| c.is_alphanumeric() || "/\\:._-~+@".contains(c));
        match (plain, wsl || cfg!(unix)) {
            (true, _) => text,
            (false, true) => format!("'{}'", text.replace('\'', r"'\''")),
            // A Windows file name can't have a double quote in it.
            (false, false) => format!("\"{text}\""),
        }
    };
    paths.iter().map(|p| one(p) + " ").collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(pressed: bool) -> Event {
        Event::Key { key: Key::V, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn only_a_paste_without_text_is_an_image() {
        let mut drops = Drops::default();
        assert!(!drops.image_was_pasted(&[v(true)]) && !drops.image_was_pasted(&[v(false)]), "typing a v");
        assert!(!drops.image_was_pasted(&[Event::Paste("text".into()), v(false)]));
        assert!(drops.image_was_pasted(&[v(false)]));
    }

    #[test]
    fn quotes_paths_for_the_shell() {
        assert_eq!(typed(&[PathBuf::from(r"C:\Users\n\a b.png")], true), "'/mnt/c/Users/n/a b.png' ");
        assert_eq!(typed(&[PathBuf::from("/a/b.txt"), PathBuf::from("/c.md")], false), "/a/b.txt /c.md ");
    }
}
