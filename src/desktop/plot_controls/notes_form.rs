//! The Notes section: text on the plot, at a data position or anywhere.
use super::super::plot_render::{NoteDrawn, PanelValues};
use super::style_editor::{self, AutoText};
use crate::plot_view::{NotePlace, NoteSide, PlotNote, PlotNotes};
use crate::table_view::heading;
use eframe::egui;

/// What the plot shows, to say what became of its notes and offer choices.
pub(super) struct Shown<'a> {
    pub time_x: bool,
    pub drawn: &'a [NoteDrawn],
    pub panels: &'a [PanelValues],
    /// Whether the plot is there to click on.
    pub can_place: bool,
    /// A note's automatic font, size and colour.
    pub text: AutoText,
}

/// Why a note is missing from the plot, or from some of its panels.
fn missing(drawn: &NoteDrawn) -> Option<String> {
    let problem = drawn.problem.as_ref()?;
    Some(match drawn.shown {
        0 => format!("Not drawn: {problem}."),
        shown => format!(
            "Drawn on {shown} of {} panels; on the others {problem}.",
            drawn.panels
        ),
    })
}

/// The corners, as far across and down in percent.
const CORNERS: [(&str, &str, &str); 4] = [
    ("Top left", "0", "0"),
    ("Top right", "100", "0"),
    ("Bottom left", "0", "100"),
    ("Bottom right", "100", "100"),
];

pub(super) fn controls(
    ui: &mut egui::Ui,
    shown: &Shown<'_>,
    applied: &PlotNotes,
    notes: &mut PlotNotes,
    // The note that the next click on the plot places.
    placing: &mut Option<usize>,
) {
    if !applied.notes.is_empty() && shown.can_place {
        ui.weak(if notes == applied {
            "Drag a note on the plot to move it. With an arrow, its text and its tip move apart."
        } else {
            "Apply or discard the changes to drag notes on the plot."
        });
    }
    let mut remove = None;
    for (index, note) in notes.notes.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Note {}", index + 1));
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
            });
            note_controls(ui, shown, note);
            let waiting = *placing == Some(index);
            ui.horizontal_wrapped(|ui| {
                let button = egui::Button::new("Place on the plot").selected(waiting);
                let button = ui
                    .add_enabled(shown.can_place, button)
                    .on_hover_text("Then click on the plot to fill in the position")
                    .on_disabled_hover_text("Show the plot to click on it");
                if button.clicked() {
                    *placing = (!waiting).then_some(index);
                }
                if waiting {
                    ui.weak("Click on the plot, or press Esc.");
                }
            });
            // Only of a note as it is drawn, not one being changed.
            let drawn = shown
                .drawn
                .get(index)
                .filter(|_| applied.notes.get(index) == Some(note));
            if let Some(problem) = drawn.and_then(missing) {
                ui.colored_label(ui.visuals().warn_fg_color, problem);
            }
            ui.separator();
        });
    }
    if let Some(index) = remove {
        notes.notes.remove(index);
        *placing = None;
    }
    if ui.button("Add note").clicked() {
        notes.notes.push(PlotNote::default());
    }
}

