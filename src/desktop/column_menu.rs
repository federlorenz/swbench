//! The menu on a column's name in a view's table: what is done most often
//! with one column, without looking for it in the sidebars.
use super::{
    table_controls::{heading, Action},
    Desktop, ViewDisplay,
};
use crate::{
    dataset::FieldKind,
    plot_view::{
        PlotAxes, PlotEdit, PlotGeneral, PlotNotes, PlotReferences, PlotSettings, PlotType,
    },
    table_view::{Sort, TableEdit},
};
use eframe::egui;

/// What the menu offers beside the column itself.
pub(super) struct ColumnMenus {
    pub(super) sort: Option<Sort>,
    /// The column of times that a plot over time has on X.
    pub(super) time: Option<String>,
    /// Whether another column stays when one is hidden.
    pub(super) can_hide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColumnAction {
    Sort { descending: bool },
    ClearSort,
    Filter,
    Summarise,
    PlotOverTime,
    PlotDistribution,
    PlotCounts,
    Hide,
}

impl ColumnMenus {
    /// How a sorted column's name is marked: up or down.
    pub(super) fn sorted(&self, name: &str) -> Option<bool> {
        let sort = self.sort.as_ref()?;
        (sort.field == name).then_some(sort.descending)
    }

    /// The menu's items for a column, each with what it does.
    fn items(&self, name: &str, kind: FieldKind) -> Vec<Vec<(ColumnAction, &'static str)>> {
        use ColumnAction::*;
        let mut sorting = Vec::new();
        for (descending, label) in match kind {
            FieldKind::Text | FieldKind::Boolean => [(false, "Sort A to Z"), (true, "Sort Z to A")],
            FieldKind::Timestamp => [(false, "Sort earliest first"), (true, "Sort latest first")],
            _ => [(false, "Sort smallest first"), (true, "Sort largest first")],
        } {
            // Not the order it has.
            if self.sorted(name) != Some(descending) {
                sorting.push((Sort { descending }, label));
            }
        }
        if self.sorted(name).is_some() {
            sorting.push((ClearSort, "Clear sort"));
        }
        let shaping = vec![
            (Filter, "Filter…"),
            (
                Summarise,
                match kind {
                    FieldKind::Number | FieldKind::Record | FieldKind::Duration => "Summarise…",
                    _ => "Summarise by it…",
                },
            ),
        ];
        let mut plots = Vec::new();
        match kind {
            FieldKind::Number | FieldKind::Record => {
                if self.time.as_deref().is_some_and(|time| time != name) {
                    plots.push((PlotOverTime, "Plot over time"));
                }
                plots.push((PlotDistribution, "Plot distribution"));
            }
            FieldKind::Text | FieldKind::Boolean => plots.push((PlotCounts, "Plot counts")),
            FieldKind::Timestamp | FieldKind::Duration => {}
        }
        let mut groups = vec![sorting, shaping, plots];
        if self.can_hide {
            groups.push(vec![(Hide, "Hide")]);
        }
        groups.retain(|group| !group.is_empty());
        groups
    }

    /// Show the menu; returns what was chosen.
    pub(super) fn show(
        &self,
        ui: &mut egui::Ui,
        name: &str,
        kind: FieldKind,
    ) -> Option<ColumnAction> {
        let mut chosen = None;
        ui.set_min_width(150.0);
        // Flat items that light up under the mouse, as in the other menus.
        ui.spacing_mut().item_spacing.y = 1.0;
        let idle = &mut ui.visuals_mut().widgets.inactive;
        idle.weak_bg_fill = egui::Color32::TRANSPARENT;
        idle.bg_stroke = egui::Stroke::NONE;
        for (index, group) in self.items(name, kind).into_iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            for (action, label) in group {
                let width = egui::vec2(ui.available_width(), 0.0);
                let button = egui::Button::new(label).min_size(width);
                if ui.add(button).clicked() {
                    chosen = Some(action);
                }
            }
        }
        chosen
    }
}

impl Desktop {
    /// Do what a column's menu says: a step at once, or the form that makes
    /// it with the column chosen in it.
    pub(super) fn column_action(
        &mut self,
        view: u64,
        field: &str,
        kind: FieldKind,
        time: Option<&str>,
        action: ColumnAction,
    ) {
        let edit = match action {
            ColumnAction::Sort { descending } => TableEdit::Sort {
                by: Some(Sort {
                    field: field.to_owned(),
                    descending,
                }),
            },
            ColumnAction::ClearSort => TableEdit::Sort { by: None },
            ColumnAction::Hide => {
                let Some(edit) = self.without_column(field) else {
                    return;
                };
                edit
            }
            ColumnAction::Filter => return self.open_filter_form(field),
            ColumnAction::Summarise => return self.open_summary_form(field, kind),
            ColumnAction::PlotOverTime
            | ColumnAction::PlotDistribution
            | ColumnAction::PlotCounts => return self.plot_column(view, field, time, action),
        };
        if let Err(error) = self.apply_table_action(view, Action::Edit(edit)) {
            self.show_error(error);
        }
    }

    /// Plot one column in place of what the view plotted, and show the plot.
    fn plot_column(&mut self, view: u64, field: &str, time: Option<&str>, action: ColumnAction) {
        let doc = self.open.document.as_ref();
        let Some(history) = doc.and_then(|doc| doc.table_history(view)) else {
            return;
        };
        let edits = plot_edits(&history.plot_settings(), plot_of(field, time, action));
        let steps = edits.len();
        for edit in edits {
            let edit = Action::Edit(TableEdit::Plot { edit });
            if let Err(error) = self.apply_table_action(view, edit) {
                self.show_error(error);
                return;
            }
        }
        if self.table_display() == ViewDisplay::Table {
            self.cycle_view_display(view);
        }
        let undo = match steps {
            0 => String::new(),
            1 => " Undo brings the earlier plot back.".into(),
            _ => format!(" Undo it {steps} times to bring the earlier plot back."),
        };
        self.status = format!("Plotted {}.{undo}", heading(field));
    }
}

