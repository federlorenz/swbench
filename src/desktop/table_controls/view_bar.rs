//! The bar above a view's table and plot: its name, how many rows are left,
//! the switch between the two, and what the steps do to the rows.
use super::{heading, Action, Section};
use crate::{
    desktop::{imported_row_count, Desktop, ViewDisplay},
    summary::thousands,
    table_view::{
        Aggregation, ColumnEdit, OwnedFilter, Statistic, StepSection, TableEdit, TableSettings,
    },
};
use eframe::egui;

/// The longest text on a chip, in characters; hovering tells the rest.
const CHIP_LENGTH: usize = 64;
/// The height of a chip, and the width of the button that takes one off.
const CHIP_HEIGHT: f32 = 20.0;
const CROSS_WIDTH: f32 = 18.0;

/// One thing that the steps do to the table, in few words.
#[derive(Debug, PartialEq)]
struct Chip {
    label: String,
    /// The whole of it.
    full: String,
    opens: Opens,
    remove: Option<Action>,
}

/// Where a chip's step is made.
#[derive(Clone, Debug, PartialEq)]
enum Opens {
    Section(Section),
    /// Filters, with this column chosen.
    Filter(String),
}

/// What the applied steps do, in the order that the table is made.
fn chips(settings: &TableSettings) -> Vec<Chip> {
    let mut stages = Vec::new();
    let mut stage = settings;
    loop {
        let mut chips = Vec::new();
        // Of a table that was summarised since, the sort and the columns no
        // longer matter, and its filters come out in the history only.
        let last = stages.is_empty();
        if let Some(summary) = &stage.aggregate {
            let full = summary_in_words(&summary.specification);
            chips.push(Chip {
                label: full.clone(),
                full,
                opens: Opens::Section(Section::Aggregate),
                remove: None,
            });
        }
        chips.extend(column_steps(&stage.column_edits));
        for (index, filter) in stage.filters.iter().enumerate() {
            chips.push(Chip {
                label: filter_in_words(filter),
                full: filter.in_full(),
                opens: if last {
                    Opens::Filter(filter.field.clone())
                } else {
                    Opens::Section(Section::History)
                },
                remove: last.then(|| {
                    Action::Edit(TableEdit::RemoveFilter {
                        index,
                        filter: None,
                    })
                }),
            });
        }
        if last {
            chips.extend(shown_and_sorted(stage));
        }
        stages.push(chips);
        match &stage.aggregate {
            Some(before) => stage = &before.input,
            None => break,
        }
    }
    stages.into_iter().rev().flatten().collect()
}

/// A filter by its column's name as shown, such as "Datetime < 2026-01-06".
fn filter_in_words(filter: &OwnedFilter) -> String {
    let words = filter.label();
    match words.strip_prefix(filter.field.as_str()) {
        Some(rest) => format!("{}{rest}", heading(&filter.field)),
        None => words,
    }
}

