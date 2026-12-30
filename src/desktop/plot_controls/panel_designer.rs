//! The **Design panels** window: how many columns a panel grid has, the
//! order its panels (and any blank cells) fill it in, and their titles; or
//! the order and titles of the columns and rows of panels laid out by them.
use super::super::plot_render::{auto_panel_columns, LayoutSpace, PanelKeys};
use crate::plot_view::{arrange_panels, typed_title, PanelGrid, PanelKey, PanelRef, PlotPanel};
use eframe::egui;

/// A panel in the designed grid, with the title typed for it (empty for
/// its own).
#[derive(Clone, Debug, PartialEq)]
struct Designed {
    key: PanelKey,
    title: String,
}

/// Cards to put in order and give titles: a plot's panels, or the columns
/// or rows of a grid of panels.
struct Cards {
    /// Each cell's card, or None for a blank cell.
    cells: Vec<Option<Designed>>,
    /// The cards the plot has, in sorted order.
    keys: Vec<PanelKey>,
    /// Those the design names that the plot does not show now, such as a
    /// site a filter hides, with their places in the design: kept, so each
    /// gets its title and place back when it returns.
    hidden: Vec<(usize, PanelRef)>,
}

pub(in crate::desktop) struct PanelDesigner {
    automatic: bool,
    columns: u32,
    /// The panels, or the columns of a grid of panels.
    cards: Cards,
    /// The rows of a grid of panels.
    rows: Option<Cards>,
    /// The room the plot's panels were last laid out in, so automatic
    /// columns preview as the drawing makes them.
    space: Option<LayoutSpace>,
}

pub(in crate::desktop) enum Outcome {
    Apply(PlotPanel),
    Cancel,
}

/// The size of a panel's card in the window's grid.
const CARD: egui::Vec2 = egui::vec2(170.0, 70.0);

