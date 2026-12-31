use super::{app_settings::MapTileSettings, exports::record_choice, plot_render::MapWindow};
use super::{
    linked_columns::{Here, Pick, Picks, Place},
    plot_display::PlotDisplay,
    plot_render::ExportFormat,
    sidebar_sections,
    table_controls::{heading, Action},
    Desktop, SidebarTabColor,
};
use crate::map_tiles::TileSource;
use crate::{
    dataset::FieldKind,
    line_plot::{band_issue, validate_plot},
    map_background::MapBackground,
    map_overlay::MapOverlay,
    plot_view::{
        heatmap_axis, interval_of, numerical, AnswerSeparator, BarOrder, BarStatistic, BarStyle,
        ErrorBand, ErrorBars, EventSettings, EventSource, HistogramBasis, HistogramLayout,
        HistogramScale, HistogramView, LegendPosition, LineStyle, MapMarks, NoEffect, PairSummary,
        PanelGrid, PlotAxes, PlotComponents, PlotEdit, PlotGeneral, PlotLegend, PlotNote,
        PlotNotes, PlotPanel, PlotReferences, PlotSettings, PlotType, PlotVisual, ReferenceAxis,
        ReferenceLine, RowOrder, RowShare, ScatterFit, ScatterMarks, ScatterView, SizeUnit,
    },
    table_view::{Percentile, TableEdit},
};
use anyhow::Result;
use eframe::egui;
use panel_designer::{Outcome, PanelDesigner};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

mod notes_form;
mod panel_designer;
pub(super) mod style_editor;
pub(super) use style_editor::StyleItem;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Section {
    General,
    Grouping,
    Axes,
    References,
    Notes,
    Legend,
    Visual,
    Canvas,
    Components,
    Panel,
    Style,
}

fn legend_controls(ui: &mut egui::Ui, legend: &mut PlotLegend) {
    ui.checkbox(&mut legend.show, "Show legend");
    ui.label("Legend position");
    egui::ComboBox::from_id_salt("legend_position")
        .selected_text(legend.position.label())
        .show_ui(ui, |ui| {
            for position in LegendPosition::ALL {
                ui.selectable_value(&mut legend.position, position, position.label());
            }
        });
    ui.checkbox(&mut legend.inside, "Place legend inside the plot");
    ui.horizontal_wrapped(|ui| {
        ui.label("Legend columns");
        ui.add(egui::DragValue::new(&mut legend.columns).range(1..=u32::MAX));
    });
}

pub(super) fn visual_controls(ui: &mut egui::Ui, visual: &mut PlotVisual) {
    ui.checkbox(&mut visual.resize_preview, "Resize preview");
    ui.checkbox(&mut visual.concise_dates, "Concise date labels")
        .on_hover_text(
            "Show only what changes between date ticks (12:00, Mar-02) and the shared date \
             under the right end of the axis. Clear to label each tick with the full date \
             and time.",
        );
    ui.add_enabled_ui(visual.concise_dates, |ui| {
        ui.indent("date_offset", |ui| {
            ui.checkbox(&mut visual.date_offset, "Show shared date")
                .on_hover_text(
                    "Draw the date the ticks share (such as 2026-Mar-02) under the right end \
                     of the axis. The ticks and their labels stay the same.",
                );
        });
    });
    let unit = &mut visual.size_unit;
    choose(ui, "Size in", unit, SizeUnit::ALL, SizeUnit::label);
    let unit = *unit;
    for (label, pixels, range) in [
        ("Canvas width", &mut visual.width, PlotVisual::WIDTH),
        ("Canvas height", &mut visual.height, PlotVisual::HEIGHT),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            if unit == SizeUnit::Pixels {
                ui.add(egui::DragValue::new(pixels).range(range));
                return;
            }
            let scale = unit.per_pixel();
            let decimals = if unit == SizeUnit::Inches { 2 } else { 1 };
            let mut size = f64::from(*pixels) * scale;
            let edited = egui::DragValue::new(&mut size)
                .range(f64::from(*range.start()) * scale..=f64::from(*range.end()) * scale)
                .speed(scale)
                .fixed_decimals(decimals)
                .suffix(match unit {
                    SizeUnit::Inches => " in",
                    _ => " mm",
                });
            if ui
                .add(edited)
                .on_hover_text(
                    "Many journals ask for about 90 mm (3.5 in) for one column and 180 mm \
                     (7 in) for two",
                )
                .changed()
            {
                *pixels = ((size / scale).round() as u32).clamp(*range.start(), *range.end());
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("PNG export DPI");
        ui.add(egui::DragValue::new(&mut visual.dpi).range(PlotVisual::DPI));
    });
    ui.weak(format!(
        "A PNG of {} × {} pixels.",
        visual.scaled(visual.width),
        visual.scaled(visual.height)
    ));
    if unit != SizeUnit::Pixels {
        ui.weak("Text sizes are in pixels of 0.75 pt: 9 is close to 7 pt.");
    }
    ui.weak("Fonts, text sizes and colours are set under Style.");
}

/// Export buttons for the plot as it is shown, with the last export's outcome.
/// Returns the format and file chosen.
fn export_controls(
    ui: &mut egui::Ui,
    display: &PlotDisplay,
    no_records: &mut bool,
) -> Option<(ExportFormat, PathBuf)> {
    let mut chosen = None;
    ui.separator();
    ui.label("Export");
    ui.horizontal(|ui| {
        for format in ExportFormat::ALL {
            let extension = format.extension();
            let button = egui::Button::new(format!("{}…", extension.to_uppercase()));
            if !ui.add_enabled(display.can_export(), button).clicked() {
                continue;
            }
            let picked = rfd::FileDialog::new()
                .set_title("Export plot")
                .add_filter(extension.to_uppercase(), &[extension])
                .set_file_name(format!("plot.{extension}"))
                .save_file();
            if let Some(mut path) = picked {
                if path
                    .extension()
                    .is_none_or(|current| !current.eq_ignore_ascii_case(extension))
                {
                    path.set_extension(extension);
                }
                chosen = Some((format, path));
            }
        }
    });
    ui.weak(
        "Exports use the applied settings: PNG at the export DPI, SVG and PDF at the canvas \
         size.",
    );
    record_choice(ui, no_records);
    if !display.export_message.is_empty() {
        ui.label(&display.export_message);
    }
    chosen
}

#[derive(Default)]
pub(super) struct Controls {
    draft: PlotSettings,
    applied: PlotSettings,
    /// The open Design panels window, if any.
    designer: Option<PanelDesigner>,
    /// The component selected under Style.
    style_item: StyleItem,
}

impl Controls {
    /// The plot type chosen, applied or not.
    pub(super) fn plot_type(&self) -> PlotType {
        self.draft.general.plot_type
    }

    /// The notes in the form, and as applied.
    pub(super) fn notes(&self) -> (&PlotNotes, &PlotNotes) {
        (&self.draft.notes, &self.applied.notes)
    }

    /// Give a note in the form its position.
    pub(super) fn put_note(&mut self, index: usize, note: PlotNote) {
        if let Some(place) = self.draft.notes.notes.get_mut(index) {
            *place = note;
        }
    }
}

impl Section {
    /// The sidebar section that makes this kind of plot step.
    pub(super) fn of(edit: &PlotEdit) -> Self {
        match edit {
            PlotEdit::General { .. } => Self::General,
            PlotEdit::Grouping { .. } => Self::Grouping,
            PlotEdit::Legend { .. } => Self::Legend,
            PlotEdit::Visual { .. } => Self::Visual,
            PlotEdit::Canvas { .. } => Self::Canvas,
            PlotEdit::Panel { .. } => Self::Panel,
            PlotEdit::Components { .. } => Self::Components,
            PlotEdit::Axes { .. } => Self::Axes,
            PlotEdit::References { .. } => Self::References,
            PlotEdit::Notes { .. } => Self::Notes,
            PlotEdit::Style { .. } | PlotEdit::Look { .. } => Self::Style,
        }
    }
}

impl Section {
    /// The sections in order, each coloured by its group (see [`Self::group`]).
    pub(super) const TABS: [(Self, &'static str, SidebarTabColor); 11] = {
        use SidebarTabColor::*;
        [
            (Self::General, "General", Teal),
            (Self::Grouping, "Grouping", Teal),
            (Self::Axes, "Axes", Green),
            (Self::References, "Reference lines", Green),
            (Self::Notes, "Notes", Green),
            (Self::Legend, "Legend", Green),
            (Self::Visual, "Visual", Purple),
            (Self::Canvas, "Canvas", Purple),
            (Self::Components, "Components", Purple),
            (Self::Panel, "Panel", Purple),
            (Self::Style, "Style", Purple),
        ]
    };

    /// The group the section is listed under.
    pub(super) fn group(self) -> &'static str {
        match self {
            Self::General | Self::Grouping => "What is plotted",
            Self::Axes | Self::References | Self::Notes | Self::Legend => "Axes and legend",
            Self::Visual | Self::Canvas | Self::Components | Self::Panel | Self::Style => "Look",
        }
    }
}

impl Controls {
    /// Whether `section`'s inputs differ from the settings applied.
    pub(super) fn unapplied(&self, section: Section) -> bool {
        let (draft, applied) = (&self.draft, &self.applied);
        match section {
            Section::General => draft.general != applied.general,
            Section::Grouping => draft.groups != applied.groups,
            Section::Axes => draft.axes != applied.axes,
            Section::References => draft.references != applied.references,
            Section::Notes => draft.notes != applied.notes,
            Section::Legend => draft.legend != applied.legend,
            Section::Visual => draft.visual != applied.visual,
            Section::Canvas => draft.canvas != applied.canvas,
            Section::Components => draft.components != applied.components,
            Section::Panel => draft.panel != applied.panel,
            Section::Style => draft.style != applied.style,
        }
    }

    /// Put `section`'s inputs back as applied.
    pub(super) fn discard(&mut self, section: Section) {
        let (draft, applied) = (&mut self.draft, &self.applied);
        match section {
            Section::General => draft.general.clone_from(&applied.general),
            Section::Grouping => draft.groups.clone_from(&applied.groups),
            Section::Axes => draft.axes.clone_from(&applied.axes),
            Section::References => draft.references.clone_from(&applied.references),
            Section::Notes => draft.notes.clone_from(&applied.notes),
            Section::Legend => draft.legend.clone_from(&applied.legend),
            Section::Visual => draft.visual.clone_from(&applied.visual),
            Section::Canvas => draft.canvas.clone_from(&applied.canvas),
            Section::Components => draft.components.clone_from(&applied.components),
            Section::Panel => draft.panel.clone_from(&applied.panel),
            Section::Style => draft.style.clone_from(&applied.style),
        }
    }

    pub(super) fn new(settings: PlotSettings) -> Self {
        Self {
            draft: settings.clone(),
            applied: settings,
            designer: None,
            style_item: StyleItem::default(),
        }
    }

    /// Keep the component selected under Style in the controls these replace.
    pub(super) fn keep_selection(&mut self, previous: Option<&Self>) {
        if let Some(previous) = previous {
            self.style_item = previous.style_item;
        }
    }

    /// Fill the edit's section of the sidebar with the edit's own settings,
    /// to change it before applying it again.
    pub(super) fn show_step(&mut self, edit: &PlotEdit) {
        // A drag was never in the form: undoing it leaves the notes as they
        // are drawn, ready to be dragged again.
        if matches!(edit, PlotEdit::Notes { settings } if settings.only_moves(&self.applied.notes))
        {
            return;
        }
        edit.apply(&mut self.draft);
    }

    pub(super) fn restore(&mut self, edit: &PlotEdit, settings: PlotSettings) {
        match edit {
            PlotEdit::General { .. } => self.draft.general.clone_from(&settings.general),
            PlotEdit::Grouping { .. } => self.draft.groups.clone_from(&settings.groups),
            PlotEdit::Legend { .. } => self.draft.legend.clone_from(&settings.legend),
            PlotEdit::Visual { .. } => self.draft.visual.clone_from(&settings.visual),
            PlotEdit::Canvas { .. } => self.draft.canvas.clone_from(&settings.canvas),
            PlotEdit::Panel { .. } => self.draft.panel.clone_from(&settings.panel),
            PlotEdit::Components { .. } => self.draft.components.clone_from(&settings.components),
            PlotEdit::Axes { .. } => self.draft.axes.clone_from(&settings.axes),
            PlotEdit::References { .. } => {
                self.draft.references.clone_from(&settings.references);
            }
            PlotEdit::Notes { .. } => self.draft.notes.clone_from(&settings.notes),
            PlotEdit::Style { .. } => self.draft.style.clone_from(&settings.style),
            PlotEdit::Look { .. } => {
                self.draft.style.clone_from(&settings.style);
                self.draft.visual.clone_from(&settings.visual);
                self.draft.canvas.clone_from(&settings.canvas);
            }
        }
        self.applied = settings;
    }
}

struct Columns<'a> {
    fields: &'a [String],
    kinds: &'a [FieldKind],
}

/// The view's columns that an input takes, and the types it takes of another
/// dataset's.
struct Choices<'a> {
    fields: Vec<&'a String>,
    accepts: Vec<FieldKind>,
}

impl<'a> Choices<'a> {
    /// Only some of the view's own.
    fn only(fields: impl Iterator<Item = &'a String>) -> Self {
        Self {
            fields: fields.collect(),
            accepts: Vec::new(),
        }
    }
}

impl<'a> Columns<'a> {
    fn matching(&self, accepts: impl Fn(FieldKind) -> bool) -> Choices<'a> {
        let fields = self.fields.iter().zip(self.kinds);
        let mut kinds = FieldKind::ALL.to_vec();
        kinds.retain(|kind| accepts(*kind));
        Choices {
            fields: fields
                .filter_map(|(field, &kind)| accepts(kind).then_some(field))
                .collect(),
            accepts: kinds,
        }
    }
}

