//! Notes placed and moved with the mouse on the shown plot, while their
//! section is open.
use super::plot_render::{MovedNote, NoteGrip, NotesPanel, NotesShown};
use crate::plot_view::{NotePlace, PlotNote, PlotNotes};
use eframe::egui;

/// The outline of a note the mouse is over or holds, seen on light and dark
/// figures alike.
const HELD: egui::Color32 = egui::Color32::from_rgb(30, 120, 220);

/// What the mouse does with a view's notes.
#[derive(Default)]
pub(super) struct NoteMouse {
    /// The view and the note whose position the next click gives.
    pub placing: Option<(u64, usize)>,
    dragging: Option<Dragging>,
}

struct Dragging {
    /// Where the held note is: its panel, and its place among those on it.
    panel: usize,
    note: usize,
    grip: NoteGrip,
    from: egui::Pos2,
}

pub(super) enum Outcome {
    /// The note being written has the position clicked.
    Put(usize, PlotNote),
    /// A note was dragged elsewhere.
    Moved(PlotNotes),
}

/// The plot's picture on the screen.
pub(super) struct Picture {
    pub min: egui::Pos2,
    /// Screen points to one of the pixels it was drawn at.
    pub scale: f32,
}

impl Picture {
    fn pixel(&self, at: egui::Pos2) -> (f64, f64) {
        let off = (at - self.min) / self.scale;
        (f64::from(off.x), f64::from(off.y))
    }

    fn point(&self, (x, y): (i32, i32)) -> egui::Pos2 {
        self.min + egui::vec2(x as f32, y as f32) * self.scale
    }

    fn area(&self, area: (i32, i32, i32, i32)) -> egui::Rect {
        egui::Rect::from_min_max(self.point((area.0, area.1)), self.point((area.2, area.3)))
    }
}

/// A note's position in words.
fn position(note: &PlotNote) -> String {
    match note.place {
        NotePlace::Data => format!("X {}\nY {}", note.x, note.y),
        NotePlace::Plot => format!("{}% across\n{}% down", note.x, note.y),
    }
}

/// Show a note's position beside the mouse, at once.
fn tell(ui: &egui::Ui, note: &PlotNote) {
    let id = ui.id().with("note position");
    egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), id, |ui| {
        ui.label(position(note));
    });
}

impl NoteMouse {
    /// Follow the mouse over the plot of `view`. `applied` are the notes as
    /// drawn, and `draft` those in the form; notes are dragged only while
    /// these are the same.
    pub fn follow(
        &mut self,
        ui: &mut egui::Ui,
        view: u64,
        picture: &Picture,
        shown: &NotesShown,
        (draft, applied): (&PlotNotes, &PlotNotes),
    ) -> Option<Outcome> {
        let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if escape {
            self.placing = None;
            self.dragging = None;
        }
        self.placing = self
            .placing
            .filter(|&(of, index)| of == view && index < draft.notes.len());
        if let Some((_, index)) = self.placing {
            self.dragging = None;
            let put = place(ui, picture, shown, &draft.notes[index]);
            if put.is_some() {
                self.placing = None;
            }
            return put.map(|note| Outcome::Put(index, note));
        }
        if draft != applied {
            self.dragging = None;
            return None;
        }
        self.drag(ui, picture, shown, applied).map(Outcome::Moved)
    }

