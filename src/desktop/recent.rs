//! The datasets and projects opened or saved lately, to open again from the
//! first screen or the menus.
use super::Desktop;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How many are kept, and how many the first screen lists.
const KEPT: usize = 10;
const LISTED: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RecentKind {
    Dataset,
    Project,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Recent {
    pub(super) kind: RecentKind,
    /// The dataset's file, or the project's folder.
    pub(super) path: PathBuf,
}

impl Recent {
    fn name(&self) -> String {
        let name = match self.kind {
            RecentKind::Dataset => self.path.file_stem(),
            RecentKind::Project => self.path.file_name(),
        };
        name.map_or_else(
            || self.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    fn about(&self) -> String {
        let kind = match self.kind {
            RecentKind::Dataset => "Dataset",
            RecentKind::Project => "Project",
        };
        match self.path.parent() {
            Some(folder) => format!("{kind} in {}", folder.display()),
            None => kind.to_owned(),
        }
    }
}

/// Put one at the top of the list, once.
fn note(list: &mut Vec<Recent>, recent: Recent) {
    list.retain(|other| *other != recent);
    list.insert(0, recent);
    list.truncate(KEPT);
}

impl Desktop {
    /// Remember that a dataset or project was opened or saved. The settings
    /// file is written at the next frame.
    pub(super) fn note_recent(&mut self, kind: RecentKind, path: &Path) {
        let Ok(path) = std::path::absolute(path) else {
            return;
        };
        let recent = Recent { kind, path };
        if self.app_settings.recent.first() != Some(&recent) {
            note(&mut self.app_settings.recent, recent);
            self.recent_changed = true;
        }
    }

    pub(super) fn save_recent(&mut self) {
        if std::mem::take(&mut self.recent_changed) {
            if let Err(error) = self.app_settings.save() {
                self.show_error(error);
            }
        }
    }

    fn open_recent(&mut self, ctx: &egui::Context, recent: &Recent) {
        if !recent.path.exists() {
            self.show_error(anyhow::anyhow!(
                "{} was not found. It may have been moved or renamed, or be on a drive that is \
                 not connected",
                recent.path.display()
            ));
            return;
        }
        match recent.kind {
            RecentKind::Dataset => self.open_dataset_file(ctx, &recent.path, false),
            RecentKind::Project => self.open_project(ctx, &recent.path),
        }
    }

    pub(super) fn has_recent(&self) -> bool {
        !self.app_settings.recent.is_empty()
    }

    /// The last few on the first screen, each with a button to open it and
    /// one to leave it out of the list.
    pub(super) fn recent_rows(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32) {
        let mut open = None;
        let mut forget = None;
        for (index, recent) in self.app_settings.recent.iter().take(LISTED).enumerate() {
            let path = recent.path.display().to_string();
            ui.allocate_ui_with_layout(
                egui::vec2(width, 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    let button = egui::Button::new(recent.name()).truncate();
                    if ui
                        .add_sized([190.0, 28.0], button)
                        .on_hover_text(&path)
                        .clicked()
                    {
                        open = Some(recent.clone());
                    }
                    let about = egui::RichText::new(recent.about()).weak();
                    let room = ui.available_width() - 30.0;
                    ui.allocate_ui_with_layout(
                        egui::vec2(room, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(room);
                            ui.add(egui::Label::new(about).truncate())
                                .on_hover_text(&path);
                        },
                    );
                    if ui
                        .add(egui::Button::new("×").small().frame(false))
                        .on_hover_text("Leave out of this list. The file stays where it is.")
                        .clicked()
                    {
                        forget = Some(index);
                    }
                },
            );
        }
        if let Some(index) = forget {
            self.app_settings.recent.remove(index);
            self.recent_changed = true;
        }
        if let Some(recent) = open {
            self.open_recent(ctx, &recent);
        }
    }

    /// The menu of recent datasets, or of recent projects.
    pub(super) fn recent_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, kind: RecentKind) {
        let of_kind = |recent: &&Recent| recent.kind == kind;
        let any = self
            .app_settings
            .recent
            .iter()
            .any(|recent| of_kind(&recent));
        let mut open = None;
        let mut clear = false;
        ui.add_enabled_ui(any && self.job.is_none(), |ui| {
            ui.menu_button("Open recent", |ui| {
                for recent in self.app_settings.recent.iter().filter(of_kind) {
                    if ui
                        .button(recent.name())
                        .on_hover_text(recent.path.display().to_string())
                        .clicked()
                    {
                        open = Some(recent.clone());
                        ui.close_menu();
                    }
                }
                ui.separator();
                if ui.button("Clear this list").clicked() {
                    clear = true;
                    ui.close_menu();
                }
            });
        });
        if clear {
            self.app_settings
                .recent
                .retain(|recent| recent.kind != kind);
            self.recent_changed = true;
        }
        if let Some(recent) = open {
            self.open_recent(ctx, &recent);
        }
    }
}

/// The window as last left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct WindowSettings {
    /// Its size when not maximized, in the system's points; none yet at 0.
    pub width: u16,
    pub height: u16,
    pub maximized: bool,
}

impl WindowSettings {
    /// The size the window opens at the first time, and the least it can have.
    const FIRST: [f32; 2] = [1260.0, 800.0];
    pub const LEAST: [f32; 2] = [870.0, 560.0];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The size to open at.
    pub fn size(&self) -> [f32; 2] {
        if self.width == 0 || self.height == 0 {
            return Self::FIRST;
        }
        [
            f32::from(self.width).max(Self::LEAST[0]),
            f32::from(self.height).max(Self::LEAST[1]),
        ]
    }

    /// Take the window's state from the frame drawn.
    pub fn follow(&mut self, ctx: &egui::Context) {
        let (size, minimized, filled, maximized) = ctx.input(|input| {
            let window = input.viewport();
            let maximized = window.maximized.unwrap_or(false);
            (
                input.screen_rect().size(),
                window.minimized.unwrap_or(false),
                maximized || window.fullscreen.unwrap_or(false),
                maximized,
            )
        });
        // The size in points of the system, not of the app's zoom.
        self.note(size * ctx.zoom_factor(), minimized, filled, maximized);
    }

    fn note(&mut self, size: egui::Vec2, minimized: bool, filled: bool, maximized: bool) {
        // A minimized window has no size; a maximized one keeps the size it
        // goes back to.
        if minimized || size.x < 1.0 || size.y < 1.0 {
            return;
        }
        self.maximized = maximized;
        if !filled {
            let points = |length: f32| length.round().clamp(0.0, f32::from(u16::MAX)) as u16;
            self.width = points(size.x);
            self.height = points(size.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::app_settings::AppSettings;
    use super::*;
    use anyhow::Result;

    fn dataset(name: &str) -> Recent {
        Recent {
            kind: RecentKind::Dataset,
            path: PathBuf::from(name),
        }
    }

    #[test]
    fn the_latest_comes_first_and_only_once() {
        let mut list = Vec::new();
        for index in 0..KEPT + 3 {
            note(&mut list, dataset(&format!("{index}.swb")));
        }
        assert_eq!(list.len(), KEPT);
        note(&mut list, dataset("5.swb"));
        assert_eq!(list.len(), KEPT);
        assert_eq!(list[0].name(), "5");
        assert_eq!(list[1].name(), "12");
        // A project of the same path is another entry.
        let project = Recent {
            kind: RecentKind::Project,
            path: "5.swb".into(),
        };
        assert_eq!(project.name(), "5.swb");
        note(&mut list, project);
        assert_eq!(list[1].name(), "5");
    }

    #[test]
    fn recent_ones_and_the_window_are_kept_with_the_settings() -> Result<()> {
        let mut settings = AppSettings::default();
        settings.recent.push(dataset("/data/trial.swb"));
        settings.window = WindowSettings {
            width: 1500,
            height: 900,
            maximized: true,
        };
        let text = toml::to_string(&settings)?;
        assert_eq!(toml::from_str::<AppSettings>(&text)?, settings);
        Ok(())
    }

    #[test]
    fn opening_and_saving_a_dataset_puts_it_in_the_list() -> Result<()> {
        let mut app = Desktop::default();
        app.note_recent(RecentKind::Dataset, Path::new("/data/trial.swb"));
        assert!(app.recent_changed && app.has_recent());
        // Saving it again changes nothing.
        app.recent_changed = false;
        app.note_recent(RecentKind::Dataset, Path::new("/data/trial.swb"));
        assert!(!app.recent_changed);
        app.note_recent(RecentKind::Project, Path::new("/data/study"));
        let names: Vec<_> = app.app_settings.recent.iter().map(Recent::name).collect();
        assert_eq!(names, ["study", "trial"]);
        // One that is gone is named, and stays in the list.
        let gone = dataset("/no/such/trial.swb");
        app.open_recent(&egui::Context::default(), &gone);
        assert!(app.error && app.job.is_none(), "{}", app.status);
        assert!(app.status.contains("trial.swb"));
        assert_eq!(app.app_settings.recent.len(), 2);
        Ok(())
    }

    #[test]
    fn the_window_opens_as_it_was_left() {
        let mut window = WindowSettings::default();
        assert_eq!(window.size(), WindowSettings::FIRST);
        window.note(egui::vec2(1400.4, 850.0), false, false, false);
        assert_eq!(window.size(), [1400.0, 850.0]);
        // Maximized, it keeps the size to go back to; minimized, everything.
        window.note(egui::vec2(2560.0, 1400.0), false, true, true);
        assert!(window.maximized);
        assert_eq!(window.size(), [1400.0, 850.0]);
        window.note(egui::Vec2::ZERO, true, false, false);
        assert!(window.maximized);
        // A size smaller than the window can have, such as from an edited
        // file, is not used.
        window.note(egui::vec2(300.0, 200.0), false, false, false);
        assert_eq!(window.size(), WindowSettings::LEAST);
    }
}