impl Controls {
    fn general(&mut self, ui: &mut egui::Ui, columns: &Columns<'_>, picks: &mut Picks<'_>) {
        let before = self.draft.general.plot_type;
        egui::ComboBox::from_id_salt("plot_type")
            .selected_text(self.draft.general.plot_type.label())
            .height(400.0)
            .show_ui(ui, |ui| {
                for choice in PlotType::ALL {
                    ui.selectable_value(&mut self.draft.general.plot_type, choice, choice.label());
                }
            });
        let plot_type = self.draft.general.plot_type;
        if plot_type != before {
            // Keep only the X columns the new plot type accepts.
            let general = self.draft.general.clone();
            let allowed: Vec<_> = columns.matching(|kind| general.allows_x(kind)).fields;
            let x = &mut self.draft.general.x;
            x.retain(|field| allowed.contains(&field));
            x.truncate(*plot_type.x_columns().end());
        }
        if plot_type == PlotType::Heatmap {
            required_picker(
                ui,
                picks,
                "Columns (X axis)",
                columns.matching(heatmap_axis),
                &mut self.draft.general.x,
            );
            required_picker(
                ui,
                picks,
                "Rows (Y axis)",
                columns.matching(heatmap_axis),
                &mut self.draft.general.rows,
            );
            multi_picker(
                ui,
                picks,
                "Colour by",
                columns.matching(numerical),
                &mut self.draft.general.y,
            );
            ui.weak(
                "Each cell shows a statistic of the readings with its column and row values. \
                 Each group and colour column gets its own panel.",
            );
            return;
        }
        if plot_type == PlotType::Map {
            required_picker(
                ui,
                picks,
                "Longitude (X axis)",
                columns.matching(numerical),
                &mut self.draft.general.x,
            );
            required_picker(
                ui,
                picks,
                "Latitude (Y axis)",
                columns.matching(numerical),
                &mut self.draft.general.y,
            );
            optional_picker(
                ui,
                picks,
                "Colour by",
                "None",
                columns.matching(numerical),
                &mut self.draft.general.color,
            );
            ui.weak(
                "Readings at their position, in decimal degrees, at true proportions. \
                 Coloured by a column's values, or else by group. Readings without a \
                 usable position (missing, out of range, or exactly 0, 0) are left out.",
            );
            return;
        }
        if plot_type == PlotType::Paired {
            required_picker(
                ui,
                picks,
                "Conditions (X axis)",
                columns.matching(heatmap_axis),
                &mut self.draft.general.x,
            );
            required_picker(
                ui,
                picks,
                "Pairs (one line each)",
                columns.matching(heatmap_axis),
                &mut self.draft.general.rows,
            );
            multi_picker(
                ui,
                picks,
                "Y axis",
                columns.matching(numerical),
                &mut self.draft.general.y,
            );
            ui.weak(
                "One line for each pair, such as a household, through a statistic of its \
                 readings at each condition, such as baseline and follow-up. Each group \
                 gets its own block of conditions, side by side.",
            );
            return;
        }
        if plot_type == PlotType::Estimates {
            self.estimates(ui, columns, picks, plot_type != before);
            return;
        }
        if plot_type == PlotType::Timeline {
            self.timeline(ui, columns, picks);
            return;
        }
        if plot_type == PlotType::Events {
            required_picker(
                ui,
                picks,
                "Time (X axis)",
                columns.matching(|kind| plot_type.allows_x(kind)),
                &mut self.draft.general.x,
            );
            multi_picker(
                ui,
                picks,
                "Y axis",
                columns.matching(numerical),
                &mut self.draft.general.y,
            );
            optional_picker(
                ui,
                picks,
                "Marker column",
                "None",
                columns.matching(|_| true),
                &mut self.draft.general.marker,
            );
            ui.weak(
                "Events start where readings rise above a level, or where the marker column \
                 changes, as chosen under Components. Each event's readings are drawn over \
                 the minutes from its start, with their mean.",
            );
            return;
        }
        match plot_type {
            PlotType::Histogram
            | PlotType::Heatmap
            | PlotType::Paired
            | PlotType::Events
            | PlotType::Estimates
            | PlotType::Timeline
            | PlotType::Map => {}
            PlotType::Box | PlotType::Bar => {
                if plot_type == PlotType::Bar && self.bars_of_rows(ui, columns, picks) {
                    return;
                }
                multi_picker(
                    ui,
                    picks,
                    "Categories (X axis)",
                    columns.matching(|kind| plot_type.allows_x(kind)),
                    &mut self.draft.general.x,
                );
                let marks = if plot_type == PlotType::Box {
                    "box"
                } else {
                    "bar"
                };
                match self.draft.general.x.as_slice() {
                    [] => {
                        ui.weak(format!("None: one {marks} per Y column."));
                    }
                    [_] => {}
                    fields => {
                        let names: Vec<_> = fields.iter().map(|field| heading(field)).collect();
                        ui.weak(format!(
                            "One {marks} per combination of {}, sorted by {} first. \
                             Untick a column and tick it again to move it last.",
                            names.join(" · "),
                            names[0]
                        ));
                    }
                }
            }
            PlotType::Line | PlotType::Scatter => multi_picker(
                ui,
                picks,
                "X axis",
                columns.matching(|kind| plot_type.allows_x(kind)),
                &mut self.draft.general.x,
            ),
        }
        multi_picker(
            ui,
            picks,
            "Y axis",
            columns.matching(numerical),
            &mut self.draft.general.y,
        );
        if plot_type == PlotType::Scatter {
            optional_picker(
                ui,
                picks,
                "Colour by",
                "Group",
                columns.matching(|kind| numerical(kind) || kind == FieldKind::Timestamp),
                &mut self.draft.general.point_color,
            );
            if !self.draft.general.point_color.is_empty() {
                ui.weak(
                    "Each point takes the colour of its number or time, or grey without \
                     one. Points are drawn in a mixed order, so that neither high nor late \
                     values cover the others. Groups then have no colours of their own: \
                     show them as panels to tell them apart.",
                );
                if self.applied.components.shows_density(plot_type) {
                    ui.weak("Not shown while Components is set to density cells.");
                }
            }
        }
        if plot_type.takes_units() {
            optional_picker(
                ui,
                picks,
                "One value per",
                "Every reading",
                columns.matching(|_| true),
                &mut self.draft.general.unit,
            );
            ui.weak(
                "Choose what counts once, such as a household or monitor: the mean of its \
                 readings in each category and group is taken first. Otherwise every reading \
                 counts as if it were independent, which makes intervals far too narrow.",
            );
        }
    }

    /// Whether a bar plot shows values of its Y columns or how many rows
    /// there are, and the choices for rows; true where it counts them.
    fn bars_of_rows(
        &mut self,
        ui: &mut egui::Ui,
        columns: &Columns<'_>,
        picks: &mut Picks<'_>,
    ) -> bool {
        let groups = &self.draft.groups;
        let general = &mut self.draft.general;
        let before = general.count_rows;
        ui.label("Bars show");
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut general.count_rows, false, "Values of a column");
            ui.radio_value(&mut general.count_rows, true, "How many rows")
                .on_hover_text(
                    "Counts and shares, such as the share of households using each fuel, from \
                     text answers or any other column",
                );
        });
        if general.count_rows != before {
            match general.count_rows {
                true => general.y.clear(),
                false => {
                    let allowed = columns
                        .matching(|kind| general.plot_type.allows_x(kind))
                        .fields;
                    general.x.retain(|field| allowed.contains(&field));
                }
            }
        }
        if !general.count_rows {
            return false;
        }
        multi_picker(
            ui,
            picks,
            "Categories (X axis)",
            columns.matching(|_| true),
            &mut general.x,
        );
        optional_picker(
            ui,
            picks,
            "Count each … once",
            "Every row",
            columns.matching(|_| true),
            &mut general.unit,
        );
        ui.weak(
            "Choose what counts once in each category and group, such as a household visited \
             several times. Otherwise each row counts.",
        );
        // Only a category or a grouping column can hold them.
        let answers = Choices::only(
            columns
                .matching(|kind| kind == FieldKind::Text)
                .fields
                .into_iter()
                .filter(|field| general.x.contains(field) || groups.contains(*field)),
        );
        if !answers.fields.is_empty() || !general.answers_in.is_empty() {
            optional_picker(
                ui,
                &mut Picks::default(),
                "Several answers in",
                "No column",
                answers,
                &mut general.answers_in,
            );
            if !general.answers_in.is_empty() {
                choose(
                    ui,
                    "Separated by",
                    &mut general.answer_separator,
                    AnswerSeparator::ALL,
                    AnswerSeparator::label,
                );
                ui.weak(
                    "A cell such as firewood lpg counts under both, so the bars of a category \
                     can add up to more than its rows, and stand side by side. ODK's own values \
                     are separated by spaces, and its labels by semicolons.",
                );
            }
        }
        ui.checkbox(&mut general.no_answer, "Show blanks as “No answer”")
            .on_hover_text(
                "Rows blank in a category or grouping column get a bar of their own, and count \
                 in the shares. Unticked, they are left out of both, and Components says how \
                 many.",
            );
        true
    }

    /// The columns of a timeline, and how long a silence is no gap.
    fn timeline(&mut self, ui: &mut egui::Ui, columns: &Columns<'_>, picks: &mut Picks<'_>) {
        let general = &mut self.draft.general;
        required_picker(
            ui,
            picks,
            "Time (X axis)",
            columns.matching(|kind| kind == FieldKind::Timestamp),
            &mut general.x,
        );
        multi_picker(
            ui,
            picks,
            "Rows",
            columns.matching(|_| true),
            &mut general.rows,
        );
        ui.weak(
            "One row for each value, or combination of values, of any columns: household, \
             monitor, stove, village.",
        );
        required_picker(
            ui,
            picks,
            "State (colour)",
            columns.matching(|kind| !matches!(kind, FieldKind::Timestamp | FieldKind::Duration)),
            &mut general.state,
        );
        ui.weak(
            "Text, yes or no, or a few codes. Make a number into states first, with a \
             calculated column such as if(pm25 > 35, \"high\", \"low\").",
        );
        optional_picker(
            ui,
            picks,
            "Monitor",
            "Each file or identifier",
            columns.matching(|_| true),
            &mut general.monitor,
        );
        ui.weak(
            "What each reading is from. Choose its column if one file holds the readings of \
             several monitors, or their states would run into each other.",
        );
        let mut typed = general.gap_minutes.is_some();
        if ui
            .checkbox(&mut typed, "Set how long a silence is a gap")
            .on_hover_text(
                "A state lasts until its monitor's next reading. After a gap it does not: the \
                 time is left blank.",
            )
            .changed()
        {
            general.gap_minutes = typed.then_some(60);
        }
        match &mut general.gap_minutes {
            Some(minutes) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Longer than");
                    ui.add(
                        egui::DragValue::new(minutes)
                            .range(PlotGeneral::GAP_MINUTES)
                            .suffix(" min"),
                    );
                });
            }
            None => {
                ui.weak("Unticked, a gap is longer than twice the monitor's usual time between readings.");
            }
        }
    }

    /// The columns of an estimates plot. Choosing the estimate finds its
    /// interval's columns by their names; after that they are the user's.
    fn estimates(
        &mut self,
        ui: &mut egui::Ui,
        columns: &Columns<'_>,
        picks: &mut Picks<'_>,
        type_changed: bool,
    ) {
        let general = &mut self.draft.general;
        multi_picker(
            ui,
            picks,
            "Rows named by",
            columns.matching(heatmap_axis),
            &mut general.x,
        );
        let before = general.y.clone();
        required_picker(
            ui,
            picks,
            "Estimate",
            columns.matching(numerical),
            &mut general.y,
        );
        if general.y != before || type_changed {
            let numbers: Vec<String> = columns
                .matching(numerical)
                .fields
                .into_iter()
                .cloned()
                .collect();
            let found = general
                .y
                .first()
                .and_then(|estimate| interval_of(estimate, &numbers));
            let (low, high) = found.unzip();
            general.low = low.into_iter().collect();
            general.high = high.into_iter().collect();
        }
        for (label, field) in [
            ("Interval from", &mut general.low),
            ("Interval to", &mut general.high),
        ] {
            optional_picker(ui, picks, label, "None", columns.matching(numerical), field);
        }
        ui.weak(
            "Each table row is drawn as it is: an estimate and its interval, from Aggregate or \
             from a CSV made in R or Python. The interval's columns are found by name where they \
             can be. Rows stand in the table's order.",
        );
    }

    /// The shown box or bar plot's categories, to leave out and reorder;
    /// `categories` holds the X columns the shown plot was prepared with and
    /// its category names.
    fn categories(
        &mut self,
        ui: &mut egui::Ui,
        categories: Option<&(Vec<String>, Vec<String>)>,
    ) -> Option<PlotEdit> {
        let applied = &self.applied;
        if !applied.general.plot_type.lists_categories()
            || applied.general.x.is_empty()
            || self.draft.general != applied.general
        {
            return None;
        }
        ui.separator();
        ui.strong("Categories shown");
        let names = match categories {
            Some((x, names)) if *x == applied.general.x => names,
            _ => {
                ui.weak("Show the plot to list its categories.");
                return None;
            }
        };
        if applied.components.bar_order != BarOrder::Categories {
            match applied.general.plot_type {
                PlotType::Bar => ui.weak(
                    "Bars are sorted by value under Components; this order applies with \
                     Category order.",
                ),
                PlotType::Estimates => ui.weak(
                    "Rows are sorted by value under Components; this order applies with \
                     Table order.",
                ),
                _ => ui.weak(""),
            };
        }
        let components = &mut self.draft.components;
        category_list(ui, names, components);
        let shown = names
            .iter()
            .filter(|name| !components.hidden_categories.contains(*name))
            .count();
        if shown == 0 {
            ui.colored_label(ui.visuals().warn_fg_color, "Tick at least one category.");
        }
        let changed = components.category_order != applied.components.category_order
            || components.hidden_categories != applied.components.hidden_categories;
        ui.add_enabled(shown > 0 && changed, egui::Button::new("Apply categories"))
            .clicked()
            .then(|| PlotEdit::Components {
                // Only the categories; other component drafts wait for
                // their own Apply.
                settings: Box::new(PlotComponents {
                    category_order: components.category_order.clone(),
                    hidden_categories: components.hidden_categories.clone(),
                    ..applied.components.clone()
                }),
            })
    }

    fn grouping(&mut self, ui: &mut egui::Ui, columns: &Columns<'_>, picks: &mut Picks<'_>) {
        multi_picker(
            ui,
            picks,
            "Group by",
            columns.matching(|_| true),
            &mut self.draft.groups,
        );
    }
}