impl Cards {
    fn new(keys: Vec<PanelKey>, order: &[Option<PanelRef>]) -> Self {
        let cells = arrange_panels(&keys, order)
            .into_iter()
            .map(|cell| {
                cell.map(|index| Designed {
                    key: keys[index].clone(),
                    title: typed_title(order, &keys[index])
                        .unwrap_or_default()
                        .to_owned(),
                })
            })
            .collect();
        let hidden = order
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                entry
                    .as_ref()
                    .filter(|reference| !keys.iter().any(|key| reference.names_any(key)))
                    .map(|reference| (index, reference.clone()))
            })
            .collect();
        Self {
            cells,
            keys,
            hidden,
        }
    }

    /// The order designed: blank cells at the end are dropped, and the sorted
    /// order without blanks or typed titles is no order, as a plot without a
    /// design has.
    fn order(&self) -> Vec<Option<PanelRef>> {
        let mut order: Vec<Option<PanelRef>> = self
            .cells
            .iter()
            .map(|cell| {
                cell.as_ref().map(|designed| {
                    let title = designed.title.trim();
                    PanelRef::Values {
                        values: designed.key.values.clone(),
                        title: (!title.is_empty() && title != designed.key.title)
                            .then(|| title.to_owned()),
                    }
                })
            })
            .collect();
        // Panels not shown now keep their places in the design.
        for (index, reference) in &self.hidden {
            order.insert((*index).min(order.len()), Some(reference.clone()));
        }
        while order.last() == Some(&None) {
            order.pop();
        }
        let sorted = order.len() == self.keys.len()
            && order.iter().zip(&self.keys).all(|(cell, key)| {
                matches!(cell, Some(PanelRef::Values { values, title: None }) if *values == key.values)
            });
        if sorted {
            order.clear();
        }
        order
    }
    /// Move a cell to another position, shifting those between.
    fn move_cell(&mut self, from: usize, to: usize) {
        if from < self.cells.len() && from != to {
            let cell = self.cells.remove(from);
            self.cells.insert(to.min(self.cells.len()), cell);
        }
    }

    /// Sorted order, without blank cells; typed titles stay.
    fn reset(&mut self) {
        let titles: Vec<(PanelKey, String)> = self
            .cells
            .iter()
            .flatten()
            .map(|designed| (designed.key.clone(), designed.title.clone()))
            .collect();
        self.cells = self
            .keys
            .iter()
            .map(|key| {
                Some(Designed {
                    key: key.clone(),
                    title: titles
                        .iter()
                        .find(|(known, _)| known == key)
                        .map(|(_, title)| title.clone())
                        .unwrap_or_default(),
                })
            })
            .collect();
    }

    /// Show the cards, `columns` in a row, to drag, move and give titles.
    /// `what` each of them is.
    fn show(&mut self, ui: &mut egui::Ui, id: &str, columns: usize, what: &str) {
        let height = if what == "panel" { 0.6 } else { 0.3 };
        let mut moved = None;
        let mut removed = None;
        let last = self.cells.len().saturating_sub(1);
        egui::ScrollArea::both()
            .id_salt(("panel_design_scroll", id))
            .max_height(ui.ctx().screen_rect().height() * height)
            .max_width(ui.ctx().screen_rect().width() * 0.8)
            .show(ui, |ui| {
                egui::Grid::new(("panel_design_grid", id))
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for (position, cell) in self.cells.iter_mut().enumerate() {
                            let card = ui.scope(|ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.set_min_size(CARD);
                                    ui.set_max_width(CARD.x);
                                    ui.vertical(|ui| {
                                        let source = egui::Id::new(("panel_cell", id, position));
                                        let name = cell
                                            .as_ref()
                                            .map_or("Blank", |designed| designed.key.title.as_str())
                                            .to_owned();
                                        ui.dnd_drag_source(
                                            source,
                                            (id.to_owned(), position),
                                            |ui| {
                                                let text = if cell.is_some() {
                                                    egui::RichText::new(&name)
                                                } else {
                                                    egui::RichText::new(&name).weak()
                                                };
                                                ui.add(egui::Label::new(text).truncate());
                                            },
                                        )
                                        .response
                                        .on_hover_text(&name);
                                        if let Some(designed) = cell {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut designed.title)
                                                    .hint_text("Title")
                                                    .desired_width(CARD.x - 12.0),
                                            )
                                            .on_hover_text(format!(
                                                "A title for this {what}, in place of its \
                                                         own; leave empty to keep its own. \\n \
                                                         starts a new line."
                                            ));
                                        }
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    position > 0,
                                                    egui::Button::new("◀").small(),
                                                )
                                                .on_hover_text("Earlier")
                                                .clicked()
                                            {
                                                moved = Some((position, position - 1));
                                            }
                                            if ui
                                                .add_enabled(
                                                    position < last,
                                                    egui::Button::new("▶").small(),
                                                )
                                                .on_hover_text("Later")
                                                .clicked()
                                            {
                                                moved = Some((position, position + 1));
                                            }
                                            if cell.is_none()
                                                && ui
                                                    .small_button("×")
                                                    .on_hover_text("Remove this blank cell")
                                                    .clicked()
                                            {
                                                removed = Some(position);
                                            }
                                        });
                                    });
                                });
                            });
                            let response = card.response;
                            // A column is not dropped among the rows.
                            let own = |payload: &std::sync::Arc<(String, usize)>| payload.0 == id;
                            if response
                                .dnd_hover_payload()
                                .is_some_and(|payload| own(&payload))
                            {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    4.0,
                                    ui.visuals().selection.stroke,
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if let Some(from) = response.dnd_release_payload().filter(own) {
                                moved = Some((from.1, position));
                            }
                            if (position + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
        if let Some((from, to)) = moved {
            self.move_cell(from, to);
        }
        if let Some(position) = removed {
            self.cells.remove(position);
        }
    }
}

impl PanelDesigner {
    /// Start from the applied panel settings, for a plot with these panels,
    /// last drawn in `space`.
    pub fn new(panel: &PlotPanel, keys: PanelKeys, space: Option<LayoutSpace>) -> Self {
        let design = panel.grid.clone().unwrap_or_default();
        let (cards, rows) = match keys {
            PanelKeys::InOrder(keys) => (Cards::new(keys, &panel.order), None),
            PanelKeys::Grid { columns, rows } => (
                Cards::new(columns, &design.column_order),
                Some(Cards::new(rows, &design.row_order)),
            ),
        };
        let mut designer = Self {
            automatic: panel.columns.is_none(),
            columns: 1,
            cards,
            rows,
            space,
        };
        designer.columns = panel
            .columns
            .unwrap_or_else(|| designer.preview_columns() as u32);
        designer
    }