/// A summary, such as "Mean of PM2.5 by site, every hour".
fn summary_in_words(summary: &Aggregation) -> String {
    let listed = |names: Vec<String>, few: usize, many: &str| match names.len() {
        count if count <= few => names.join(", "),
        count => format!("{count} {many}"),
    };
    let headings = |fields: &[String]| -> Vec<String> {
        let names = fields.iter().map(|field| heading(field).to_owned());
        names.collect()
    };
    let mut statistics = Vec::new();
    for statistic in &summary.statistics {
        statistics.push(match statistic {
            // An interval's two ends are one choice.
            Statistic::CiHigh | Statistic::GeoCiHigh => continue,
            Statistic::CiLow | Statistic::GeoCiLow => {
                format!("{}% interval", summary.confidence)
            }
            statistic => statistic.name().to_string(),
        });
    }
    let mut words = format!(
        "{} of {}",
        listed(statistics, 3, "statistics"),
        listed(headings(&summary.values), 2, "columns")
    );
    if !summary.group_by.is_empty() {
        words += &format!(" by {}", listed(headings(&summary.group_by), 3, "columns"));
    }
    if let Some(time) = &summary.time {
        let unit = time.unit.label().to_lowercase();
        words += &match time.amount {
            1 => format!(", every {}", unit.trim_end_matches('s')),
            amount => format!(", every {amount} {unit}"),
        };
    }
    if summary.events.is_some() {
        words += ", for each event";
    }
    if let Some(calendar) = &summary.calendar {
        let parts = calendar.components.iter();
        let parts = parts.map(|part| part.label().to_lowercase()).collect();
        words += &format!(", by {}", listed(parts, 2, "calendar parts"));
    }
    // Its first letter large, as the other chips have it.
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// The steps that make or change columns: one by its name, several counted.
fn column_steps(edits: &[ColumnEdit]) -> Option<Chip> {
    let names: Vec<_> = edits.iter().map(ColumnEdit::label).collect();
    let (label, opens) = match edits {
        [] => return None,
        [one] => {
            let step = TableEdit::ColumnValues { edit: one.clone() };
            let section = Section::of(StepSection::of(&step));
            (names[0].clone(), section.unwrap_or(Section::History))
        }
        _ => (format!("{} column steps", edits.len()), Section::History),
    };
    Some(Chip {
        label,
        full: names.join("\n"),
        opens: Opens::Section(opens),
        remove: None,
    })
}

fn shown_and_sorted(settings: &TableSettings) -> impl Iterator<Item = Chip> {
    let sort = settings.sort.as_ref().map(|sort| {
        let order = if sort.descending { ", descending" } else { "" };
        let full = format!("Sorted by {}{order}", heading(&sort.field));
        Chip {
            label: full.clone(),
            full,
            opens: Opens::Section(Section::Sort),
            remove: Some(Action::Edit(TableEdit::Sort { by: None })),
        }
    });
    let columns = settings.fields.as_ref().map(|fields| {
        let names: Vec<_> = fields.iter().map(|field| heading(field)).collect();
        Chip {
            label: match fields.len() {
                1 => "1 column shown".into(),
                count => format!("{count} columns shown"),
            },
            full: names.join(", "),
            opens: Opens::Section(Section::Columns),
            remove: Some(Action::Edit(TableEdit::Columns { fields: None })),
        }
    });
    sort.into_iter().chain(columns)
}

/// `text`, cut to the length of a chip.
fn shortened(text: &str) -> String {
    if text.chars().count() <= CHIP_LENGTH {
        return text.to_owned();
    }
    let kept: String = text.chars().take(CHIP_LENGTH - 1).collect();
    format!("{}…", kept.trim_end())
}

/// How many rows there are, of how many read where filters alone took some.
fn rows_in_words(settings: &TableSettings, rows: usize, read: usize) -> String {
    let filtered = !settings.filters.is_empty() && !settings.is_aggregated();
    let unit = if rows == 1 { "row" } else { "rows" };
    if filtered && rows < read {
        format!("{} of {} rows", thousands(rows), thousands(read))
    } else {
        format!("{} {unit}", thousands(rows))
    }
}

impl Desktop {
    /// The view's name, its rows and the Table and Plot switch on one line,
    /// and under it the steps that shape the table, each a click from its
    /// form and from being taken out.
    pub(in crate::desktop) fn view_bar(&mut self, ui: &mut egui::Ui, title: &str) {
        let display = self.table_display();
        let view = self.selectable_display_view();
        let state = view.and_then(|_| self.active_table_state());
        let rows = state.as_ref().and_then(|state| {
            let prepared = self.prepared_for_current_view()?.result.as_ref().ok()?;
            let read = imported_row_count(self.open.revision.as_ref()?);
            Some(rows_in_words(
                &state.settings,
                prepared.index.row_count(),
                read,
            ))
        });
        let mut switch = false;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if view.is_some() {
                    let ready = self.job.is_none() || self.preparing_table;
                    ui.add_enabled_ui(ready, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        // From the right.
                        for (shown, label, about) in [
                            (ViewDisplay::Plot, "Plot", "Show the view as a plot"),
                            (ViewDisplay::Table, "Table", "Show the view as a table"),
                        ] {
                            let button = egui::Button::new(label)
                                .selected(display == shown)
                                .min_size(egui::vec2(56.0, 24.0));
                            let clicked = ui.add(button).on_hover_text(about).clicked();
                            switch |= clicked && display != shown;
                        }
                    });
                    ui.add_space(8.0);
                }
                if let Some(rows) = rows {
                    ui.weak(rows);
                    ui.add_space(8.0);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let title = egui::RichText::new(title).heading();
                    ui.add(egui::Label::new(title).truncate());
                });
            },
        );
        let Some(view) = view else {
            return;
        };
        let chips = state
            .map(|state| chips(&state.settings))
            .unwrap_or_default();
        let (open, remove) = show_chips(ui, chips, self.job.is_none());
        if switch {
            self.cycle_view_display(view);
        }
        if let Some(action) = remove {
            if let Err(error) = self.apply_table_action(view, action) {
                self.show_error(error);
            }
        }
        match open {
            Some(Opens::Filter(field)) => self.open_filter_form(&field),
            Some(Opens::Section(section)) => self.open_section(section),
            None => {}
        }
    }
}