/// One optional column, captioned `none` while there is none.
fn optional_picker(
    ui: &mut egui::Ui,
    picks: &mut Picks<'_>,
    label: &str,
    none: &str,
    choices: Choices<'_>,
    selected: &mut Vec<String>,
) {
    if let Some(name) = picks.arrived(label, &choices.fields) {
        *selected = vec![name];
    }
    ui.label(label);
    let caption = selected.first().map_or(none, |field| heading(field));
    egui::ComboBox::from_id_salt(label)
        .selected_text(caption)
        .show_ui(ui, |ui| {
            let search = super::column_search(ui, label);
            if search.is_empty() && ui.selectable_label(selected.is_empty(), none).clicked() {
                selected.clear();
            }
            if picks.elsewhere() {
                let ticked = |name: &str| selected.first().is_some_and(|field| field == name);
                match picks.list(ui, label, &search, &choices.accepts, ticked) {
                    Some(Pick::Add(name)) => *selected = vec![name],
                    Some(Pick::Remove(_)) => selected.clear(),
                    None => {}
                }
                return;
            }
            for field in choices.fields {
                if !super::column_matches(&search, field, heading(field)) {
                    continue;
                }
                let chosen = selected.first() == Some(field);
                if ui.selectable_label(chosen, heading(field)).clicked() {
                    *selected = vec![field.clone()];
                }
            }
        });
}

/// One column that must be chosen, such as a heatmap's rows.
fn required_picker(
    ui: &mut egui::Ui,
    picks: &mut Picks<'_>,
    label: &str,
    choices: Choices<'_>,
    selected: &mut Vec<String>,
) {
    if let Some(name) = picks.arrived(label, &choices.fields) {
        *selected = vec![name];
    }
    ui.label(label);
    let caption = selected
        .first()
        .map_or("Choose a column", |field| heading(field));
    egui::ComboBox::from_id_salt(label)
        .selected_text(caption)
        .show_ui(ui, |ui| {
            let search = super::column_search(ui, label);
            if picks.elsewhere() {
                let ticked = |name: &str| selected.first().is_some_and(|field| field == name);
                match picks.list(ui, label, &search, &choices.accepts, ticked) {
                    Some(Pick::Add(name)) => *selected = vec![name],
                    Some(Pick::Remove(_)) => selected.clear(),
                    None => {}
                }
                return;
            }
            for field in choices.fields {
                if !super::column_matches(&search, field, heading(field)) {
                    continue;
                }
                let chosen = selected.first() == Some(field);
                if ui.selectable_label(chosen, heading(field)).clicked() {
                    *selected = vec![field.clone()];
                }
            }
        });
}

fn choose<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    choices: &[T],
    name: fn(T) -> &'static str,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
            .selected_text(name(*value))
            .height(320.0)
            .show_ui(ui, |ui| {
                for &choice in choices {
                    ui.selectable_value(value, choice, name(choice));
                }
            });
    });
}

/// Axis titles, limits and whether panels share their ranges.
fn axes_controls(
    ui: &mut egui::Ui,
    plot_type: PlotType,
    time_x: bool,
    agreement: bool,
    horizontal: bool,
    axes: &mut PlotAxes,
) {
    let numeric_x = !plot_type.categorical_x();
    let numeric_y = !matches!(plot_type, PlotType::Heatmap | PlotType::Timeline);
    let dated = matches!(plot_type, PlotType::Line | PlotType::Timeline) && time_x;
    let x_hint = match dated {
        true => "2026-03-01 06:30",
        false => "automatic",
    };
    let width = (ui.available_width() - 70.0).max(80.0);
    let field = |ui: &mut egui::Ui, enabled: bool, label: &str, value: &mut String, hint: &str| {
        ui.add_enabled(enabled, egui::Label::new(label));
        ui.add_enabled(
            enabled,
            egui::TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(width),
        )
        .on_disabled_hover_text("Categories always show in full.");
        ui.end_row();
    };
    ui.weak("Axis titles are set under Style.");
    ui.label("Limits");
    egui::Grid::new("axis_limits")
        .num_columns(2)
        .show(ui, |ui| {
            if horizontal {
                // On their side, bars' value limits are along X.
                field(ui, true, "X from", &mut axes.y_min, "automatic");
                field(ui, true, "X to", &mut axes.y_max, "automatic");
                field(ui, false, "Y from", &mut axes.x_min, x_hint);
                field(ui, false, "Y to", &mut axes.x_max, x_hint);
            } else {
                field(ui, numeric_x, "X from", &mut axes.x_min, x_hint);
                field(ui, numeric_x, "X to", &mut axes.x_max, x_hint);
                field(ui, numeric_y, "Y from", &mut axes.y_min, "automatic");
                field(ui, numeric_y, "Y to", &mut axes.y_max, "automatic");
            }
        });
    if plot_type == PlotType::Timeline && !time_x {
        ui.weak("Hours of the day, from 0 to 24.");
    }
    if dated {
        ui.weak("Times are dates such as 2026-03-01, optionally with a time.");
    }
    if plot_type == PlotType::Map {
        ui.weak(
            "Longitude and latitude in degrees. A map keeps its true proportions: the \
             typed area shows in full, centred, and one side widens to fill the plot.",
        );
    }
    ui.separator();
    ui.label("Scale");
    let why = if agreement {
        "An agreement plot's differences can be negative, so its axes stay linear."
    } else {
        "Times, categories and heatmap rows have no log scale."
    };
    ui.horizontal(|ui| {
        if horizontal {
            // The value axis's log scale, kept as Y, shows along X.
            ui.add(egui::Checkbox::new(&mut axes.y_log, "Log X"));
            ui.add_enabled(false, egui::Checkbox::new(&mut axes.x_log, "Log Y"))
                .on_disabled_hover_text(why);
            return;
        }
        ui.add_enabled(
            PlotAxes::x_log_applies(plot_type, time_x) && !agreement,
            egui::Checkbox::new(&mut axes.x_log, "Log X"),
        )
        .on_disabled_hover_text(why);
        ui.add_enabled(
            PlotAxes::y_log_applies(plot_type) && !agreement,
            egui::Checkbox::new(&mut axes.y_log, "Log Y"),
        )
        .on_disabled_hover_text(why);
    });
    if axes.x_log || axes.y_log {
        ui.weak("Values at or below zero are left out on a log axis.");
    }
    ui.separator();
    ui.label("Panels");
    ui.add_enabled(
        numeric_x,
        egui::Checkbox::new(&mut axes.share_x, "Share X range"),
    )
    .on_disabled_hover_text("Categories always show in full.");
    ui.add_enabled(
        plot_type != PlotType::Timeline,
        egui::Checkbox::new(&mut axes.share_y, "Share Y range"),
    )
    .on_hover_text("Off, each panel fits its own readings. Typed limits apply to every panel.")
    .on_disabled_hover_text("Each panel has the rows of its own readings.");
}

/// Lines and shaded ranges at fixed values, such as guideline levels.
fn references_controls(
    ui: &mut egui::Ui,
    plot_type: PlotType,
    time_x: bool,
    horizontal: bool,
    references: &mut PlotReferences,
) {
    let categorical = plot_type.lists_categories();
    if horizontal {
        ui.weak("With values along X, lines at Y values run up the plot.");
    }
    let width = (ui.available_width() - 70.0).max(80.0);
    let mut remove = None;
    for (index, line) in references.lines.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Line {}", index + 1));
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
            });
            egui::ComboBox::from_id_salt("reference_axis")
                .selected_text(line.axis.label())
                .show_ui(ui, |ui| {
                    for &axis in ReferenceAxis::ALL {
                        ui.selectable_value(&mut line.axis, axis, axis.label());
                    }
                });
            let hint = match (line.axis, plot_type) {
                (ReferenceAxis::X, PlotType::Line | PlotType::Timeline) if time_x => {
                    "2026-03-01 06:30"
                }
                _ => "15",
            };
            egui::Grid::new("reference_values")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, value, hint) in [
                        ("At", &mut line.value, hint),
                        ("To", &mut line.to, "empty for a line"),
                        ("Label", &mut line.label, "none"),
                    ] {
                        ui.label(label);
                        let field = ui.add(
                            egui::TextEdit::singleline(value)
                                .hint_text(hint)
                                .desired_width(width),
                        );
                        if label == "Label" {
                            field.on_hover_text(style_editor::ESCAPES);
                        }
                        ui.end_row();
                    }
                });
            ui.horizontal_wrapped(|ui| {
                ui.label("Colour");
                ui.color_edit_button_srgb(&mut line.color);
                egui::ComboBox::from_id_salt("reference_style")
                    .selected_text(line.style.label())
                    .show_ui(ui, |ui| {
                        for &style in LineStyle::ALL {
                            ui.selectable_value(&mut line.style, style, style.label());
                        }
                    });
            });
            if categorical && line.axis == ReferenceAxis::X {
                ui.weak("Vertical lines are not drawn over categories.");
            }
            ui.separator();
        });
    }
    if let Some(index) = remove {
        references.lines.remove(index);
    }
    if ui.button("Add reference line").clicked() {
        references.lines.push(ReferenceLine::default());
    }
    ui.weak(
        "A value in To shades the range between the two. On a time axis, values are dates \
         such as 2026-03-01, optionally with a time.",
    );
}

/// Settings for the marks of the plot type that is drawn.
/// A map's background image: added from a file, placed by its GeoTIFF tags,
/// world file or typed bounds, with its opacity.
/// A map background being fetched from a tile server in the background,
/// and the outcome of the last fetch.
#[derive(Default)]
pub(super) struct MapTiles {
    fetch: Option<MapFetch>,
    message: String,
    failed: bool,
}

struct MapFetch {
    view: u64,
    host: String,
    receiver: mpsc::Receiver<Result<MapBackground>>,
    cancelled: Arc<AtomicBool>,
}

impl MapTiles {
    /// Collect a finished fetch for `view`, to put into its draft.
    fn finished(&mut self, view: u64) -> Option<Result<MapBackground>> {
        let fetch = self.fetch.as_ref().filter(|fetch| fetch.view == view)?;
        let result = match fetch.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Fetching the map background stopped"))
            }
        };
        self.fetch = None;
        Some(result)
    }

    fn start(&mut self, view: u64, source: TileSource, window: MapWindow, ctx: &egui::Context) {
        if let Some(fetch) = self.fetch.take() {
            fetch.cancelled.store(true, Ordering::Relaxed);
        }
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let ctx = ctx.clone();
        let host = source.host().to_owned();
        std::thread::spawn(move || {
            let result = crate::map_tiles::fetch(&source, window.bounds, window.width, &stop);
            let _ = sender.send(result);
            ctx.request_repaint();
        });
        self.message.clear();
        self.failed = false;
        self.fetch = Some(MapFetch {
            view,
            host,
            receiver,
            cancelled,
        });
    }

    fn cancel(&mut self) {
        if let Some(fetch) = self.fetch.take() {
            fetch.cancelled.store(true, Ordering::Relaxed);
            self.message = "Fetching the map background was cancelled.".into();
            self.failed = false;
        }
    }
}

/// What the Background image controls need to fetch a web map, and what
/// they ask for.
struct TileContext<'a> {
    /// The area the shown map shows, if it is shown.
    window: Option<MapWindow>,
    settings: &'a mut MapTileSettings,
    /// The server being fetched from for this view.
    fetching: Option<String>,
    message: &'a str,
    failed: bool,
    start: Option<TileSource>,
    cancel: bool,
}

fn map_background_controls(
    ui: &mut egui::Ui,
    background: &mut Option<MapBackground>,
    tiles: &mut TileContext,
) {
    ui.separator();
    ui.label("Background image");
    let error_id = ui.id().with("map_background_error");
    let mut remove = false;
    if let Some(image) = background.as_mut() {
        ui.horizontal_wrapped(|ui| {
            ui.label(&image.file);
            let bytes = image.image.kept_bytes() as f64;
            ui.weak(if bytes >= 1e6 {
                format!("({:.1} MB in the view)", bytes / 1e6)
            } else {
                format!("({:.0} kB in the view)", (bytes / 1e3).ceil())
            });
            remove = ui.small_button("Remove").clicked();
        });
        egui::Grid::new("map_background_bounds")
            .num_columns(4)
            .show(ui, |ui| {
                let [west, south, east, north] = &mut image.bounds;
                for (row, [(first, first_value), (second, second_value)]) in [
                    [("West", west), ("East", east)],
                    [("South", south), ("North", north)],
                ]
                .into_iter()
                .enumerate()
                {
                    let range = if row == 0 {
                        -180.0..=180.0
                    } else {
                        -90.0..=90.0
                    };
                    for (label, value) in [(first, first_value), (second, second_value)] {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(value)
                                .range(range.clone())
                                .speed(0.0001)
                                .max_decimals(6)
                                .suffix("°"),
                        );
                    }
                    ui.end_row();
                }
            });
        if !image.placed() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Type the image's edges in degrees: it came without GeoTIFF tags or a \
                 world file to place it.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut image.opacity, 0..=100).suffix("%"));
        });
        ui.checkbox(&mut image.fit, "Fit map to it");
        ui.horizontal_wrapped(|ui| {
            ui.label("Credit");
            ui.add(
                egui::TextEdit::singleline(&mut image.credit)
                    .hint_text("as the image's source asks")
                    .desired_width(ui.available_width().max(80.0)),
            );
        });
    } else if ui.button("Add image…").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "tif", "tiff"])
            .set_title("Map background")
            .pick_file()
        {
            let message = match MapBackground::read(&path) {
                Ok(image) => {
                    *background = Some(image);
                    String::new()
                }
                Err(error) => format!("{error:#}"),
            };
            ui.data_mut(|data| data.insert_temp(error_id, message));
        }
    }
    if remove {
        *background = None;
    }
    let message: String = ui.data_mut(|data| data.get_temp(error_id).unwrap_or_default());
    if !message.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    ui.weak(
        "A basemap, aerial photo or site plan beneath the map: a GeoTIFF, or a PNG, \
         JPEG or TIFF with a world file (.pgw, .jgw, .tfw, .wld) beside it, in \
         longitude and latitude or Web Mercator; or type its edges. Images are kept in \
         the view, at most 4096 pixels a side.",
    );
    web_map_controls(ui, tiles);
}