    /// Columns for a grid about as wide as it is tall, when the plot has
    /// not been drawn yet.
    fn square_columns(count: usize) -> u32 {
        ((count.max(1) as f64).sqrt().ceil() as u32).clamp(1, PlotPanel::MAX_COLUMNS)
    }

    /// The panel settings designed here, keeping `panel`'s variables.
    pub fn settings(&self, panel: &PlotPanel) -> PlotPanel {
        if let Some(rows) = &self.rows {
            let design = panel.grid.clone().unwrap_or_default();
            return PlotPanel {
                grid: Some(PanelGrid {
                    column_order: self.cards.order(),
                    row_order: rows.order(),
                    ..design
                }),
                ..panel.clone()
            };
        }
        PlotPanel {
            columns: (!self.automatic).then_some(self.columns),
            order: self.cards.order(),
            ..panel.clone()
        }
    }

    /// Columns the preview shows: the chosen number, or for automatic
    /// columns those the drawing chooses in the room it had (a square grid
    /// before the plot is drawn).
    fn preview_columns(&self) -> usize {
        let count = self.cards.cells.len().max(1);
        let columns = if self.automatic {
            self.space
                .and_then(|space| auto_panel_columns(count, space))
                .unwrap_or(Self::square_columns(count) as usize)
        } else {
            self.columns as usize
        };
        columns.clamp(1, count)
    }