fn note_controls(ui: &mut egui::Ui, shown: &Shown<'_>, note: &mut PlotNote) {
    let width = (ui.available_width() - 80.0).max(80.0);
    ui.add(
        egui::TextEdit::singleline(&mut note.text)
            .hint_text("Text")
            .desired_width(f32::INFINITY),
    )
    .on_hover_text(style_editor::ESCAPES);
    let before = note.place;
    ui.horizontal_wrapped(|ui| {
        for (&place, help) in NotePlace::ALL.iter().zip([
            "The note keeps to its place in the data when the axes change",
            "The note keeps to its place on the plot, whatever the data are",
        ]) {
            ui.radio_value(&mut note.place, place, place.label())
                .on_hover_text(help);
        }
    });
    if note.place != before {
        // A value along an axis is no percentage, nor the other way round.
        let start = match note.place {
            NotePlace::Data => ["", ""],
            NotePlace::Plot => ["100", "0"],
        };
        [note.x, note.y] = start.map(str::to_owned);
    }
    let on_plot = note.place == NotePlace::Plot;
    if on_plot {
        ui.horizontal_wrapped(|ui| {
            for (name, x, y) in CORNERS {
                let chosen = note.x.trim() == x && note.y.trim() == y;
                if ui.selectable_label(chosen, name).clicked() {
                    (note.x, note.y) = (x.to_owned(), y.to_owned());
                }
            }
        });
    }
    egui::Grid::new("note_position")
        .num_columns(2)
        .show(ui, |ui| {
            let rows = if on_plot {
                [
                    ("Across %", "0 left, 100 right", ""),
                    ("Down %", "0 top, 100 bottom", ""),
                ]
            } else {
                let x = if shown.time_x {
                    "2026-03-01 19:00"
                } else {
                    "15"
                };
                let help = "As the axis writes it: a number, a date and time, a clock time or a \
                            category's name";
                [("X", x, help), ("Y", "150", help)]
            };
            for ((label, hint, help), value) in rows.into_iter().zip([&mut note.x, &mut note.y]) {
                ui.label(label);
                let field = ui.add(
                    egui::TextEdit::singleline(value)
                        .hint_text(hint)
                        .desired_width(width),
                );
                if !help.is_empty() {
                    field.on_hover_text(help);
                }
                ui.end_row();
            }
            if !on_plot {
                ui.label("Text goes");
                egui::ComboBox::from_id_salt("note_side")
                    .selected_text(match note.offset {
                        Some(_) => "Where dragged",
                        None => note.side.label(),
                    })
                    .show_ui(ui, |ui| {
                        for &side in NoteSide::ALL {
                            let chosen = note.offset.is_none() && note.side == side;
                            if ui.selectable_label(chosen, side.label()).clicked() {
                                note.side = side;
                                note.offset = None;
                            }
                        }
                    });
                ui.end_row();
                if note.offset.is_some() || note.side != NoteSide::Over {
                    ui.label("Distance");
                    ui.horizontal(|ui| {
                        if note.offset.is_none() {
                            let mut gap = note.gap();
                            let range = 0..=PlotNote::MAX_DISTANCE;
                            let field = egui::DragValue::new(&mut gap).range(range).suffix(" px");
                            if ui.add(field).changed() {
                                note.distance = Some(gap);
                            }
                        } else {
                            ui.weak("As dragged");
                        }
                        ui.checkbox(&mut note.arrow, "Arrow")
                            .on_hover_text("From the text to its position in the data");
                    });
                    ui.end_row();
                }
            }
            for (field, values) in shown.panels {
                panel_row(ui, field, values, note);
            }
        });
    // A choice of a column that makes no panels now is kept until removed.
    let gone: Vec<String> = note
        .panel
        .keys()
        .filter(|field| !shown.panels.iter().any(|(known, _)| known == *field))
        .cloned()
        .collect();
    for field in gone {
        ui.horizontal(|ui| {
            ui.weak(format!("Only on some panels by {}", heading(&field)));
            if ui.small_button("On all").clicked() {
                note.panel.remove(&field);
            }
        });
    }
    ui.checkbox(&mut note.backing, "Light background")
        .on_hover_text("Behind the text, so that lines and points do not run through it");
    egui::CollapsingHeader::new("Text look")
        .id_salt("note_look")
        .show(ui, |ui| {
            egui::Grid::new("note_text").num_columns(2).show(ui, |ui| {
                style_editor::text_rows(ui, &mut note.look, shown.text);
            });
        });
}

/// Which panels the note is on, by one of the columns that make them.
fn panel_row(
    ui: &mut egui::Ui,
    field: &str,
    values: &[(serde_json::Value, String)],
    note: &mut PlotNote,
) {
    let chosen = note.panel.get(field).cloned();
    let text = match &chosen {
        None => "All panels",
        Some(chosen) => values
            .iter()
            .find(|(value, _)| value == chosen)
            .map_or("A value not shown", |(_, label)| label),
    };
    ui.add(egui::Label::new(heading(field)).truncate())
        .on_hover_text(format!("Which panels by {} have the note", heading(field)));
    egui::ComboBox::from_id_salt(("note_panel", field))
        .selected_text(text)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(chosen.is_none(), "All panels")
                .clicked()
            {
                note.panel.remove(field);
            }
            for (value, label) in values {
                if ui
                    .selectable_label(chosen.as_ref() == Some(value), label)
                    .clicked()
                {
                    note.panel.insert(field.to_owned(), value.clone());
                }
            }
        });
    ui.end_row();
}