/// Fetching a web map for the area the map shows: from OpenStreetMap or a
/// custom tile address, kept in the app's settings.
fn web_map_controls(ui: &mut egui::Ui, tiles: &mut TileContext) {
    ui.add_space(4.0);
    ui.label("Web map");
    let settings = &mut *tiles.settings;
    egui::ComboBox::from_id_salt("map_tile_source")
        .selected_text(if settings.custom {
            "Custom tile address"
        } else {
            "OpenStreetMap"
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.custom, false, "OpenStreetMap");
            ui.selectable_value(&mut settings.custom, true, "Custom tile address");
        });
    if settings.custom {
        ui.add(
            egui::TextEdit::singleline(&mut settings.url)
                .hint_text("https://…/{z}/{x}/{y}.png?key=…")
                .desired_width(ui.available_width().max(80.0)),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Credit");
            ui.add(
                egui::TextEdit::singleline(&mut settings.credit)
                    .hint_text("as the service's terms ask")
                    .desired_width(ui.available_width().max(80.0)),
            );
        });
        ui.weak(
            "A tile service you have a key for, or your institution's tile server. The \
             address is kept in this computer's settings, not in datasets.",
        );
    } else {
        ui.weak(
            "OpenStreetMap's tile servers are run by volunteers: fetch only the maps you \
             need. The map is credited © OpenStreetMap contributors.",
        );
    }
    let source = settings.source();
    if let Some(host) = &tiles.fetching {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.label(format!("Fetching map tiles from {host}…"));
            tiles.cancel = ui.small_button("Cancel").clicked();
        });
    } else {
        let ready = tiles.window.is_some() && source.is_ok();
        let button = ui
            .add_enabled(ready, egui::Button::new("Fetch map for the area shown"))
            .on_disabled_hover_text(match (&source, tiles.window) {
                (Err(error), _) => error.to_string(),
                (_, None) => "Show the map first: the area it shows is fetched".into(),
                _ => String::new(),
            });
        if button.clicked() {
            tiles.start = source.as_ref().ok().cloned();
        }
        if let Ok(source) = &source {
            ui.weak(format!(
                "Sends the map's edges, not your readings, to {}: about where your \
                 readings were taken. Replaces the background; Apply to keep it.",
                source.host()
            ));
        }
    }
    if !tiles.message.is_empty() {
        let color = if tiles.failed {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().weak_text_color()
        };
        ui.colored_label(color, tiles.message);
    }
}

/// A map's GeoJSON overlays: added from files, each with its colour, fill,
/// labels and whether the map fits to it.
fn map_overlay_controls(ui: &mut egui::Ui, overlays: &mut Vec<MapOverlay>) {
    ui.separator();
    ui.label("Overlays");
    let error_id = ui.id().with("map_overlay_error");
    let mut remove = None;
    for (index, overlay) in overlays.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.color_edit_button_srgb(&mut overlay.color);
                ui.label(&overlay.file);
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if !overlay.shapes.polygons.is_empty() {
                    ui.checkbox(&mut overlay.fill, "Fill");
                }
                ui.checkbox(&mut overlay.fit, "Fit map to it");
            });
            let properties = overlay.shapes.point_properties();
            if !properties.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Label points by");
                    let shown = if overlay.labels.is_empty() {
                        "None"
                    } else {
                        overlay.labels.as_str()
                    };
                    egui::ComboBox::from_id_salt("labels")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut overlay.labels, String::new(), "None");
                            for property in properties {
                                let label = property.clone();
                                ui.selectable_value(&mut overlay.labels, property, label);
                            }
                        });
                });
            }
        });
    }
    if let Some(index) = remove {
        overlays.remove(index);
    }
    if ui.button("Add GeoJSON…").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("GeoJSON", &["geojson", "json"])
            .set_title("Map overlay")
            .pick_file()
        {
            let message = match MapOverlay::read(&path) {
                Ok(overlay) => {
                    overlays.push(overlay);
                    String::new()
                }
                Err(error) => format!("{error:#}"),
            };
            ui.data_mut(|data| data.insert_temp(error_id, message));
        }
    }
    let message: String = ui.data_mut(|data| data.get_temp(error_id).unwrap_or_default());
    if !message.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    ui.weak(
        "Boundaries, roads or sites from a GeoJSON file in longitude and latitude \
         (WGS 84), drawn beneath the readings. The shapes are kept in the view, so it \
         draws the same after the file moves.",
    );
}

/// What a timeline tells beside its picture: its gaps, and where a row's
/// sources disagree or fall silent.
fn timeline_notes(ui: &mut egui::Ui, told: &crate::line_plot::Told) {
    let lasting = crate::length::rough;
    if let Some((least, most)) = told.gap {
        ui.weak(match least == most {
            true => format!("Silences longer than {} are left blank.", lasting(least)),
            false => format!(
                "Silences longer than {} to {}, by monitor, are left blank.",
                lasting(least),
                lasting(most)
            ),
        });
    }
    let of_all = |time: i64| 100.0 * time as f64 / told.known.max(1) as f64;
    if told.several > 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "More than one state at once for {} ({:.1}% of the time shown): some rows hold \
                 several monitors that disagree. Add a column to Rows, such as the household \
                 or the monitor, to tell them apart.",
                lasting(told.several),
                of_all(told.several)
            ),
        );
    }
    if told.partly > 0 {
        ui.weak(format!(
            "Thin blocks, {} ({:.1}%): some of the row's monitors were silent.",
            lasting(told.partly),
            of_all(told.partly)
        ));
    }
    if told.blank > 0 {
        ui.weak(format!(
            "{} with a blank state, left blank.",
            match told.blank {
                1 => "1 reading".to_owned(),
                readings => format!("{readings} readings"),
            }
        ));
    }
}

/// What a plot that counts rows leaves out, and why its bars do not stack.
fn counted_notes(
    general: &PlotGeneral,
    left_out: crate::line_plot::LeftOut,
    beside: Option<crate::render::Beside>,
) -> Vec<String> {
    let mut notes = Vec::new();
    let unit = general.unit().map(|unit| heading(unit));
    if left_out.rows > 0 {
        let mut note = match left_out.rows {
            1 => "1 row is left out".to_owned(),
            rows => format!("{rows} rows are left out"),
        };
        note += ": blank in a category, grouping or counted column.";
        if let (Some(unit), units @ 1..) = (unit, left_out.units) {
            note += &format!(" {units} of {unit} have no other row.");
        }
        notes.push(note);
    }
    match beside {
        None => {}
        Some(crate::render::Beside::Groups) => notes.push(
            "Bars stand side by side: each group's shares have a whole of their own.".to_owned(),
        ),
        Some(crate::render::Beside::Repeated) => notes.push(format!(
            "Bars stand side by side: the same {} can count in several bars of a category, so a \
             stack would be higher than their number.",
            unit.unwrap_or("row")
        )),
    }
    notes
}

/// The choices of a bar plot that counts rows.
fn row_controls(ui: &mut egui::Ui, components: &mut PlotComponents, general: &PlotGeneral) {
    choose(
        ui,
        "Show",
        &mut components.row_share,
        RowShare::ALL,
        RowShare::label,
    );
    ui.weak(match components.row_share {
        RowShare::Count => "How many there are.",
        RowShare::Category => "In percent of those in the category: 100% over its groups.",
        RowShare::Group => "In percent of those in the group: 100% over the categories.",
        RowShare::All => "In percent of all in the plot, or in the panel.",
    });
    if components.row_share != RowShare::Count && !general.answers_in.is_empty() {
        ui.weak("With several answers they can add up to more.");
    }
    choose(
        ui,
        "Style",
        &mut components.bar_style,
        BarStyle::ALL,
        BarStyle::label,
    );
    ui.checkbox(&mut components.horizontal, "Horizontal")
        .on_hover_text("Categories down the Y axis and values along X.");
    choose(
        ui,
        "Order",
        &mut components.bar_order,
        BarOrder::ALL,
        BarOrder::label,
    );
    let stacks = components.bar_style == BarStyle::Bars
        && components.row_share.stacks()
        && general.answers_in.is_empty();
    ui.add_enabled(
        stacks,
        egui::Checkbox::new(&mut components.stacked_bars, "Stack groups"),
    )
    .on_disabled_hover_text(
        "Points, shares of each group and columns of several answers stand side by side.",
    );
    let shares = components.row_share != RowShare::Count;
    let mut intervals = components.error_bars == ErrorBars::Ci95;
    let stacked = components.stacks_rows() && stacks;
    if ui
        .add_enabled(
            shares && !stacked,
            egui::Checkbox::new(&mut intervals, "95% intervals"),
        )
        .on_hover_text("Wilson's confidence interval of each share, which stays within 0 to 100%")
        .on_disabled_hover_text("Intervals show on shares side by side.")
        .changed()
    {
        components.error_bars = match intervals {
            true => ErrorBars::Ci95,
            false => ErrorBars::None,
        };
    }
    if shares && !stacked && intervals && general.unit.is_empty() {
        ui.weak(
            "Intervals take each row as independent. Where households have several rows, set \
             Count each … once under General.",
        );
    }
    ui.checkbox(&mut components.show_counts, "Write group sizes")
        .on_hover_text(
            "n = 24 under each category: how many there are in it, each once, over all groups. \
             Shares of each group say how many of the group's, such as n = 12/22, 13/28 in the \
             legend's order",
        );
}

/// The values over boxes and bars, and how many there are.
fn value_controls(ui: &mut egui::Ui, plot_type: PlotType, components: &mut PlotComponents) {
    let takes = components.takes_points(plot_type);
    ui.add_enabled(
        takes,
        egui::Checkbox::new(&mut components.show_points, "Show points"),
    )
    .on_hover_text(
        "Draw each value over its box or bar, spread sideways where many are alike, in the \
         same places each time",
    )
    .on_disabled_hover_text(
        "Points show on boxes, and on unstacked bars that are not sums or counts.",
    );
    if takes && components.show_points {
        ui.horizontal(|ui| {
            ui.label("Size");
            ui.add(
                egui::DragValue::new(&mut components.marker_size)
                    .range(PlotComponents::MARKER_SIZE),
            );
            ui.label("Opacity");
            ui.add(
                egui::DragValue::new(&mut components.marker_opacity)
                    .range(PlotComponents::OPACITY)
                    .suffix("%"),
            );
        });
    }
    ui.checkbox(&mut components.show_counts, "Write group sizes")
        .on_hover_text(
            "n = 24 under each category: how many values are in it, readings or, with One \
             value per, households or monitors. With several groups, one number for each in \
             the legend's order",
        );
}

/// Which percentile, where a statistic is one.
fn percentile_controls(ui: &mut egui::Ui, statistic: BarStatistic, percentile: &mut Percentile) {
    if statistic != BarStatistic::Percentile {
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Which");
        let mut level = percentile.level();
        let shown = egui::DragValue::new(&mut level)
            .range(0.1..=99.9)
            .speed(0.5)
            .max_decimals(1);
        if ui.add(shown).changed() {
            // To the tenth shown.
            if let Ok(chosen) = Percentile::new((level * 10.0).round() / 10.0) {
                *percentile = chosen;
            }
        }
    })
    .response
    .on_hover_text("Interpolated linearly between readings, as quartiles are");
}

/// The typed ends of a colour scale.
fn color_limits(ui: &mut egui::Ui, from: &mut String, to: &mut String) {
    let width = (ui.available_width() - 70.0).max(80.0);
    egui::Grid::new("color_limits")
        .num_columns(2)
        .show(ui, |ui| {
            for (label, value) in [("Colour from", from), ("Colour to", to)] {
                ui.label(label);
                ui.add(
                    egui::TextEdit::singleline(value)
                        .hint_text("automatic")
                        .desired_width(width),
                );
                ui.end_row();
            }
        });
}