    fn drag(
        &mut self,
        ui: &mut egui::Ui,
        picture: &Picture,
        shown: &NotesShown,
        applied: &PlotNotes,
    ) -> Option<PlotNotes> {
        let mut outcome = None;
        for (panel_at, panel) in shown.panels.iter().enumerate() {
            for (note_at, placed) in panel.notes.iter().enumerate() {
                let Some(note) = applied.notes.get(placed.index) else {
                    continue;
                };
                let mut grips = Vec::new();
                if !note.text.trim().is_empty() {
                    let area = picture.area(placed.text).expand(3.0);
                    grips.push((NoteGrip::Text, area));
                }
                if let Some(point) = placed.point.filter(|_| note.points()) {
                    let size = egui::Vec2::splat(16.0);
                    let area = egui::Rect::from_center_size(picture.point(point), size);
                    grips.push((NoteGrip::Point, area));
                }
                for (grip, area) in grips {
                    let id = ui
                        .id()
                        .with(("note", panel_at, note_at, grip == NoteGrip::Text));
                    let response = ui.interact(area, id, egui::Sense::drag());
                    if response.drag_started() {
                        let from = ui.input(|input| input.pointer.press_origin());
                        self.dragging = from.map(|from| Dragging {
                            panel: panel_at,
                            note: note_at,
                            grip,
                            from,
                        });
                    }
                    let held = self.dragging.as_ref().is_some_and(|held| {
                        (held.panel, held.note, held.grip) == (panel_at, note_at, grip)
                    });
                    if !held {
                        if response.hovered() && self.dragging.is_none() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                            let stroke = egui::Stroke::new(1.0_f32, HELD);
                            ui.painter()
                                .rect_stroke(area, 2.0, stroke, egui::StrokeKind::Outside);
                        }
                        continue;
                    }
                    let moved = self.moved(ui, picture, panel, note);
                    if response.dragged() {
                        if let Some(moved) = &moved {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            ghost(ui, picture, moved);
                            // An arrow's tip stays while its text moves.
                            if (&moved.note.x, &moved.note.y) != (&note.x, &note.y) {
                                tell(ui, &moved.note);
                            }
                        }
                    } else {
                        // Let go: a drag that changed nothing is no step.
                        self.dragging = None;
                        if let Some(moved) = moved.filter(|moved| moved.note != *note) {
                            let mut notes = applied.clone();
                            notes.notes[placed.index] = moved.note;
                            outcome = Some(notes);
                        }
                    }
                }
            }
        }
        // The plot was drawn again without the note that was held.
        if self.dragging.is_some() && !ui.input(|input| input.pointer.any_down()) {
            self.dragging = None;
        }
        outcome
    }

    /// The held note where the mouse is.
    fn moved(
        &self,
        ui: &egui::Ui,
        picture: &Picture,
        panel: &NotesPanel,
        note: &PlotNote,
    ) -> Option<MovedNote> {
        let held = self.dragging.as_ref()?;
        let at = ui.input(|input| input.pointer.latest_pos())?;
        let (from, to) = (picture.pixel(held.from), picture.pixel(at));
        let by = ((to.0 - from.0).round(), (to.1 - from.1).round());
        Some(panel.drag(note, panel.notes.get(held.note)?, held.grip, by))
    }
}

/// Give `note` the position clicked, showing it while the mouse is over a
/// panel.
fn place(
    ui: &mut egui::Ui,
    picture: &Picture,
    shown: &NotesShown,
    note: &PlotNote,
) -> Option<PlotNote> {
    for (index, panel) in shown.panels.iter().enumerate() {
        let area = picture.area((
            panel.x.pixels.start,
            panel.y.pixels.start,
            panel.x.pixels.end,
            panel.y.pixels.end,
        ));
        let id = ui.id().with(("place note", index));
        let response = ui
            .interact(area, id, egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        let at = response.hover_pos().or(response.interact_pointer_pos());
        let Some(at) = at.map(|at| picture.pixel(at)) else {
            continue;
        };
        let put = panel.put(note, at);
        if response.clicked() {
            return Some(put);
        }
        if response.hovered() {
            tell(ui, &put);
        }
    }
    None
}

/// Where the note being dragged would be.
fn ghost(ui: &egui::Ui, picture: &Picture, moved: &MovedNote) {
    let painter = ui.painter();
    let stroke = egui::Stroke::new(1.5_f32, HELD);
    let text = picture.area(moved.text).expand(3.0);
    if let Some(point) = moved.point {
        let point = picture.point(point);
        if moved.note.points() {
            painter.line_segment([text.center(), point], stroke);
        }
        painter.circle_stroke(point, 4.0, stroke);
    }
    painter.rect(
        text,
        2.0,
        HELD.gamma_multiply(0.25),
        stroke,
        egui::StrokeKind::Outside,
    );
}