fn show_chips(ui: &mut egui::Ui, chips: Vec<Chip>, idle: bool) -> (Option<Opens>, Option<Action>) {
    let (mut open, mut remove) = (None, None);
    if chips.is_empty() {
        return (open, remove);
    }
    ui.add_enabled_ui(idle, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for (index, chip) in chips.into_iter().enumerate() {
                let text = egui::RichText::new(shortened(&chip.label));
                let galley = egui::WidgetText::from(text.clone()).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                );
                let cross = if chip.remove.is_some() {
                    CROSS_WIDTH
                } else {
                    0.0
                };
                let most = ui.max_rect().width() - cross;
                let width = (galley.size().x + 2.0 * ui.spacing().button_padding.x).min(most);
                // Both buttons at once, so that they stay on one line.
                let size = egui::vec2(width + cross, CHIP_HEIGHT);
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    ui.push_id(index, |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.spacing_mut().interact_size.y = CHIP_HEIGHT;
                        let button = egui::Button::new(text).small().truncate();
                        let taken_out = match &chip.remove {
                            Some(_) => "",
                            None => ", or take it out under History",
                        };
                        let about = format!("{}\n\nClick to change it{taken_out}", chip.full);
                        let size = [width, CHIP_HEIGHT];
                        if ui.add_sized(size, button).on_hover_text(about).clicked() {
                            open = Some(chip.opens);
                        }
                        if let Some(action) = chip.remove {
                            let button = egui::Button::new("×").small();
                            let size = [CROSS_WIDTH, CHIP_HEIGHT];
                            if ui
                                .add_sized(size, button)
                                .on_hover_text("Take it off")
                                .clicked()
                            {
                                remove = Some(action);
                            }
                        }
                    });
                });
            }
        });
    });
    (open, remove)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dataset::{Condition, Value},
        table_view::{Sort, TableHistory, TableLayout, TimeBasis, TimeBin, TimeUnit},
    };
    use anyhow::Result;

    fn filter(field: &str, value: &str) -> TableEdit {
        TableEdit::AddFilter {
            filter: OwnedFilter {
                field: field.into(),
                condition: Condition::Eq(Value::Text(value.into())),
            },
        }
    }

    fn sort(field: &str) -> TableEdit {
        TableEdit::Sort {
            by: Some(Sort {
                field: field.into(),
                descending: true,
            }),
        }
    }

    fn hourly() -> TableEdit {
        TableEdit::Aggregate {
            specification: Aggregation {
                group_by: vec!["site".into()],
                values: vec!["pm25".into()],
                statistics: vec![Statistic::Mean],
                time: Some(TimeBin {
                    field: "timestamp".into(),
                    amount: 1,
                    unit: TimeUnit::Hour,
                }),
                calendar: None,
                completeness: None,
                events: None,
                threshold: None,
                empty_windows: false,
                time_basis: TimeBasis::SourceLocal,
                skip_nonpositive: false,
                confidence: Aggregation::DEFAULT_CONFIDENCE,
            },
        }
    }

    fn shown(history: &TableHistory) -> Vec<Chip> {
        chips(&history.settings().unwrap())
    }

    fn labels(history: &TableHistory) -> Vec<String> {
        shown(history).into_iter().map(|chip| chip.label).collect()
    }

    #[test]
    fn chips_say_what_is_in_force_rather_than_every_step() -> Result<()> {
        let mut history = TableHistory::new(TableLayout::Full);
        assert!(shown(&history).is_empty());
        for edit in [
            filter("site", "site-a"),
            sort("site"),
            sort("timestamp"),
            TableEdit::Columns {
                fields: Some(vec!["timestamp".into(), "pm25".into()]),
            },
        ] {
            history.push(edit)?;
        }
        assert_eq!(
            labels(&history),
            [
                "site is site-a",
                "Sorted by Datetime, descending",
                "2 columns shown"
            ]
        );
        // Taking each off leaves none.
        while let Some(chip) = shown(&history).pop() {
            let Some(Action::Edit(edit)) = chip.remove else {
                panic!("{chip:?}");
            };
            history.push(edit)?;
        }
        Ok(())
    }

    #[test]
    fn a_summary_follows_the_filters_before_it() -> Result<()> {
        let mut history = TableHistory::new(TableLayout::Full);
        for edit in [
            filter("site", "site-a"),
            sort("site"),
            hourly(),
            filter("site", "site-b"),
        ] {
            history.push(edit)?;
        }
        let chips = shown(&history);
        let words: Vec<_> = chips.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(
            words,
            [
                "site is site-a",
                "Mean of pm25 by site, every hour",
                "site is site-b"
            ]
        );
        // Those before the summary, and itself, come out in the history.
        assert_eq!(chips[0].opens, Opens::Section(Section::History));
        assert!(chips[0].remove.is_none());
        assert!(chips[1].remove.is_none());
        assert_eq!(chips[2].opens, Opens::Filter("site".into()));
        // Undone steps are not in force.
        history.undo();
        history.undo();
        assert_eq!(
            labels(&history),
            ["site is site-a", "Sorted by site, descending"]
        );
        Ok(())
    }

    #[test]
    fn long_texts_are_cut_and_rows_counted() {
        assert_eq!(shortened("site is site-a"), "site is site-a");
        let long = shortened(&"value ".repeat(20));
        assert!(long.ends_with('…') && long.chars().count() <= CHIP_LENGTH);
        let mut settings = TableSettings::default();
        assert_eq!(rows_in_words(&settings, 1155, 1155), "1,155 rows");
        assert_eq!(rows_in_words(&settings, 1, 1), "1 row");
        settings.filters.push(OwnedFilter {
            field: "site".into(),
            condition: Condition::IsPresent,
        });
        assert_eq!(rows_in_words(&settings, 480, 1155), "480 of 1,155 rows");
        // A link can repeat rows, so that there are more than were read.
        assert_eq!(rows_in_words(&settings, 2000, 1155), "2,000 rows");
    }
}