fn components_controls(
    ui: &mut egui::Ui,
    plot_type: PlotType,
    components: &mut PlotComponents,
    // Whether a scatter plot has a colour column.
    colored: bool,
    tiles: &mut TileContext,
) {
    let number = |ui: &mut egui::Ui, label: &str, value: &mut u32, range, suffix: &str| {
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            ui.add(egui::DragValue::new(value).range(range).suffix(suffix));
        });
    };
    match plot_type {
        PlotType::Timeline => {
            ui.checkbox(&mut components.day_rows, "One row for each day")
                .on_hover_text(
                    "Over the hours from 0 to 24, to see whether something happens at the same \
                     time every day",
                );
            if components.day_rows {
                ui.weak("Best for one household at a time: filter to it, or give each a panel.");
            } else {
                choose(
                    ui,
                    "Order of rows",
                    &mut components.row_order,
                    RowOrder::ALL,
                    RowOrder::label,
                );
            }
            ui.weak(
                "A state's colour is set under Style › Series. A spell too short to see is \
                 drawn one pixel wide, on top of longer ones.",
            );
        }
        PlotType::Events => {
            let events = &mut components.events;
            choose(
                ui,
                "Events from",
                &mut events.source,
                EventSource::ALL,
                EventSource::label,
            );
            match events.source {
                EventSource::Level => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Level");
                        ui.add(
                            egui::TextEdit::singleline(&mut events.level)
                                .hint_text("required")
                                .desired_width(80.0),
                        );
                    });
                    number(
                        ui,
                        "Quiet gap",
                        &mut events.gap_minutes,
                        EventSettings::MINUTES,
                        " min",
                    );
                    ui.weak(
                        "An event starts where a reading rises above the level after none \
                         was above it for the quiet gap.",
                    );
                }
                EventSource::Marker => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Marker value");
                        ui.add(
                            egui::TextEdit::singleline(&mut events.marker_value)
                                .hint_text("any set value")
                                .desired_width(80.0),
                        );
                    });
                    ui.weak(
                        "An event starts where the marker column, chosen under General, \
                         changes to this value; left empty, where it changes to any value \
                         that is set (not missing, empty, zero or false).",
                    );
                }
            }
            ui.separator();
            number(
                ui,
                "Window before",
                &mut events.before_minutes,
                EventSettings::MINUTES,
                " min",
            );
            number(
                ui,
                "Window after",
                &mut events.after_minutes,
                EventSettings::MINUTES,
                " min",
            );
            ui.checkbox(&mut events.traces, "Each event's trace");
            choose(
                ui,
                "Summary line",
                &mut events.summary,
                PairSummary::ALL,
                PairSummary::label,
            );
            let bands: &[ErrorBand] = match events.summary {
                PairSummary::Mean | PairSummary::GeoMean => {
                    &[ErrorBand::None, ErrorBand::Sd, ErrorBand::Se, ErrorBand::Ci]
                }
                PairSummary::Median => &[ErrorBand::None, ErrorBand::Iqr],
                PairSummary::None => &[],
            };
            if !bands.is_empty() {
                choose(ui, "Band", &mut events.band, bands, ErrorBand::label);
                ui.weak(
                    "Across the events at each moment: around a mean, their standard \
                     deviation, standard error or 95% confidence interval (Student's t); \
                     around a geometric mean, those of the logarithms turned back; around a \
                     median, their interquartile range.",
                );
            }
            ui.weak("The traces' opacity and the band's are set under Style.");
        }
        PlotType::Paired => {
            choose(
                ui,
                "Statistic of each pair",
                &mut components.statistic,
                BarStatistic::ALL,
                BarStatistic::label,
            );
            percentile_controls(ui, components.statistic, &mut components.percentile);
            choose(
                ui,
                "Summary line",
                &mut components.pair_summary,
                PairSummary::ALL,
                PairSummary::label,
            );
            ui.weak(
                "The bold line runs through the mean, median or geometric mean of the pairs \
                 at each condition.",
            );
        }
        PlotType::Line => {
            choose(
                ui,
                "Band",
                &mut components.band,
                ErrorBand::ALL,
                ErrorBand::label,
            );
            ui.weak(
                "Standard deviation, standard error and confidence bands go around lines of \
                 an aggregated mean, from the std, se or ci columns the aggregation adds next \
                 to it. The interquartile range goes around lines of an aggregated median, \
                 from its q1 and q3 columns.",
            );
            ui.weak("Band opacity is set under Style, for all series.");
            ui.checkbox(&mut components.hide_isolated, "Hide isolated values")
                .on_hover_text(
                    "A value with no neighbour within the expected interval (such as an hour \
                     between two missing hours) has no line to draw. It is shown as a dot, or \
                     left out when ticked, as Matplotlib's plain line style leaves it out. \
                     The axis range still includes it.",
                );
        }
        PlotType::Scatter => {
            ui.weak("Markers' shape, size and opacity are set under Style.");
            ui.separator();
            choose(
                ui,
                "Show",
                &mut components.scatter_view,
                ScatterView::ALL,
                ScatterView::label,
            );
            let agreement = components.scatter_view == ScatterView::Agreement;
            if agreement {
                ui.weak(
                    "Each point shows the mean of its X and Y against Y − X, with each \
                     group's mean difference (bias) and its limits of agreement, \
                     bias ± 1.96 standard deviations.",
                );
            }
            choose(
                ui,
                "Marks",
                &mut components.scatter_marks,
                ScatterMarks::ALL,
                ScatterMarks::label,
            );
            let density = components.scatter_marks == ScatterMarks::Density;
            if density {
                number(
                    ui,
                    "Cells across and up",
                    &mut components.density_cells,
                    PlotComponents::DENSITY_CELLS,
                    "",
                );
                ui.checkbox(&mut components.log_density, "Log colour scale")
                    .on_hover_text(
                        "Tells sparse cells apart where a few cells hold most of the points",
                    );
                ui.weak(
                    "Each cell's colour is how many points fall in it, of every group in the \
                     panel, for plots with too many points to tell apart. Every panel has the \
                     same cells, so their counts compare. Fits and errors are still worked \
                     out from the points themselves.",
                );
            }
            if density || colored {
                color_limits(ui, &mut components.color_min, &mut components.color_max);
                ui.weak(
                    "The colour map is set under Style › Heatmap cells; values beyond typed \
                     limits take the end colours.",
                );
            }
            ui.separator();
            ui.checkbox(
                &mut components.identity_line,
                if agreement {
                    "Zero-difference line"
                } else {
                    "1:1 line (Y = X)"
                },
            );
            choose(
                ui,
                "Fitted line",
                &mut components.fit,
                ScatterFit::ALL,
                ScatterFit::label,
            );
            if components.fit == ScatterFit::Deming {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Error variance ratio, Y ÷ X");
                    ui.add(
                        egui::TextEdit::singleline(&mut components.error_ratio)
                            .hint_text("needed")
                            .desired_width(60.0),
                    );
                });
                ui.weak(
                    "The variance of Y's measurement errors divided by that of X's: 1 if both \
                     are equally noisy, 4 if Y's errors are twice as large. Two units of one \
                     sensor side by side show how noisy it is. On log axes it is of the errors \
                     of the logs, so 1 means the same percentage error.",
                );
            }
            if components.fit != ScatterFit::None {
                ui.checkbox(&mut components.fit_band, "95% confidence band")
                    .on_hover_text(
                        "How uncertain the line itself is, not how far single points lie from \
                         it. With the equation, the slope's and intercept's intervals are \
                         written too.",
                    );
                if components.fit_band {
                    ui.weak(
                        "It takes the points as independent. Readings minutes apart are not, \
                         so the band comes out too narrow: aggregate them first, such as to \
                         one value per household or day.",
                    );
                }
            }
            ui.checkbox(&mut components.trend, "Smooth trend (LOWESS)")
                .on_hover_text(
                    "A curve that follows the points without assuming a shape, and shows \
                     whether a straight line suits them. Outliers count less.",
                );
            if components.trend {
                number(
                    ui,
                    "Share of points for each part",
                    &mut components.trend_span,
                    PlotComponents::TREND_SPANS,
                    " %",
                );
            }
            ui.checkbox(
                &mut components.fit_summary,
                if agreement {
                    "Write bias, limits and fit in the plot"
                } else {
                    "Write equation and R² in the plot"
                },
            )
            .on_hover_text(
                "One line for each group, in its colour. A fit through zero reports R² \
                 against zero, as Excel does.",
            );
            ui.checkbox(
                &mut components.error_metrics,
                "Write bias, MAE and RMSE of Y − X",
            )
            .on_hover_text(
                "How far Y is from X, for each group, such as a sensor (Y) from a reference \
                 instrument (X): the mean difference (bias), the mean absolute difference \
                 and the root mean square difference, in Y's unit. Of the points as \
                 measured, also in the Bland–Altman view.",
            );
        }
        PlotType::Box => {
            ui.checkbox(&mut components.outliers, "Show outliers")
                .on_hover_text("Readings beyond the whiskers, which reach 1.5 times the interquartile range past the box.");
            ui.checkbox(&mut components.means, "Show means");
            ui.checkbox(&mut components.violin, "Violins")
                .on_hover_text(
                    "Draw each box as a violin: the shape of the readings' distribution (a \
                     kernel density estimate) from the lowest to the highest, around a slim \
                     box of the quartiles and median",
                );
            value_controls(ui, plot_type, components);
        }
        PlotType::Histogram => {
            choose(
                ui,
                "View",
                &mut components.histogram_view,
                HistogramView::ALL,
                HistogramView::label,
            );
            match components.histogram_view {
                HistogramView::Exceedance => {
                    ui.weak(
                        "Each group's share of readings above each value, as the complement \
                         of its cumulative distribution. A vertical reference line adds each \
                         group's share above it.",
                    );
                    return;
                }
                HistogramView::Ecdf => {
                    ui.weak(
                        "Each group's share of readings at or below each value: its empirical \
                         cumulative distribution. A vertical reference line adds each group's \
                         share at or below it.",
                    );
                    return;
                }
                HistogramView::Bins => {}
            }
            number(ui, "Bins", &mut components.bins, PlotComponents::BINS, "");
            choose(
                ui,
                "Layout",
                &mut components.histogram,
                HistogramLayout::ALL,
                HistogramLayout::label,
            );
            choose(
                ui,
                "Bar height",
                &mut components.scale,
                HistogramScale::ALL,
                HistogramScale::label,
            );
            ui.add_enabled_ui(components.scale != HistogramScale::Count, |ui| {
                choose(
                    ui,
                    "Share of",
                    &mut components.basis,
                    HistogramBasis::ALL,
                    HistogramBasis::label,
                );
            })
            .response
            .on_hover_text(
                "What percentages and densities divide by. Stacked bars of the whole \
                 panel add up to 100%; bars of each group compare their shapes.",
            )
            .on_disabled_hover_text("Counts are not divided.");
        }
        PlotType::Map => {
            choose(
                ui,
                "Marks",
                &mut components.map_marks,
                MapMarks::ALL,
                MapMarks::label,
            );
            match components.map_marks {
                MapMarks::Points => {
                    ui.weak("Each reading's point; the highest values are drawn on top.");
                }
                MapMarks::Tracks => {
                    ui.weak(
                        "Each source's readings joined in time order, as a route walked or \
                         driven with a personal monitor. A gap of more than five times the \
                         usual interval breaks the line.",
                    );
                }
                MapMarks::Grid => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Cell size");
                        ui.add(
                            egui::TextEdit::singleline(&mut components.map_cell)
                                .hint_text("automatic")
                                .desired_width(70.0),
                        );
                        ui.label("m");
                    });
                    choose(
                        ui,
                        "Cell statistic",
                        &mut components.cell_statistic,
                        BarStatistic::ALL,
                        BarStatistic::label,
                    );
                    percentile_controls(ui, components.cell_statistic, &mut components.percentile);
                    ui.weak(
                        "Square cells of the readings within them, about 40 across when \
                         the size is automatic. Without a colour column, each cell counts \
                         its readings.",
                    );
                }
            }
            ui.checkbox(&mut components.map_scale_bar, "Scale bar and north arrow");
            color_limits(ui, &mut components.color_min, &mut components.color_max);
            ui.weak(
                "With a colour column or a grid, the colour map is set under Style › \
                 Heatmap cells; values beyond typed limits take the end colours.",
            );
            map_overlay_controls(ui, &mut components.map_overlays);
            map_background_controls(ui, &mut components.map_background, tiles);
        }
        PlotType::Heatmap => {
            choose(
                ui,
                "Cell statistic",
                &mut components.cell_statistic,
                BarStatistic::ALL,
                BarStatistic::label,
            );
            percentile_controls(ui, components.cell_statistic, &mut components.percentile);
            ui.weak("The colour map is set under Style › Heatmap cells.");
            color_limits(ui, &mut components.color_min, &mut components.color_max);
            ui.weak(
                "The scale spans every panel's cells; values beyond typed limits take the \
                 end colours.",
            );
            ui.checkbox(&mut components.cell_values, "Write values in cells")
                .on_hover_text("Three significant figures, where every value fits its cell.");
            ui.horizontal_wrapped(|ui| {
                ui.label("Mark cells below");
                ui.add(
                    egui::TextEdit::singleline(&mut components.cell_below)
                        .hint_text("none")
                        .desired_width(60.0),
                )
                .on_hover_text("Cells whose value is below this are outlined in red.");
            });
        }
        PlotType::Estimates => {
            choose(
                ui,
                "No-effect line",
                &mut components.no_effect,
                NoEffect::ALL,
                NoEffect::label,
            );
            choose(
                ui,
                "Order",
                &mut components.bar_order,
                BarOrder::ALL,
                |order| match order {
                    BarOrder::Categories => "Table order",
                    order => order.label(),
                },
            );
            ui.checkbox(&mut components.upright_estimates, "Upright")
                .on_hover_text("Names along X and values up Y, rather than names down the side.");
            ui.add_enabled(
                !components.upright_estimates,
                egui::Checkbox::new(&mut components.write_estimates, "Write numbers"),
            )
            .on_hover_text(
                "Each estimate and its interval beside its row, such as 1.23 (0.98, 1.54), \
                 where the rows are tall enough for the text",
            )
            .on_disabled_hover_text("Numbers stand beside rows that run across the plot.");
            if components.write_estimates && !components.upright_estimates {
                ui.horizontal(|ui| {
                    let mut chosen = components.estimate_decimals.is_some();
                    ui.checkbox(&mut chosen, "Decimals")
                        .on_hover_text("Unticked, as many as the intervals' width deserves.");
                    match (chosen, &mut components.estimate_decimals) {
                        (false, decimals) => *decimals = None,
                        (true, Some(decimals)) => {
                            ui.add(egui::DragValue::new(decimals).range(PlotComponents::DECIMALS));
                        }
                        (true, decimals) => *decimals = Some(2),
                    }
                });
            }
            ui.weak(match components.upright_estimates {
                true => "For ratios, tick Log Y under Axes.",
                false => "For ratios, tick Log X under Axes.",
            });
        }
        PlotType::Bar => {
            choose(
                ui,
                "Statistic",
                &mut components.statistic,
                BarStatistic::ALL,
                BarStatistic::label,
            );
            percentile_controls(ui, components.statistic, &mut components.percentile);
            choose(
                ui,
                "Style",
                &mut components.bar_style,
                BarStyle::ALL,
                BarStyle::label,
            );
            ui.checkbox(&mut components.horizontal, "Horizontal")
                .on_hover_text(
                    "Categories down the Y axis and values along X. Value limits, the value \
                     axis's log scale and reference lines at values turn with the bars.",
                );
            choose(
                ui,
                "Order",
                &mut components.bar_order,
                BarOrder::ALL,
                BarOrder::label,
            );
            if components.bar_order != BarOrder::Categories {
                ui.weak("Categories by their mean across the groups.");
            }
            let points = components.bar_style == BarStyle::Points;
            ui.add_enabled(
                !points,
                egui::Checkbox::new(&mut components.stacked_bars, "Stack groups"),
            )
            .on_disabled_hover_text("Points sit side by side.");
            let means = components.takes_error_bars();
            ui.add_enabled_ui(means, |ui| {
                choose(
                    ui,
                    "Error bars",
                    &mut components.error_bars,
                    ErrorBars::ALL,
                    ErrorBars::label,
                );
            })
            .response
            .on_disabled_hover_text("Error bars show on unstacked bars or points of means.");
            value_controls(ui, plot_type, components);
        }
    }
    if components.shows_geometric_mean(plot_type) {
        ui.checkbox(
            &mut components.skip_nonpositive,
            "Leave out readings at or below zero",
        )
        .on_hover_text(
            "A geometric mean takes only readings above zero. Unticked, none is shown where \
             there are others. Leaving them out raises the mean.",
        );
    }
}

fn column_picker_popup(
    ui: &mut egui::Ui,
    id: &str,
    selected: impl Into<egui::WidgetText>,
    close_behavior: egui::PopupCloseBehavior,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let frame_height = egui::Frame::popup(ui.style()).total_margin().sum().y;
    let popup_height = (ui.ctx().screen_rect().height() * 0.75)
        .min(520.0)
        .min(ui.spacing().default_area_size.y);
    let height = (popup_height - frame_height).max(0.0);
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .height(height)
        .close_behavior(close_behavior)
        .show_ui(ui, |ui| {
            // ComboBox height is a maximum. Reserve the full list area even
            // when the current plot type only allows a few columns.
            ui.set_min_height(height);
            contents(ui);
        });
}