/// The steps from a plot to that of another column. What was typed for the
/// columns plotted before, such as axis titles and limits, would be wrong for
/// this one, so it goes; groups, sizes and styles stay.
fn plot_edits(before: &PlotSettings, general: PlotGeneral) -> Vec<PlotEdit> {
    let mut edits = Vec::new();
    if general == before.general {
        return edits;
    }
    let axes = PlotAxes {
        share_x: before.axes.share_x,
        share_y: before.axes.share_y,
        ..PlotAxes::default()
    };
    if axes != before.axes {
        edits.push(PlotEdit::Axes { settings: axes });
    }
    if before.references != PlotReferences::default() {
        edits.push(PlotEdit::References {
            settings: PlotReferences::default(),
        });
    }
    if before.notes != PlotNotes::default() {
        edits.push(PlotEdit::Notes {
            settings: PlotNotes::default(),
        });
    }
    edits.push(PlotEdit::General { settings: general });
    edits
}

/// The plot of one column, in place of what the view plotted.
fn plot_of(field: &str, time: Option<&str>, action: ColumnAction) -> PlotGeneral {
    let column = || vec![field.to_owned()];
    let plot = PlotGeneral::default();
    match action {
        ColumnAction::PlotOverTime => PlotGeneral {
            plot_type: PlotType::Line,
            x: time.map(str::to_owned).into_iter().collect(),
            y: column(),
            ..plot
        },
        ColumnAction::PlotCounts => PlotGeneral {
            plot_type: PlotType::Bar,
            x: column(),
            count_rows: true,
            ..plot
        },
        _ => PlotGeneral {
            plot_type: PlotType::Histogram,
            y: column(),
            ..plot
        },
    }
}

/// The column of times that a plot over time has on X: the readings' own, or
/// the first there is.
pub(super) fn time_column(names: &[&str], kinds: &[FieldKind]) -> Option<String> {
    let times = || {
        let columns = names.iter().zip(kinds);
        columns
            .filter(|(_, kind)| **kind == FieldKind::Timestamp)
            .map(|(name, _)| *name)
    };
    times()
        .find(|name| *name == "timestamp")
        .or_else(|| times().next())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(menus: &ColumnMenus, name: &str, kind: FieldKind) -> Vec<&'static str> {
        let groups = menus.items(name, kind);
        groups.iter().flatten().map(|(_, label)| *label).collect()
    }

    #[test]
    fn the_menu_offers_what_suits_the_column() {
        let mut menus = ColumnMenus {
            sort: None,
            time: Some("timestamp".into()),
            can_hide: true,
        };
        assert_eq!(
            labels(&menus, "pm25", FieldKind::Number),
            [
                "Sort smallest first",
                "Sort largest first",
                "Filter…",
                "Summarise…",
                "Plot over time",
                "Plot distribution",
                "Hide"
            ]
        );
        assert_eq!(
            labels(&menus, "timestamp", FieldKind::Timestamp),
            [
                "Sort earliest first",
                "Sort latest first",
                "Filter…",
                "Summarise by it…",
                "Hide"
            ]
        );
        // The order it has is not offered again, but can be cleared; a table
        // without times has no plot over time, and a last column stays.
        menus.sort = Some(Sort {
            field: "site".into(),
            descending: true,
        });
        menus.time = None;
        menus.can_hide = false;
        assert_eq!(
            labels(&menus, "site", FieldKind::Text),
            [
                "Sort A to Z",
                "Clear sort",
                "Filter…",
                "Summarise by it…",
                "Plot counts"
            ]
        );
        assert!(!labels(&menus, "pm25", FieldKind::Number).contains(&"Plot over time"));
        assert_eq!(menus.sorted("site"), Some(true));
        assert_eq!(menus.sorted("pm25"), None);
    }

    #[test]
    fn a_plot_over_time_prefers_the_readings_own_times() {
        let kinds = [
            FieldKind::Timestamp,
            FieldKind::Number,
            FieldKind::Timestamp,
        ];
        let time = |names: &[&str]| time_column(names, &kinds);
        assert_eq!(
            time(&["visit", "pm25", "timestamp"]).as_deref(),
            Some("timestamp")
        );
        assert_eq!(time(&["visit", "pm25", "end"]).as_deref(), Some("visit"));
        assert_eq!(time_column(&["pm25"], &[FieldKind::Number]), None);
    }

    #[test]
    fn plotting_another_column_drops_only_what_was_typed_for_the_last() {
        let mut before = PlotSettings::default();
        let new = plot_of("pm25", Some("timestamp"), ColumnAction::PlotOverTime);
        assert_eq!(plot_edits(&before, new.clone()).len(), 1);
        before.axes.y_title = "Temperature (°C)".into();
        before.axes.y_max = "40".into();
        before.axes.share_y = false;
        before.groups.insert("site".into());
        let edits = plot_edits(&before, new.clone());
        let [PlotEdit::Axes { settings }, PlotEdit::General { settings: general }] = &edits[..]
        else {
            panic!("{edits:?}");
        };
        assert!(settings.y_title.is_empty() && settings.y_max.is_empty() && !settings.share_y);
        assert_eq!(general, &new);
        // A plot that is there already is only shown, titles and all.
        before.general = new.clone();
        assert!(plot_edits(&before, new).is_empty());
    }
}