    /// The window's Apply and Cancel.
    fn finish(&self, ui: &mut egui::Ui, applied: &PlotPanel) -> Option<Outcome> {
        ui.separator();
        let designed = self.settings(applied);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(designed != *applied, egui::Button::new("Apply"))
                .clicked()
            {
                return Some(Outcome::Apply(designed));
            }
            ui.button("Cancel").clicked().then_some(Outcome::Cancel)
        })
        .inner
    }

    /// Show the window. Returns what to do once Apply or Cancel is pressed.
    pub fn show(&mut self, ctx: &egui::Context, applied: &PlotPanel) -> Option<Outcome> {
        let modal = egui::Modal::new(egui::Id::new("panel_designer")).show(ctx, |ui| {
            ui.heading("Design panels");
            if let Some(rows) = &mut self.rows {
                let hint = |ui: &mut egui::Ui, text: &str| ui.weak(text);
                hint(
                    ui,
                    "Drag a card by its name, or use ◀ ▶, to change its place. Type a title to \
                     replace its own.",
                );
                for (name, what, cards) in [
                    ("Columns, from left to right", "column", &mut self.cards),
                    ("Rows, from top to bottom", "row", rows),
                ] {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(name);
                        if ui
                            .small_button("Reset order")
                            .on_hover_text("Sorted order; typed titles stay")
                            .clicked()
                        {
                            cards.reset();
                        }
                    });
                    let count = cards.cells.len();
                    cards.show(ui, what, count, what);
                }
                return self.finish(ui, applied);
            }
            ui.horizontal(|ui| {
                ui.label("Columns");
                ui.radio_value(&mut self.automatic, true, "Automatic");
                ui.radio_value(&mut self.automatic, false, "Fixed");
                let most = (self.cards.cells.len() as u32).clamp(1, PlotPanel::MAX_COLUMNS);
                self.columns = self.columns.clamp(1, most);
                ui.add_enabled(
                    !self.automatic,
                    egui::DragValue::new(&mut self.columns).range(1..=most),
                );
            });
            let columns = self.preview_columns();
            let rows = self.cards.cells.len().div_ceil(columns);
            let blanks = self
                .cards
                .cells
                .iter()
                .filter(|cell| cell.is_none())
                .count();
            let mut cells = format!("{} panels", self.cards.keys.len());
            if blanks > 0 {
                let plural = if blanks == 1 { "" } else { "s" };
                cells.push_str(&format!(" and {blanks} blank cell{plural}"));
            }
            let plural = |count: usize, word: &str| {
                format!("{count} {word}{}", if count == 1 { "" } else { "s" })
            };
            let grid = format!("{} × {}", plural(columns, "column"), plural(rows, "row"));
            ui.label(if !self.automatic {
                format!("Fixed · {grid}")
            } else if self.space.is_some() {
                format!("Automatic · {grid} at this canvas size")
            } else {
                format!("Automatic · about {grid}; the plot chooses once it is drawn")
            });
            ui.weak(format!("{cells}."));
            ui.weak(
                "Drag a panel by its name, or use ◀ ▶, to change its place. Type a title to \
                 replace the panel's own.",
            );
            ui.separator();

            self.cards.show(ui, "panels", columns, "panel");
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Add blank cell")
                    .on_hover_text("Adds an empty cell at the end, to drag where a gap is wanted")
                    .clicked()
                {
                    self.cards.cells.push(None);
                }
                if ui
                    .button("Reset order")
                    .on_hover_text("Sorted order, without blank cells")
                    .clicked()
                {
                    self.cards.reset();
                }
            });
            self.finish(ui, applied)
        });
        if modal.should_close() {
            return Some(Outcome::Cancel);
        }
        modal.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> PanelKey {
        PanelKey {
            values: vec![serde_json::json!({ "Text": name })],
            title: format!("Site = {name}"),
        }
    }

    fn in_order(keys: &[PanelKey]) -> PanelKeys {
        PanelKeys::InOrder(keys.to_vec())
    }

    #[test]
    fn a_grids_columns_and_rows_keep_their_own_orders_and_titles() {
        let columns = vec![key("Dry"), key("Wet")];
        let rows = vec![key("Control"), key("LPG"), key("Stacking")];
        let applied = PlotPanel {
            enabled: true,
            variables: vec!["season".into(), "arm".into()],
            columns: Some(4),
            grid: Some(PanelGrid {
                down: vec!["arm".into()],
                ..PanelGrid::default()
            }),
            ..PlotPanel::default()
        };
        let keys = PanelKeys::Grid {
            columns: columns.clone(),
            rows: rows.clone(),
        };
        let mut designer = PanelDesigner::new(&applied, keys.clone(), None);
        // Untouched, the design is what is applied.
        assert_eq!(designer.settings(&applied), applied);
        designer.cards.move_cell(1, 0);
        if let Some(Some(row)) = designer.rows.as_mut().unwrap().cells.get_mut(1) {
            row.title = "Gas only".into();
        }
        let designed = designer.settings(&applied);
        let grid = designed.grid.as_ref().unwrap();
        assert_eq!(grid.down, ["arm"]);
        assert_eq!(
            arrange_panels(&columns, &grid.column_order),
            [Some(1), Some(0)]
        );
        assert_eq!(typed_title(&grid.row_order, &rows[1]), Some("Gas only"));
        assert_eq!((designed.columns, designed.order.len()), (Some(4), 0));
        // Reopened as designed; put back in sorted order, there is no order.
        let mut reopened = PanelDesigner::new(&designed, keys, None);
        assert_eq!(reopened.settings(&designed), designed);
        reopened.cards.reset();
        let reset = reopened.settings(&designed).grid.unwrap();
        assert!(reset.column_order.is_empty());
        assert_eq!(reset.row_order, grid.row_order);
    }

    #[test]
    fn designs_keep_their_order_columns_blanks_and_titles() {
        let keys = vec![key("A"), key("B"), key("C")];
        let applied = PlotPanel {
            enabled: true,
            variables: vec!["site".into()],
            ..PlotPanel::default()
        };
        let mut designer = PanelDesigner::new(&applied, in_order(&keys), None);
        assert!(designer.automatic);
        assert_eq!(designer.columns, 2);
        // Untouched, the design is what is applied.
        assert_eq!(designer.settings(&applied), applied);

        designer.cards.move_cell(2, 0);
        designer.cards.cells.insert(1, None);
        designer.cards.cells.push(None);
        designer.automatic = false;
        designer.columns = 2;
        if let Some(Some(first)) = designer.cards.cells.get_mut(0) {
            first.title = "Follow-up".into();
        }
        let designed = designer.settings(&applied);
        assert_eq!(designed.columns, Some(2));
        assert_eq!(designed.variables, applied.variables);
        // The blank at the end is dropped; panels are kept by their values.
        let by_value = |key: &PanelKey, title: Option<&str>| {
            Some(PanelRef::Values {
                values: key.values.clone(),
                title: title.map(str::to_owned),
            })
        };
        assert_eq!(
            designed.order,
            [
                by_value(&keys[2], Some("Follow-up")),
                None,
                by_value(&keys[0], None),
                by_value(&keys[1], None),
            ]
        );
        assert_eq!(designer.preview_columns(), 2);
        assert_eq!(designed.title_for(&keys[2]), Some("Follow-up"));

        // Reopening shows the design and its title; resetting gives sorted
        // order, and with no typed titles left, no order at all.
        let mut reopened = PanelDesigner::new(&designed, in_order(&keys), None);
        assert!(!reopened.automatic);
        assert_eq!(
            reopened.cards.cells[0]
                .as_ref()
                .map(|cell| cell.title.as_str()),
            Some("Follow-up")
        );
        reopened.cards.reset();
        assert_eq!(reopened.settings(&designed).order.len(), 3);
        if let Some(Some(cell)) = reopened.cards.cells.get_mut(0) {
            cell.title.clear();
        }
        for cell in reopened.cards.cells.iter_mut().flatten() {
            cell.title.clear();
        }
        assert!(reopened.settings(&designed).order.is_empty());
    }

    #[test]
    fn panels_a_filter_hides_keep_their_titles_and_places() {
        let keys = [key("A"), key("B"), key("C")];
        let named = |key: &PanelKey, title: &str| {
            Some(PanelRef::Values {
                values: key.values.clone(),
                title: Some(title.into()),
            })
        };
        let applied = PlotPanel {
            enabled: true,
            variables: vec!["site".into()],
            columns: None,
            order: vec![
                named(&keys[2], "Follow-up"),
                named(&keys[0], "Baseline"),
                named(&keys[1], "Intervention"),
            ],
            grid: None,
        };
        // A filter hides site B; only the columns are changed.
        let mut designer = PanelDesigner::new(
            &applied,
            in_order(&[keys[0].clone(), keys[2].clone()]),
            None,
        );
        assert_eq!(designer.cards.cells.len(), 2);
        designer.automatic = false;
        designer.columns = 3;
        let designed = designer.settings(&applied);
        assert_eq!(designed.columns, Some(3));
        // B keeps its title and its place after A.
        assert_eq!(designed.order, applied.order);
        assert_eq!(designed.title_for(&keys[1]), Some("Intervention"));
        // Moving the shown panels keeps B where it was in the design.
        designer.cards.move_cell(1, 0);
        assert_eq!(
            designer.settings(&applied).order,
            [
                named(&keys[0], "Baseline"),
                named(&keys[2], "Follow-up"),
                named(&keys[1], "Intervention"),
            ]
        );
    }

    #[test]
    fn automatic_columns_preview_as_the_drawing_makes_them() {
        let keys: Vec<PanelKey> = ["A", "B", "C", "D", "E", "F"].map(key).into();
        // A wide canvas fits six panels in five columns, not the square
        // grid's three: the preview follows the drawing's room.
        let wide = LayoutSpace {
            size: (1200, 400),
            minimum: (150, 120),
        };
        let designer = PanelDesigner::new(&PlotPanel::default(), in_order(&keys), Some(wide));
        assert_eq!(
            designer.preview_columns(),
            auto_panel_columns(6, wide).unwrap()
        );
        assert_eq!(designer.preview_columns(), 5);
        let tall = LayoutSpace {
            size: (400, 1200),
            minimum: (150, 120),
        };
        let designer = PanelDesigner::new(&PlotPanel::default(), in_order(&keys), Some(tall));
        assert_eq!(designer.preview_columns(), 1);
    }
}