/// Whether the panels fill rows in turn or lie in rows and columns by their
/// variables, and which of these run down.
fn panel_grid_controls(ui: &mut egui::Ui, panel: &mut PlotPanel) {
    if !panel.enabled || panel.variables.is_empty() {
        return;
    }
    let mut rows = panel.grid.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.label("Arrange");
        ui.radio_value(&mut rows, false, "One after another")
            .on_hover_text("Each combination has a panel with its own title, row after row");
        ui.radio_value(&mut rows, true, "Rows and columns")
            .on_hover_text(
                "A column of panels for each value of some variables and a row for each value of \
                 the others, with titles along the top and the right. A combination without \
                 data keeps an empty panel.",
            );
    });
    if !rows {
        panel.grid = None;
        return;
    }
    // The last variable runs down until others are chosen.
    let variables = &panel.variables;
    let grid = panel.grid.get_or_insert_with(|| PanelGrid {
        down: variables.last().cloned().into_iter().collect(),
        ..PanelGrid::default()
    });
    let before = grid.down.clone();
    grid.down.retain(|field| variables.contains(field));
    if grid.down.is_empty() {
        grid.down.extend(variables.last().cloned());
    }
    egui::Grid::new("panel_grid_directions")
        .num_columns(2)
        .show(ui, |ui| {
            for field in variables {
                let mut down = grid.down.contains(field);
                ui.add(egui::Label::new(heading(field)).truncate())
                    .on_hover_text(field);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut down, false, "Across");
                    ui.radio_value(&mut down, true, "Down");
                });
                ui.end_row();
                if down != grid.down.contains(field) {
                    if down {
                        grid.down.push(field.clone());
                    } else {
                        grid.down.retain(|known| known != field);
                    }
                }
            }
        });
    // At least one runs down: in one row, the panels would lie one after
    // another. Orders name the columns and rows of other directions.
    if grid.down.is_empty() {
        grid.down.clone_from(&before);
    }
    grid.down
        .sort_by_key(|field| variables.iter().position(|known| known == field));
    if grid.down != before {
        grid.column_order.clear();
        grid.row_order.clear();
    }
}

fn multi_picker<Selection>(
    ui: &mut egui::Ui,
    picks: &mut Picks<'_>,
    label: &str,
    choices: Choices<'_>,
    selected: &mut Selection,
) where
    Selection: ColumnSelection,
{
    let Choices {
        fields: mut choices,
        accepts,
    } = choices;
    if let Some(name) = picks.arrived(label, &choices) {
        if !selected.contains_field(&name) {
            selected.set(&name, true);
        }
    }
    let current = selected.fields();
    let unavailable: Vec<_> = current
        .iter()
        .filter(|field| !choices.contains(field))
        .map(|field| (*field).clone())
        .collect();
    choices.extend(unavailable.iter());
    ui.label(label);
    let caption = match current.as_slice() {
        [] => "Choose columns".into(),
        [field] => heading(field).into(),
        fields => format!("{} columns selected", fields.len()),
    };
    if choices.is_empty() && !picks.elsewhere() {
        ui.weak("No eligible columns");
        return;
    }
    column_picker_popup(
        ui,
        label,
        caption,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            let search = super::column_search(ui, label);
            // Those chosen from elsewhere stay in sight, to untick.
            let mut own = false;
            for field in choices {
                if !super::column_matches(&search, field, heading(field)) {
                    continue;
                }
                if picks.elsewhere() {
                    if !selected.contains_field(field) || picks.lists(field) {
                        continue;
                    }
                    own = true;
                }
                let mut checked = selected.contains_field(field);
                let response = if unavailable.contains(field) {
                    ui.checkbox(&mut checked, format!("{} (unavailable)", heading(field)))
                } else {
                    ui.checkbox(&mut checked, heading(field))
                };
                if response.changed() {
                    selected.set(field, checked);
                }
            }
            if own {
                ui.separator();
            }
            let ticked = |name: &str| selected.contains_field(name);
            match picks.list(ui, label, &search, &accepts, ticked) {
                Some(Pick::Add(name)) => selected.set(&name, true),
                Some(Pick::Remove(name)) => selected.set(&name, false),
                None => {}
            }
        },
    );
}

/// A tick box for each category, to show or leave it out, with buttons to
/// move it up or down the axis.
fn category_list(ui: &mut egui::Ui, names: &[String], components: &mut PlotComponents) {
    let mut order = super::plot_render::ordered_categories(names, &components.category_order);
    let mut moved = None;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !components.hidden_categories.is_empty(),
                egui::Button::new("Show all"),
            )
            .clicked()
        {
            components.hidden_categories.clear();
        }
        if ui
            .add_enabled(
                !components.category_order.is_empty(),
                egui::Button::new("Reset order"),
            )
            .on_hover_text("Sort the categories by their values again")
            .clicked()
        {
            components.category_order.clear();
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("plot_categories")
        .max_height(220.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (position, &index) in order.iter().enumerate() {
                let name = &names[index];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui
                        .add_enabled(position > 0, egui::Button::new("⬆").small())
                        .on_hover_text("Move up")
                        .clicked()
                    {
                        moved = Some((position, position - 1));
                    }
                    if ui
                        .add_enabled(position + 1 < order.len(), egui::Button::new("⬇").small())
                        .on_hover_text("Move down")
                        .clicked()
                    {
                        moved = Some((position, position + 1));
                    }
                    let mut checked = !components.hidden_categories.contains(name);
                    if ui.checkbox(&mut checked, name.as_str()).changed() {
                        if checked {
                            components.hidden_categories.remove(name);
                        } else {
                            components.hidden_categories.insert(name.clone());
                        }
                    }
                });
            }
        });
    if let Some((from, to)) = moved {
        order.swap(from, to);
        components.category_order = order.iter().map(|&index| names[index].clone()).collect();
    }
}

trait ColumnSelection {
    fn fields(&self) -> Vec<&String>;
    fn contains_field(&self, field: &str) -> bool;
    fn set(&mut self, field: &str, selected: bool);
}

impl ColumnSelection for Vec<String> {
    fn fields(&self) -> Vec<&String> {
        self.iter().collect()
    }

    fn contains_field(&self, field: &str) -> bool {
        self.iter().any(|name| name == field)
    }

    fn set(&mut self, field: &str, selected: bool) {
        if selected {
            self.push(field.into());
        } else {
            self.retain(|name| name != field);
        }
    }
}

impl ColumnSelection for std::collections::BTreeSet<String> {
    fn fields(&self) -> Vec<&String> {
        self.iter().collect()
    }

    fn contains_field(&self, field: &str) -> bool {
        self.contains(field)
    }

    fn set(&mut self, field: &str, selected: bool) {
        if selected {
            self.insert(field.into());
        } else {
            self.remove(field);
        }
    }
}

impl Desktop {
    /// The collapsed right sidebar beside a view: a button for each plot
    /// section. Returns whether one was chosen, to open the sidebar at.
    pub(super) fn plot_rail(&mut self, ui: &mut egui::Ui) -> bool {
        let controls = self
            .selectable_display_view()
            .and_then(|view| self.open.plot_controls.get(&view));
        let chosen = super::section_rail(ui, &Section::TABS, |section| {
            controls.is_some_and(|controls| controls.unapplied(section))
        });
        if let Some(section) = chosen {
            self.open.plot_section = Some(section);
        }
        chosen.is_some()
    }

    pub(super) fn plot_sidebar(&mut self, ui: &mut egui::Ui) {
        use Section::*;
        use SidebarTabColor::*;

        let Some(view) = self.selectable_display_view() else {
            return;
        };
        let Some(state) = self.active_table_state() else {
            return;
        };
        let Some(revision) = &self.open.revision else {
            return;
        };
        let Some(history) = self
            .open
            .document
            .as_ref()
            .and_then(|doc| doc.table_history(view))
        else {
            return;
        };
        let idle = self.job.is_none();
        let mut show_plot = false;
        let showing_plot = self.table_display() == super::ViewDisplay::Plot;
        if self.table_display() == super::ViewDisplay::Table {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Plot");
                ui.weak("The table is shown.");
                show_plot = ui
                    .add_enabled(idle || self.preparing_table, egui::Button::new("Show plot"))
                    .on_hover_text("Show the plot of these settings in place of the table")
                    .clicked();
            });
        }
        // Undo, Redo and the steps are the view's, in the toolbar and the
        // left sidebar's History.
        let mut action = None;
        // Its columns can be another dataset's while links are on.
        let own = self.project_name_of(&self.open);
        let columns_from = &mut self.projects.columns;
        columns_from.follow((self.open.id, view));
        let here = self
            .projects
            .project
            .as_ref()
            .filter(|project| project.links_on())
            .zip(own.as_deref())
            .zip(self.open.document.as_ref())
            .map(|((project, own), document)| Here {
                project,
                map: &self.projects.links.map,
                own,
                workspace: &document.workspace,
                settings: &state.settings,
                available: &state.columns(revision).available,
            });
        let mut brought = None;

        let controls = self
            .open
            .plot_controls
            .entry(view)
            .or_insert_with(|| Controls::new(history.plot_settings()));
        let display = &mut self.open.plot_display;
        let (presets, preset_form) = (&mut self.style_presets, &mut self.preset_form);
        let mut preset_message = None;
        let panel_titles = display.panel_keys(view);
        let panel_space = display.panel_space(view);
        let map_window = display.map_window(view);
        let map_tiles = &mut self.map_tiles;
        let settings_before = self.app_settings.clone();
        let no_records = &mut self.app_settings.no_export_records;
        let tile_settings = &mut self.app_settings.map_tiles;
        let mut export = None;
        // A fetched background goes into the draft, to Apply like an image.
        if let Some(result) = map_tiles.finished(view) {
            match result {
                Ok(background) => {
                    map_tiles.message = format!(
                        "Fetched {}. Apply the components to keep it.",
                        background.file
                    );
                    map_tiles.failed = false;
                    controls.draft.components.map_background = Some(background);
                }
                Err(error) => {
                    map_tiles.message = format!("{error:#}");
                    map_tiles.failed = true;
                }
            }
        }
        let tile_message = map_tiles.message.clone();
        let mut tiles = TileContext {
            window: map_window,
            settings: tile_settings,
            fetching: map_tiles
                .fetch
                .as_ref()
                .filter(|fetch| fetch.view == view)
                .map(|fetch| fetch.host.clone()),
            message: &tile_message,
            failed: map_tiles.failed,
            start: None,
            cancel: false,
        };
        let legend_series = display.legend_series(view, controls.draft.style.series.palette);
        let drawn_ticks = display.drawn_ticks(view);
        let notes_open = self.open.plot_section == Some(Section::Notes);
        let (notes_drawn, panel_values) = if notes_open {
            (display.notes(view).to_vec(), display.panel_values(view))
        } else {
            Default::default()
        };
        let can_place = showing_plot && display.takes_notes(view);
        let placing = display.note_mouse.placing;
        let mut placing = placing.filter(|&(of, _)| of == view).map(|(_, note)| note);
        let categories = display.plot_categories(view);
        let nonpositive = display
            .nonpositive(view)
            .filter(|met| {
                met.readings > 0
                    && controls
                        .applied
                        .components
                        .shows_geometric_mean(controls.applied.general.plot_type)
            })
            .map(|met| {
                let readings = match met.readings {
                    1 => "1 value at or below zero".to_owned(),
                    readings => format!("{readings} values at or below zero"),
                };
                match met.blank {
                    0 => format!("{readings} left out of the geometric means."),
                    1 => format!("1 geometric mean is not shown, because of {readings}."),
                    blank => {
                        format!("{blank} geometric means are not shown, because of {readings}.")
                    }
                }
            });
        let counted = display
            .counted(view)
            .filter(|_| controls.applied.general.counts_rows())
            .map_or_else(Vec::new, |(left_out, beside)| {
                counted_notes(&controls.applied.general, left_out, beside)
            });
        let plot_issues = state
            .selected_columns(revision)
            .ok()
            .map(|(fields, kinds)| validate_plot(fields, kinds, &controls.applied))
            .unwrap_or_default();
        // Whether the plot's X axis is time, or numbers such as calendar parts
        // or a timeline's hours of the day.
        let of_days = controls.applied.general.plot_type == PlotType::Timeline
            && controls.applied.components.day_rows;
        let told = display
            .told(view)
            .filter(|_| controls.applied.general.plot_type == PlotType::Timeline);
        let time_x = !of_days
            && state
                .selected_columns(revision)
                .ok()
                .map(|(fields, kinds)| {
                    controls.applied.general.x.iter().all(|x| {
                        fields
                            .iter()
                            .position(|field| field == x)
                            .is_some_and(|index| kinds[index] == FieldKind::Timestamp)
                    })
                })
                .unwrap_or(true);
        let band_problem = state
            .selected_columns(revision)
            .ok()
            .and_then(|(fields, _)| {
                (controls.applied.general.plot_type == PlotType::Line)
                    .then(|| {
                        band_issue(
                            fields,
                            &controls.applied.general.y,
                            controls.draft.components.band,
                        )
                    })
                    .flatten()
            });
        // Red with a problem.
        let tabs = Section::TABS.map(|(section, label, color)| {
            let problem = match section {
                General => !plot_issues.general.is_empty(),
                Grouping => !plot_issues.grouping.is_empty(),
                _ => false,
            };
            (section, label, if problem { Red } else { color })
        });
        // What each section holds: the plot type, the grouping columns, or
        // how many of the applied steps it made.
        let mut steps = std::collections::HashMap::<Section, usize>::new();
        for edit in &history.edits()[..history.cursor()] {
            if let TableEdit::Plot { edit } = edit {
                *steps.entry(Section::of(edit)).or_default() += 1;
            }
        }
        let unapplied: Vec<(Section, &str)> = tabs
            .iter()
            .filter(|(section, ..)| controls.unapplied(*section))
            .map(|&(section, label, _)| (section, label))
            .collect();
        let (open, discard) = super::unapplied_bar(ui, "plot", &unapplied);
        if let Some(section) = open {
            self.open.plot_section = Some(section);
        }
        if discard {
            for (section, _) in &unapplied {
                controls.discard(*section);
            }
        }
        let note = |section: Section| match section {
            General if controls.applied.general.is_set() => {
                Some(controls.applied.general.plot_type.label().to_owned())
            }
            Grouping if !controls.applied.groups.is_empty() => Some(
                controls
                    .applied
                    .groups
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => super::count_note(steps.get(&section).copied().unwrap_or(0)),
        };
        let headers: Vec<super::SidebarSection<Section>> = tabs
            .into_iter()
            .map(|tab| {
                let section = tab.0;
                super::SidebarSection::from(tab)
                    .note(note(section))
                    .unapplied(controls.unapplied(section))
                    .group(section.group())
            })
            .collect();
        if std::mem::take(&mut self.reveal_plot_section) {
            ui.data_mut(|data| data.insert_temp(super::reveal_section(), ()));
        }
        sidebar_sections(
            ui,
            ("plot_sections", view),
            &mut self.open.plot_section,
            headers,
            |ui, section| {
                let problems = match section {
                    General => &plot_issues.general[..],
                    Grouping => &plot_issues.grouping[..],
                    _ => &[],
                };
                for problem in problems {
                    ui.colored_label(ui.visuals().error_fg_color, problem);
                }
                if let Some(told) = told.filter(|_| section == General) {
                    timeline_notes(ui, &told);
                }
                ui.add_enabled_ui(idle, |ui| {
                    let edit = if section == Legend {
                        if controls.applied.general.plot_type == PlotType::Heatmap {
                            ui.weak(
                                "Heatmaps show a colour bar at the right instead of a legend, \
                                 while Show legend is ticked.",
                            );
                        }
                        legend_controls(ui, &mut controls.draft.legend);
                        ui.add_enabled(
                            controls.draft.legend != controls.applied.legend,
                            egui::Button::new("Apply legend"),
                        )
                        .clicked()
                        .then(|| PlotEdit::Legend {
                            settings: controls.draft.legend.clone(),
                        })
                    } else if section == Panel {
                        let groups = &controls.applied.groups;
                        let panel = &mut controls.draft.panel;
                        if groups.is_empty() {
                            let mut enabled = false;
                            ui.add_enabled(false, egui::Checkbox::new(&mut enabled, "Panel mode"));
                            ui.weak("Apply a grouping before enabling panel mode.");
                            return;
                        }
                        panel.variables.retain(|field| groups.contains(field));
                        if ui.checkbox(&mut panel.enabled, "Panel mode").changed()
                            && panel.enabled
                            && panel.variables.is_empty()
                        {
                            panel.variables.extend(groups.first().cloned());
                        }
                        ui.add_enabled_ui(panel.enabled, |ui| {
                            multi_picker(
                                ui,
                                &mut Picks::default(),
                                "Panel variables",
                                Choices::only(groups.iter()),
                                &mut panel.variables,
                            );
                        });
                        panel_grid_controls(ui, panel);
                        let applied = &controls.applied.panel;
                        // The window designs the panels on screen, so it waits
                        // for the panel variables to be applied.
                        let unapplied = panel.enabled != applied.enabled
                            || panel.variables != applied.variables
                            || panel.grid != applied.grid;
                        let design = ui
                            .add_enabled(
                                !unapplied && panel_titles.count() >= 2,
                                egui::Button::new("Design panels…"),
                            )
                            .on_hover_text(if applied.grid.is_some() {
                                "Choose the order of the columns and rows, and their titles"
                            } else {
                                "Choose the number of columns and the order the panels fill \
                                     them, with blank cells where wanted"
                            })
                            .on_disabled_hover_text(if unapplied {
                                "Apply the panel variables first"
                            } else {
                                "Show the plot, with at least two panels, first"
                            });
                        if design.clicked() {
                            controls.designer = Some(PanelDesigner::new(
                                applied,
                                panel_titles.clone(),
                                panel_space,
                            ));
                        }
                        if panel.grid.is_none() {
                            ui.weak(format!(
                                "Layout: {}, {}.",
                                applied.columns.map_or_else(
                                    || "automatic columns".to_owned(),
                                    |columns| format!(
                                        "{columns} column{}",
                                        if columns == 1 { "" } else { "s" }
                                    )
                                ),
                                if applied.order.is_empty() {
                                    "sorted order"
                                } else {
                                    "designed order"
                                }
                            ));
                        }
                        let valid = !panel.variables.is_empty();
                        ui.add_enabled(
                            (!panel.enabled || valid) && *panel != controls.applied.panel,
                            egui::Button::new("Apply panel settings"),
                        )
                        .clicked()
                        .then(|| {
                            // Other variables give other panels, which the
                            // designed order does not name.
                            if panel.variables != controls.applied.panel.variables {
                                panel.order.clear();
                                if let Some(grid) = &mut panel.grid {
                                    grid.column_order.clear();
                                    grid.row_order.clear();
                                }
                            }
                            PlotEdit::Panel {
                                settings: panel.clone(),
                            }
                        })
                    } else if section == Canvas {
                        let canvas = &mut controls.draft.canvas;
                        ui.weak("Colours, line widths and dashes are set under Style.");
                        ui.checkbox(&mut canvas.major_grid, "Show major gridlines");
                        ui.checkbox(&mut canvas.minor_grid, "Show minor gridlines");
                        ui.add_enabled(
                            *canvas != controls.applied.canvas,
                            egui::Button::new("Apply canvas settings"),
                        )
                        .clicked()
                        .then(|| PlotEdit::Canvas {
                            settings: canvas.clone(),
                        })
                    } else if section == Axes {
                        let plot_type = controls.applied.general.plot_type;
                        let agreement = plot_type == PlotType::Scatter
                            && controls.applied.components.scatter_view == ScatterView::Agreement;
                        let axes = &mut controls.draft.axes;
                        let horizontal = controls.applied.components.lies_horizontal(plot_type);
                        axes_controls(ui, plot_type, time_x, agreement, horizontal, axes);
                        let valid = axes
                            .x_limits(plot_type, time_x)
                            .and(axes.y_limits_for(plot_type));
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        ui.add_enabled(
                            valid.is_ok() && *axes != controls.applied.axes,
                            egui::Button::new("Apply axes"),
                        )
                        .clicked()
                        .then(|| PlotEdit::Axes {
                            settings: axes.clone(),
                        })
                    } else if section == References {
                        let plot_type = controls.applied.general.plot_type;
                        let references = &mut controls.draft.references;
                        let horizontal = controls.applied.components.lies_horizontal(plot_type);
                        references_controls(ui, plot_type, time_x, horizontal, references);
                        let valid = references.resolve(plot_type, time_x);
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        ui.add_enabled(
                            valid.is_ok() && *references != controls.applied.references,
                            egui::Button::new("Apply reference lines"),
                        )
                        .clicked()
                        .then(|| PlotEdit::References {
                            settings: references.clone(),
                        })
                    } else if section == Notes {
                        let applied = &controls.applied;
                        let plot_type = applied.general.plot_type;
                        let style = &applied.style;
                        let on = notes_form::Shown {
                            time_x: time_x
                                && matches!(plot_type, PlotType::Line | PlotType::Timeline),
                            drawn: &notes_drawn,
                            panels: &panel_values,
                            can_place,
                            text: (
                                style.text.font.unwrap_or(applied.visual.font),
                                applied.visual.tick_label_size,
                                style.text.color.unwrap_or(crate::plot_style::Color::opaque(
                                    style_editor::foreground(applied.canvas.background, style),
                                )),
                            ),
                        };
                        let notes = &mut controls.draft.notes;
                        notes_form::controls(ui, &on, &applied.notes, notes, &mut placing);
                        let valid = notes.validate();
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        ui.add_enabled(
                            valid.is_ok() && *notes != applied.notes,
                            egui::Button::new("Apply notes"),
                        )
                        .clicked()
                        .then(|| PlotEdit::Notes {
                            settings: notes.clone(),
                        })
                    } else if section == Components {
                        let plot_type = controls.applied.general.plot_type;
                        ui.label(format!("{} plot", plot_type.label()));
                        let components = &mut controls.draft.components;
                        if controls.draft.general.counts_rows() {
                            row_controls(ui, components, &controls.draft.general);
                        } else {
                            let colored = controls.applied.general.point_color().is_some();
                            components_controls(ui, plot_type, components, colored, &mut tiles);
                        }
                        if let Some(problem) = &band_problem {
                            ui.colored_label(ui.visuals().warn_fg_color, problem);
                        }
                        for note in nonpositive.iter().chain(&counted) {
                            ui.colored_label(ui.visuals().warn_fg_color, note);
                        }
                        let valid = components.validate();
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        ui.add_enabled(
                            valid.is_ok() && *components != controls.applied.components,
                            egui::Button::new("Apply components"),
                        )
                        .clicked()
                        .then(|| PlotEdit::Components {
                            settings: Box::new(components.clone()),
                        })
                    } else if section == Style {
                        let applied = &controls.applied;
                        let preset_edit = match super::style_presets::preset_controls(
                            ui,
                            preset_form,
                            presets,
                            super::style_presets::Look {
                                style: &applied.style,
                                visual: &applied.visual,
                                canvas: &applied.canvas,
                            },
                            "plot",
                            idle,
                        ) {
                            Some(super::style_presets::PresetOutcome::Apply(preset, size)) => {
                                Some(PlotEdit::Look { preset, size })
                            }
                            Some(other) => {
                                preset_message = Some(other);
                                None
                            }
                            None => None,
                        };
                        ui.separator();
                        let context = style_editor::StyleContext {
                            plot_type: applied.general.plot_type,
                            time_x: time_x
                                && matches!(
                                    applied.general.plot_type,
                                    PlotType::Line | PlotType::Timeline
                                ),
                            shared_date: applied.visual.concise_dates && applied.visual.date_offset,
                            legend: applied.legend.show,
                            panels: applied.panel_variables().next().is_some(),
                            background: applied.canvas.background,
                            font: applied.visual.font,
                            axis_label_size: applied.visual.axis_label_size,
                            tick_label_size: applied.visual.tick_label_size,
                            legend_size: applied.visual.legend_size,
                            x_title: &applied.axes.x_title,
                            y_title: &applied.axes.y_title,
                            overlaid: applied.components.histogram == HistogramLayout::Overlay
                                && legend_series.len() > 1,
                            series: legend_series.clone(),
                            marker_size: applied.components.marker_size,
                            marker_opacity: applied.components.marker_opacity,
                            band_opacity: applied.components.band_opacity,
                            band: applied.components.band != ErrorBand::None,
                            step: applied.components.histogram == HistogramLayout::Step
                                || applied.components.histogram_view.is_curve(),
                            figure: false,
                            part_labels: false,
                            part_types: vec![applied.general.plot_type],
                            references: !applied.references.lines.is_empty(),
                            colormap: applied.components.colormap,
                            horizontal: applied
                                .components
                                .lies_horizontal(applied.general.plot_type),
                            bar_points: applied
                                .components
                                .draws_estimates(applied.general.plot_type),
                            colored_points: applied.general.point_color().is_some()
                                || applied.components.shows_density(applied.general.plot_type),
                            map_points: applied.general.plot_type == PlotType::Map
                                && applied.components.map_marks == MapMarks::Points,
                            map_tracks: applied.general.plot_type == PlotType::Map
                                && applied.components.map_marks == MapMarks::Tracks,
                            x_ticks: &drawn_ticks.x,
                            y_ticks: &drawn_ticks.y,
                        };
                        style_editor::style_controls(
                            ui,
                            &mut controls.draft.style,
                            &mut controls.style_item,
                            &context,
                        );
                        let valid = controls.draft.style.validate();
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    controls.draft.style != Default::default(),
                                    egui::Button::new("Reset all styles"),
                                )
                                .clicked()
                            {
                                controls.draft.style = Default::default();
                            }
                            ui.add_enabled(
                                valid.is_ok() && controls.draft.style != controls.applied.style,
                                egui::Button::new("Apply style"),
                            )
                            .clicked()
                            .then(|| PlotEdit::Style {
                                style: Box::new(controls.draft.style.clone()),
                            })
                        })
                        .inner
                        .or(preset_edit)
                    } else if section == Visual {
                        visual_controls(ui, &mut controls.draft.visual);
                        let valid = controls.draft.visual.validate();
                        if let Err(error) = &valid {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        let apply = ui
                            .add_enabled(
                                valid.is_ok() && controls.draft.visual != controls.applied.visual,
                                egui::Button::new("Apply visual settings"),
                            )
                            .clicked();
                        export = export_controls(ui, display, no_records);
                        apply.then(|| PlotEdit::Visual {
                            settings: controls.draft.visual.clone(),
                        })
                    } else if matches!(section, General | Grouping) {
                        let (fields, kinds) = match state.selected_columns(revision) {
                            Ok(columns) => columns,
                            Err(error) => {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                                return;
                            }
                        };
                        let columns = Columns { fields, kinds };
                        let place = match section {
                            General => Place::General,
                            _ => Place::Grouping,
                        };
                        let mut picks = columns_from.show(ui, place, here);
                        let edit = if section == General {
                            ui.label("Plot type");
                            controls.general(ui, &columns, &mut picks);
                            let general = ui
                                .add_enabled(
                                    controls.draft.general != controls.applied.general,
                                    egui::Button::new("Apply plot settings"),
                                )
                                .clicked()
                                .then(|| PlotEdit::General {
                                    settings: controls.draft.general.clone(),
                                });
                            general.or_else(|| controls.categories(ui, categories.as_ref()))
                        } else {
                            controls.grouping(ui, &columns, &mut picks);
                            ui.add_enabled(
                                controls.draft.groups != controls.applied.groups,
                                egui::Button::new("Apply grouping"),
                            )
                            .clicked()
                            .then(|| PlotEdit::Grouping {
                                columns: controls.draft.groups.clone(),
                            })
                        };
                        brought = picks.finish(ui).or(brought.take());
                        edit
                    } else {
                        None
                    };
                    if let Some(edit) = edit {
                        action = Some(Action::Edit(TableEdit::Plot { edit }));
                    }
                });
            },
        );
        if let Some(controls) = self.open.plot_controls.get_mut(&view) {
            let Controls {
                draft,
                applied,
                designer,
                ..
            } = controls;
            if let Some(open) = designer {
                match open.show(ui.ctx(), &applied.panel) {
                    Some(Outcome::Apply(settings)) => {
                        draft.panel = settings.clone();
                        *designer = None;
                        action = Some(Action::Edit(TableEdit::Plot {
                            edit: PlotEdit::Panel { settings },
                        }));
                    }
                    Some(Outcome::Cancel) => *designer = None,
                    None => {}
                }
            }
        }
        let (start, cancel) = (tiles.start.take(), tiles.cancel);
        if cancel {
            self.map_tiles.cancel();
        }
        if let (Some(source), Some(window)) = (start, map_window) {
            self.map_tiles.start(view, source, window, ui.ctx());
        }
        if self.app_settings != settings_before {
            self.save_settings();
        }
        if let Some((format, path)) = export {
            self.export_plot(ui.ctx(), view, format, path);
        }
        if let Some(message) = preset_message {
            self.preset_message(message);
        }
        if let Some(brought) = brought {
            self.bring_column(ui.ctx(), brought);
            return;
        }
        if let Some(action) = action {
            if let Err(error) = self.apply_table_action(view, action) {
                self.show_error(error);
            }
        }
        if notes_open {
            self.open.plot_display.note_mouse.placing = placing.map(|note| (view, note));
        }
        if show_plot {
            self.cycle_view_display(view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_with_changes_not_applied_are_found_and_discarded() {
        let mut controls = Controls::new(PlotSettings::default());
        let sections = [
            Section::General,
            Section::Grouping,
            Section::Axes,
            Section::References,
            Section::Notes,
            Section::Legend,
            Section::Visual,
            Section::Canvas,
            Section::Components,
            Section::Panel,
            Section::Style,
        ];
        assert!(!sections.iter().any(|&section| controls.unapplied(section)));
        controls.draft.legend.show = !controls.draft.legend.show;
        controls.draft.groups.insert("site".into());
        let unapplied = sections
            .iter()
            .filter(|&&section| controls.unapplied(section))
            .count();
        assert_eq!(unapplied, 2);
        // Undoing what was typed leaves it in the form; undoing a drag does
        // not, so that the notes can be dragged again.
        let mut dragged = Controls::default();
        let notes = |text: &str, x: &str| PlotEdit::Notes {
            settings: PlotNotes {
                notes: vec![PlotNote {
                    text: text.into(),
                    x: x.into(),
                    y: "1".into(),
                    ..PlotNote::default()
                }],
            },
        };
        notes("Lit", "1").apply(&mut dragged.applied);
        dragged.discard(Section::Notes);
        dragged.show_step(&notes("Lit", "5"));
        assert!(!dragged.unapplied(Section::Notes));
        dragged.show_step(&notes("Out", "5"));
        assert!(dragged.unapplied(Section::Notes));
        assert!(controls.unapplied(Section::Legend) && controls.unapplied(Section::Grouping));
        controls.discard(Section::Legend);
        assert!(!controls.unapplied(Section::Legend) && controls.unapplied(Section::Grouping));
        controls.discard(Section::Grouping);
        assert_eq!(controls.draft, controls.applied);
    }

    #[test]
    fn mixed_history_restores_plot_controls_and_round_trips_saved_views() -> anyhow::Result<()> {
        use crate::{
            ingest,
            model::{Config, Document},
            plot_view::PlotGeneral,
            project,
            table_view::{Sort, TableLayout},
        };
        use std::path::Path;

        let temp = tempfile::tempdir()?;
        let cache = temp.path().join("cache");
        let config = Config::load(Path::new("demo/schemas.toml"))?;
        let revision = ingest::scan(Path::new("demo/logs"), &cache, &config)?;
        let mut doc = Document::new(cache, revision.id.clone());
        let view = doc.add_table(TableLayout::Full)?;
        let mut desktop = Desktop::default();
        desktop.start_document(doc, revision);
        desktop.open.plot_controls.insert(view, Controls::default());
        desktop
            .open
            .plot_controls
            .get_mut(&view)
            .unwrap()
            .draft
            .legend
            .show = false;
        let original_table = desktop.active_table_state().unwrap();

        let legend = PlotLegend {
            position: LegendPosition::TopLeft,
            show: true,
            inside: true,
            columns: 3,
        };
        desktop.apply_table_action(
            view,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::General {
                    settings: PlotGeneral {
                        x: vec!["timestamp".into()],
                        y: vec!["particle-monitor_PM2.5".into()],
                        ..PlotGeneral::default()
                    },
                },
            }),
        )?;
        assert!(std::sync::Arc::ptr_eq(
            &original_table,
            &desktop.active_table_state().unwrap()
        ));
        assert!(!desktop.open.plot_controls[&view].draft.legend.show);
        desktop.apply_table_action(
            view,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Grouping {
                    columns: ["timestamp".into()].into(),
                },
            }),
        )?;
        desktop.apply_table_action(
            view,
            Action::Edit(TableEdit::Sort {
                by: Some(Sort {
                    field: "timestamp".into(),
                    descending: true,
                }),
            }),
        )?;
        desktop.apply_table_action(
            view,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Legend {
                    settings: legend.clone(),
                },
            }),
        )?;
        assert_eq!(desktop.open.plot_controls[&view].draft.legend, legend);

        // Going back to the legend step shows its section as just before
        // Apply, while the legend in effect is the default again.
        desktop.apply_table_action(view, Action::Undo)?;
        assert_eq!(desktop.open.plot_controls[&view].draft.legend, legend);
        assert_eq!(
            desktop.open.plot_controls[&view].applied.legend,
            PlotLegend::default()
        );
        assert!(desktop.open.plot_section == Some(Section::Legend));
        assert!(desktop
            .active_table_state()
            .unwrap()
            .settings
            .sort
            .is_some());
        desktop.apply_table_action(view, Action::Undo)?;
        assert!(desktop
            .active_table_state()
            .unwrap()
            .settings
            .sort
            .is_none());
        assert!(desktop.open.plot_controls[&view]
            .draft
            .groups
            .contains("timestamp"));
        desktop.apply_table_action(view, Action::Redo)?;
        assert!(desktop
            .active_table_state()
            .unwrap()
            .settings
            .sort
            .is_some());

        let doc = desktop.open.document.as_mut().unwrap();
        doc.save_view(view, "Plot and table", false)?;
        let path = temp.path().join("project.swb");
        project::save(&path, doc, desktop.open.revision.as_ref().unwrap())?;
        let (doc, revision, workspace) = project::open(&path)?;
        desktop.open_document(doc, revision, Some(workspace));
        let doc = desktop.open.document.as_mut().unwrap();
        let loaded = doc.load_view("Plot and table")?;
        let history = doc.table_history(loaded).unwrap();
        assert_eq!(history.cursor(), 3);
        assert_eq!(
            history
                .edits()
                .iter()
                .map(TableEdit::label)
                .collect::<Vec<_>>(),
            [
                "Set plot type and axes",
                "Set plot grouping",
                "Sort timestamp (descending)",
                "Set plot legend"
            ]
        );
        let controls = Controls::new(history.plot_settings());
        assert_eq!(controls.draft.general.x, ["timestamp"]);
        assert!(controls.draft.groups.contains("timestamp"));
        assert_eq!(controls.draft.legend, PlotLegend::default());

        desktop.activate_view();
        assert_eq!(desktop.selectable_display_view(), Some(loaded));
        desktop.open.plot_controls.insert(loaded, controls);
        desktop.apply_table_action(loaded, Action::Redo)?;
        assert_eq!(desktop.open.plot_controls[&loaded].draft.legend, legend);
        assert!(desktop
            .active_table_state()
            .unwrap()
            .settings
            .sort
            .is_some());
        let visual = PlotVisual {
            dpi: 144,
            resize_preview: false,
            width: 800,
            font: crate::plot_view::PlotFont::Arial,
            ..PlotVisual::default()
        };
        let plot_generation = desktop.plot_generation;
        desktop.apply_table_action(
            loaded,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Visual {
                    settings: visual.clone(),
                },
            }),
        )?;
        assert_eq!(desktop.plot_generation, plot_generation);
        assert_eq!(desktop.open.plot_controls[&loaded].draft.visual, visual);
        desktop.apply_table_action(loaded, Action::Undo)?;
        assert_eq!(desktop.open.plot_controls[&loaded].draft.visual, visual);
        assert_eq!(
            desktop.open.plot_controls[&loaded].applied.visual,
            PlotVisual::default()
        );
        desktop.apply_table_action(loaded, Action::Redo)?;

        // Axes redraw without reading the table again, and undo restores them.
        let axes = PlotAxes {
            y_title: "PM2.5".into(),
            y_min: "0".into(),
            share_y: false,
            ..PlotAxes::default()
        };
        desktop.apply_table_action(
            loaded,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Axes {
                    settings: axes.clone(),
                },
            }),
        )?;
        assert_eq!(desktop.plot_generation, plot_generation);
        assert_eq!(desktop.open.plot_controls[&loaded].draft.axes, axes);
        desktop.apply_table_action(loaded, Action::Undo)?;
        assert_eq!(desktop.open.plot_controls[&loaded].draft.axes, axes);
        assert_eq!(
            desktop.open.plot_controls[&loaded].applied.axes,
            PlotAxes::default()
        );
        // Limits that are not numbers are refused.
        assert!(desktop
            .apply_table_action(
                loaded,
                Action::Edit(TableEdit::Plot {
                    edit: PlotEdit::Axes {
                        settings: PlotAxes {
                            y_max: "high".into(),
                            ..PlotAxes::default()
                        },
                    },
                }),
            )
            .is_err());
        desktop.apply_table_action(loaded, Action::Redo)?;
        assert_eq!(desktop.open.plot_controls[&loaded].draft.axes, axes);

        let canvas = crate::plot_view::PlotCanvas {
            background: [230, 240, 250],
            major_grid: false,
            minor_grid: true,
        };
        desktop.apply_table_action(
            loaded,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Canvas {
                    settings: canvas.clone(),
                },
            }),
        )?;
        assert_eq!(desktop.plot_generation, plot_generation);
        desktop.apply_table_action(loaded, Action::Undo)?;
        assert_eq!(desktop.open.plot_controls[&loaded].draft.canvas, canvas);
        assert_eq!(
            desktop.open.plot_controls[&loaded].applied.canvas,
            Default::default()
        );
        desktop.apply_table_action(loaded, Action::Redo)?;
        let legacy: PlotEdit = serde_json::from_str(
            r#"{"section":"panel","settings":{"enabled":true,"variable":"timestamp"}}"#,
        )?;
        let PlotEdit::Panel { settings: legacy } = legacy else {
            unreachable!()
        };
        assert_eq!(legacy.variables, ["timestamp"]);
        let legacy_empty: crate::plot_view::PlotPanel =
            serde_json::from_str(r#"{"enabled":false,"variable":null}"#)?;
        assert!(legacy_empty.variables.is_empty());

        let panel = crate::plot_view::PlotPanel {
            enabled: true,
            variables: vec!["timestamp".into()],
            ..Default::default()
        };
        desktop.apply_table_action(
            loaded,
            Action::Edit(TableEdit::Plot {
                edit: PlotEdit::Panel {
                    settings: panel.clone(),
                },
            }),
        )?;
        assert_eq!(desktop.plot_generation, plot_generation);
        desktop.apply_table_action(loaded, Action::Undo)?;
        assert!(desktop.open.plot_controls[&loaded].draft.panel.enabled);
        assert!(!desktop.open.plot_controls[&loaded].applied.panel.enabled);
        assert!(desktop.open.plot_section == Some(Section::Panel));
        desktop.apply_table_action(loaded, Action::Redo)?;
        let doc = desktop.open.document.as_mut().unwrap();
        doc.save_view(loaded, "Custom appearance", false)?;
        project::save(&path, doc, desktop.open.revision.as_ref().unwrap())?;
        let (mut doc, _, _workspace) = project::open(&path)?;
        let saved = doc.load_view("Custom appearance")?;
        assert_eq!(
            doc.table_history(saved).unwrap().plot_settings().visual,
            visual
        );
        assert_eq!(
            doc.table_history(saved).unwrap().plot_settings().canvas,
            canvas
        );
        let plot = doc.table_history(saved).unwrap().plot_settings();
        assert_eq!(plot.panel, panel);
        assert_eq!(
            plot.panel_variables()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["timestamp"]
        );
        Ok(())
    }

    #[test]
    fn sparse_and_long_column_popups_use_the_same_height() {
        for screen_height in [560.0, 800.0] {
            let screen =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, screen_height));
            let measure = |offset, count| {
                let ctx = egui::Context::default();
                let mut popup = egui::Id::NULL;
                for _ in 0..3 {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.add_space(offset);
                                popup = ui
                                    .make_persistent_id(egui::Id::new("columns"))
                                    .with("popup");
                                ui.memory_mut(|mem| mem.open_popup(popup));
                                column_picker_popup(
                                    ui,
                                    "columns",
                                    "Choose column",
                                    egui::PopupCloseBehavior::CloseOnClick,
                                    |ui| {
                                        for index in 0..count {
                                            ui.label(format!("Column {index}"));
                                        }
                                    },
                                );
                            });
                        },
                    );
                }
                ctx.memory(|mem| mem.area_rect(popup)).unwrap()
            };
            let sparse = measure(70.0, 2);
            let long = measure(210.0, 80);
            assert!(sparse.height() >= 400.0, "{sparse:?}");
            assert!(
                (sparse.height() - long.height()).abs() < 1.0,
                "{sparse:?} {long:?}"
            );
            assert!(screen.contains_rect(sparse), "{sparse:?}");
            assert!(screen.contains_rect(long), "{long:?}");
        }
    }

    #[test]
    fn plot_types_use_the_expected_column_kinds() {
        use FieldKind::*;
        let fields = ["timestamp", "site", "pm25", "pm25_count", "good"].map(str::to_owned);
        let columns = Columns {
            fields: &fields,
            kinds: &[Timestamp, Text, Number, Record, Boolean],
        };
        for (plot_type, expected) in [
            (PlotType::Line, &["timestamp", "pm25", "pm25_count"][..]),
            (PlotType::Box, &["site"]),
            (PlotType::Scatter, &["pm25", "pm25_count"]),
            (PlotType::Histogram, &[]),
            (PlotType::Bar, &["site"]),
        ] {
            let x = columns.matching(|kind| plot_type.allows_x(kind)).fields;
            assert_eq!(x, expected);
        }
        let y = columns.matching(numerical).fields;
        assert_eq!(y, ["pm25", "pm25_count"]);
    }
}
