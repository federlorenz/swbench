//! Search actions (Ctrl+K): type a few letters of what to do and go to it: a
//! section of a view's sidebars, a command of the menus, a saved view or a
//! help page.
use super::{
    help,
    plot_controls::Section as PlotSection,
    shortcuts,
    table_controls::search_entries::{self, TableSection},
    workbench_style, DatasetDialog, Desktop, MetadataRequest, Tab, Unsaved, ViewDisplay,
};
use crate::plot_view::PlotType;
use eframe::egui;

/// The search while it is open.
#[derive(Default)]
pub(super) struct ActionSearch {
    query: String,
    /// The result that Enter goes to.
    selected: usize,
}

/// A command found by the search.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    ShowTable,
    ShowPlot,
    NewView,
    Dialog(DatasetDialog),
    Project { new: bool },
    CloseDataset,
    ExportTable,
    DatasetTools,
    AnalysisAssistant,
    Metadata(MetadataRequest),
    ExportViews,
    ImportViews,
    Sources,
    ScanReport,
    Theme(egui::Theme),
    Zoom { larger: bool },
    Memory,
    AssistantSettings,
    DemoDataset,
    DemoProject,
}

#[derive(Clone, Debug, PartialEq)]
enum Go {
    Table(TableSection),
    /// A plot section, and the setting's name if it is of one plot type.
    Plot(PlotSection, Option<&'static str>),
    /// A way to make a dataset, by its place among them.
    NewDataset(usize),
    Command(Command),
    SavedView(String),
    Help(usize),
}

struct Entry {
    label: String,
    /// Where it is, beside its label.
    place: String,
    /// Other words for it.
    words: String,
    go: Go,
}

/// What a plot's sections hold, each with its section and other words for it.
/// An empty name is the section itself.
const PLOT_ENTRIES: [(&str, PlotSection, &str); 50] = {
    use PlotSection::*;
    [
        ("", General, "plot type x y axis columns"),
        ("Line plot", General, "plot type time series"),
        ("Box plot", General, "plot type distribution"),
        ("Scatter plot", General, "plot type correlation against"),
        ("Histogram", General, "plot type distribution density"),
        ("Bar plot", General, "plot type counts chart"),
        ("Heatmap", General, "plot type matrix hour weekday"),
        (
            "Paired plot",
            General,
            "plot type before after baseline follow-up",
        ),
        (
            "Events plot",
            General,
            "plot type cooking traces average event",
        ),
        ("Map", General, "plot type gps longitude latitude track"),
        (
            "Estimates plot",
            General,
            "plot type forest coefficients effects",
        ),
        (
            "Timeline",
            General,
            "plot type states gaps gantt household monitor",
        ),
        (
            "Colour points by a column",
            General,
            "scatter map colour scale",
        ),
        ("", Grouping, "group by colour series split"),
        ("", Axes, "limits range scale"),
        ("Log axis", Axes, "logarithmic scale log10"),
        ("Axis limits", Axes, "range minimum maximum from to zoom"),
        ("Share axes between panels", Axes, "same scale facets"),
        (
            "",
            References,
            "guideline threshold horizontal vertical who limit",
        ),
        ("", Notes, "text arrow annotation label annotate"),
        ("", Legend, "key position show hide"),
        ("", Visual, "size resolution"),
        ("Export the plot", Visual, "save png svg pdf image figure"),
        (
            "Plot size",
            Visual,
            "width height mm inches pixels canvas journal",
        ),
        ("Resolution (DPI)", Visual, "png 300 600"),
        ("Date labels", Visual, "concise shared date time ticks"),
        ("", Canvas, "grid background"),
        ("Gridlines", Canvas, "major minor grid"),
        ("Background colour", Canvas, "white transparent"),
        ("", Components, "error bars fits bins statistics"),
        (
            "Error bars and bands",
            Components,
            "confidence interval standard deviation line bar",
        ),
        (
            "Fitted line",
            Components,
            "regression least squares deming slope r2 scatter",
        ),
        ("1:1 line", Components, "identity agreement scatter"),
        ("Smooth trend", Components, "lowess loess curve scatter"),
        (
            "Bland–Altman view",
            Components,
            "agreement bias limits difference scatter",
        ),
        (
            "Bias, MAE and RMSE",
            Components,
            "error metrics accuracy scatter",
        ),
        (
            "Bins of a histogram",
            Components,
            "density curve cumulative",
        ),
        (
            "Violins, points and outliers",
            Components,
            "box plot means whiskers",
        ),
        ("Stacked bars", Components, "stack shares percent groups"),
        ("Order of categories", Components, "sort bars by value"),
        (
            "Map background",
            Components,
            "openstreetmap tiles image basemap overlay",
        ),
        (
            "Values in heatmap cells",
            Components,
            "numbers cell statistic",
        ),
        ("", Panel, "facets small multiples grid rows columns"),
        ("", Style, "look appearance preset"),
        ("Fonts and text sizes", Style, "font size bold italic"),
        (
            "Plot title and axis titles",
            Style,
            "title label name rename",
        ),
        (
            "Colours and palette",
            Style,
            "color series colour map viridis",
        ),
        ("Line width and dashes", Style, "thickness dash"),
        ("Marker size and shape", Style, "points symbols dots"),
        ("Style presets", Style, "save look journal template"),
    ]
};

/// The plot type that alone has a setting, for those of one type only.
fn only_for(name: &str) -> Option<PlotType> {
    Some(match name {
        "Fitted line"
        | "1:1 line"
        | "Smooth trend"
        | "Bland–Altman view"
        | "Bias, MAE and RMSE" => PlotType::Scatter,
        "Bins of a histogram" => PlotType::Histogram,
        "Violins, points and outliers" => PlotType::Box,
        "Stacked bars" => PlotType::Bar,
        "Values in heatmap cells" => PlotType::Heatmap,
        "Map background" => PlotType::Map,
        _ => return None,
    })
}

impl Entry {
    fn new(label: impl Into<String>, place: impl Into<String>, words: &str, go: Go) -> Self {
        Self {
            label: label.into(),
            place: place.into(),
            words: words.to_owned(),
            go,
        }
    }

    /// How well it fits the words typed, smaller for better; none unless all
    /// of them are in it.
    fn fit(&self, typed: &[String]) -> Option<usize> {
        let label = self.label.to_lowercase();
        let place = self.place.to_lowercase();
        let starts = |text: &str, word: &str| {
            text.split(|letter: char| !letter.is_alphanumeric())
                .any(|part| part.starts_with(word))
        };
        typed
            .iter()
            .map(|word| {
                Some(if label.starts_with(word.as_str()) {
                    0
                } else if starts(&label, word) {
                    1
                } else if label.contains(word.as_str()) {
                    3
                } else if starts(&self.words, word) {
                    4
                } else if starts(&place, word) || self.words.contains(word.as_str()) {
                    6
                } else {
                    return None;
                })
            })
            .sum()
    }
}

/// The entries that fit what was typed, the best first.
fn found<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let typed: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let mut found: Vec<_> = entries
        .iter()
        .filter_map(|entry| Some((entry.fit(&typed)?, entry)))
        .collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, entry)| entry).collect()
}

fn section_label(section: PlotSection) -> &'static str {
    let tab = PlotSection::TABS.iter().find(|tab| tab.0 == section);
    tab.map_or("", |tab| tab.1)
}

impl Desktop {
    pub(super) fn open_action_search(&mut self) {
        self.action_search = Some(ActionSearch::default());
    }

    /// Everything that can be done now.
    fn action_entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        if self.selectable_display_view().is_some() {
            for (name, section, words) in search_entries::entries() {
                let place = match section.label() {
                    label if label == name => "Table".into(),
                    label => format!("Table · {label}"),
                };
                entries.push(Entry::new(name, place, words, Go::Table(section)));
            }
            for (name, section, words) in PLOT_ENTRIES {
                let label = section_label(section);
                let (name, place) = match name {
                    "" => (label, "Plot".into()),
                    name => (name, format!("Plot · {label}")),
                };
                let (place, only) = match only_for(name) {
                    Some(kind) => {
                        let kind = kind.label();
                        (format!("{kind} plots · {label}"), Some(name))
                    }
                    None => (place, None),
                };
                entries.push(Entry::new(name, place, words, Go::Plot(section, only)));
            }
        }
        for (index, way) in self.new_datasets().into_iter().enumerate() {
            entries.push(Entry::new(
                way.title,
                "New dataset",
                &way.about.to_lowercase(),
                Go::NewDataset(index),
            ));
        }
        for (label, place, words, command) in self.commands() {
            entries.push(Entry::new(label, place, words, Go::Command(command)));
        }
        if let Some(doc) = &self.open.document {
            let mut names: Vec<_> = doc.saved_view_names().collect();
            names.sort_unstable();
            for name in names {
                let go = Go::SavedView(name.to_owned());
                entries.push(Entry::new(name, "Saved view", "load open", go));
            }
        }
        for (index, page) in help::PAGES.iter().enumerate() {
            entries.push(Entry::new(
                page.title,
                "Help page",
                "how to",
                Go::Help(index),
            ));
        }
        entries
    }

    /// The commands of the menus and toolbar that would do something now:
    /// label, place and other words.
    fn commands(&self) -> Vec<(&'static str, &'static str, &'static str, Command)> {
        use Command::*;
        let dataset = self.open.document.is_some() && self.open.revision.is_some();
        let display = self.table_display();
        let view = self.selectable_display_view().is_some();
        let all = [
            (
                view && display == ViewDisplay::Plot,
                ("Show the table", "View", "switch display", ShowTable),
            ),
            (
                view && display == ViewDisplay::Table,
                ("Show the plot", "View", "switch display chart", ShowPlot),
            ),
            (
                dataset,
                (
                    "New view",
                    "View",
                    "full simplified coverages combined figure add",
                    NewView,
                ),
            ),
            (
                dataset && self.open.tab == Tab::Table,
                ("Export table…", "Tools", "save csv parquet", ExportTable),
            ),
            (
                true,
                (
                    "Open dataset",
                    "Dataset",
                    "swb file load",
                    Dialog(DatasetDialog::OpenDataset),
                ),
            ),
            (
                dataset,
                (
                    "Save dataset",
                    "Dataset",
                    "swb file keep",
                    Dialog(DatasetDialog::SaveDataset),
                ),
            ),
            (
                true,
                (
                    "Merge datasets…",
                    "Dataset",
                    "combine append",
                    Dialog(DatasetDialog::Merge),
                ),
            ),
            (dataset, ("Close dataset", "Dataset", "", CloseDataset)),
            (
                dataset,
                (
                    "Export metadata columns…",
                    "Dataset",
                    "tags sources csv",
                    Metadata(MetadataRequest::Export),
                ),
            ),
            (
                dataset,
                (
                    "Import metadata columns…",
                    "Dataset",
                    "tags sources csv",
                    Metadata(MetadataRequest::Import),
                ),
            ),
            (
                dataset,
                ("Export views…", "Dataset", "json steps", ExportViews),
            ),
            (
                dataset,
                ("Import views…", "Dataset", "json steps", ImportViews),
            ),
            (
                true,
                ("New project…", "Project", "folder", Project { new: true }),
            ),
            (
                true,
                ("Open project…", "Project", "folder", Project { new: false }),
            ),
            (true, ("Dataset tools…", "Tools", "", DatasetTools)),
            (
                self.can_plan(),
                (
                    "Analysis assistant…",
                    "Tools",
                    "ai chat question plan",
                    AnalysisAssistant,
                ),
            ),
            (
                dataset,
                (
                    "Sources",
                    "Tab",
                    "files metadata tags monitors delete",
                    Sources,
                ),
            ),
            (
                self.open.revision.is_some(),
                (
                    "Scan report",
                    "Tab",
                    "needs attention problems issues errors files",
                    ScanReport,
                ),
            ),
            (
                true,
                (
                    "Dark theme",
                    "Settings",
                    "colours",
                    Theme(egui::Theme::Dark),
                ),
            ),
            (
                true,
                (
                    "Light theme",
                    "Settings",
                    "colours white",
                    Theme(egui::Theme::Light),
                ),
            ),
            (
                true,
                (
                    "Larger text",
                    "Settings",
                    "ui size zoom in bigger",
                    Zoom { larger: true },
                ),
            ),
            (
                true,
                (
                    "Smaller text",
                    "Settings",
                    "ui size zoom out",
                    Zoom { larger: false },
                ),
            ),
            (
                true,
                ("Background memory…", "Settings", "speed cache", Memory),
            ),
            (
                true,
                (
                    "Assistant settings…",
                    "Settings",
                    "ai model key local",
                    AssistantSettings,
                ),
            ),
            (
                true,
                ("Open demo dataset", "Help", "example sample", DemoDataset),
            ),
            (
                true,
                (
                    "Open demo project",
                    "Help",
                    "example sample links",
                    DemoProject,
                ),
            ),
        ];
        all.into_iter()
            .filter_map(|(now, command)| now.then_some(command))
            .collect()
    }

    /// The search's window, while it is open.
    pub(super) fn action_search_window(&mut self, ctx: &egui::Context) {
        let Some(mut search) = self.action_search.take() else {
            return;
        };
        let entries = self.action_entries();
        // Taken before the text field would move its cursor with them.
        let (down, up, enter) = ctx.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            (
                input.consume_key(none, egui::Key::ArrowDown),
                input.consume_key(none, egui::Key::ArrowUp),
                input.consume_key(none, egui::Key::Enter),
            )
        });
        let mut go = None;
        let modal = egui::Modal::new(egui::Id::new("action_search")).show(ctx, |ui| {
            ui.set_width(480.0);
            let field = egui::TextEdit::singleline(&mut search.query)
                .hint_text("Search actions, such as “log axis” or “hourly means”")
                .desired_width(f32::INFINITY);
            let response = ui.add(field);
            response.request_focus();
            if response.changed() {
                search.selected = 0;
            }
            let found = found(&entries, &search.query);
            let last = found.len().saturating_sub(1);
            search.selected = search.selected.min(last);
            if down {
                search.selected = (search.selected + 1).min(last);
            }
            if up {
                search.selected = search.selected.saturating_sub(1);
            }
            ui.add_space(4.0);
            if found.is_empty() {
                ui.weak("Nothing by that name. Try another word.");
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, entry) in found.iter().enumerate() {
                        let selected = index == search.selected;
                        let row = result_row(ui, entry, selected);
                        if selected && (up || down) {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() || (selected && enter) {
                            go = Some(entry.go.clone());
                        }
                    }
                });
            if self.selectable_display_view().is_none() {
                ui.weak("Open a Full or Simplified View to search its table and plot too.");
            }
        });
        if let Some(go) = go {
            self.go_to_action(ctx, go);
        } else if !modal.should_close() {
            self.action_search = Some(search);
        }
    }

    fn go_to_action(&mut self, ctx: &egui::Context, go: Go) {
        match go {
            Go::Table(section) => self.go_to_table_section(section),
            Go::Plot(section, only) => {
                self.show_display(ViewDisplay::Plot);
                let missing = only
                    .and_then(|name| Some((name, only_for(name)?)))
                    .filter(|(_, kind)| self.plot_type() != Some(*kind));
                // Its section shows it only once the plot type is chosen.
                self.open.plot_section = Some(match missing {
                    Some((name, kind)) => {
                        self.status = format!(
                            "{name}: choose {} as the plot type first, then see {}.",
                            kind.label(),
                            section_label(section)
                        );
                        self.error = false;
                        PlotSection::General
                    }
                    None => section,
                });
                self.reveal_plot_section = true;
                let open = &mut self.app_settings.sidebars.right_open;
                if !std::mem::replace(open, true) {
                    self.sidebars_changed = true;
                }
            }
            Go::NewDataset(index) => self.new_dataset(ctx, index),
            Go::Command(command) => self.run_command(ctx, command),
            Go::SavedView(name) => self.load_saved_view(&name),
            Go::Help(page) => {
                self.open_help();
                self.help_page = page;
            }
        }
    }

    /// The plot type as chosen in the shown view's sidebar, applied or not.
    fn plot_type(&self) -> Option<PlotType> {
        let view = self.selectable_display_view()?;
        if let Some(controls) = self.open.plot_controls.get(&view) {
            return Some(controls.plot_type());
        }
        let history = self.open.document.as_ref()?.table_history(view)?;
        Some(history.plot_settings().general.plot_type)
    }

    fn show_display(&mut self, display: ViewDisplay) {
        if let Some(view) = self.selectable_display_view() {
            if self.table_display() != display {
                self.cycle_view_display(view);
            }
        }
    }

    fn run_command(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::ShowTable => self.show_display(ViewDisplay::Table),
            Command::ShowPlot => self.show_display(ViewDisplay::Plot),
            Command::NewView => self.show_new_view_dialog(),
            Command::Dialog(dialog) => self.dataset_dialog = Some(dialog),
            Command::Project { new } => self.show_project_dialog(new),
            Command::CloseDataset => self.unless_unsaved(ctx, Unsaved::Close),
            Command::ExportTable => self.show_table_export = true,
            Command::DatasetTools => self.show_dataset_tools = true,
            Command::AnalysisAssistant => self.open_analysis(self.project_shown()),
            Command::Metadata(request) => self.metadata_request = Some(request),
            Command::ExportViews => {
                self.views_request = Some(super::views_file::ViewsRequest::Export);
            }
            Command::ImportViews => {
                self.views_request = Some(super::views_file::ViewsRequest::Import);
            }
            Command::Sources => {
                self.projects.shown = false;
                self.open.sources_open = true;
                self.open.tab = Tab::Sources;
            }
            Command::ScanReport => {
                self.projects.shown = false;
                self.open.tab = Tab::ScanReport;
            }
            Command::Theme(theme) => {
                ctx.set_theme(theme);
                ctx.set_style(workbench_style(theme == egui::Theme::Dark));
            }
            Command::Zoom { larger } => {
                let step = if larger { 0.1 } else { -0.1 };
                let size = ((ctx.zoom_factor() + step) * 10.0).round() / 10.0;
                ctx.set_zoom_factor(size.clamp(0.9, 1.5));
            }
            Command::Memory => self.show_memory_settings = true,
            Command::AssistantSettings => self.show_assistant_settings = true,
            Command::DemoDataset => self.open_demo(ctx, None),
            Command::DemoProject => self.open_demo_project(ctx, None),
        }
    }

    /// The menu bar's button for the search, with its shortcut.
    pub(super) fn action_search_button(&mut self, ui: &mut egui::Ui) {
        let shortcut = ui.ctx().format_shortcut(&shortcuts::SEARCH_ACTIONS);
        let button = egui::Button::new("Search actions").shortcut_text(shortcut);
        if ui
            .add_enabled(self.job.is_none(), button)
            .on_hover_text("Find a setting, a command, a saved view or a help page by name")
            .clicked()
        {
            self.open_action_search();
        }
    }
}

/// A result: its name on the left and where it is on the right.
fn result_row(ui: &mut egui::Ui, entry: &Entry, selected: bool) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &entry.label)
    });
    let visuals = ui.visuals();
    let text = if selected {
        ui.painter()
            .rect_filled(rect, 3.0, visuals.selection.bg_fill);
        visuals.strong_text_color()
    } else {
        if response.hovered() {
            let fill = visuals.widgets.hovered.weak_bg_fill;
            ui.painter().rect_filled(rect, 3.0, fill);
        }
        visuals.text_color()
    };
    let inner = rect.shrink2(egui::vec2(8.0, 0.0));
    let font = egui::TextStyle::Body.resolve(ui.style());
    let place = ui.painter().text(
        inner.right_center(),
        egui::Align2::RIGHT_CENTER,
        &entry.place,
        font.clone(),
        if selected {
            text
        } else {
            visuals.weak_text_color()
        },
    );
    // A long name of a saved view stops before its place.
    let mut room = inner;
    room.set_right(place.left() - 8.0);
    ui.painter()
        .with_clip_rect(room.intersect(ui.clip_rect()))
        .text(
            inner.left_center(),
            egui::Align2::LEFT_CENTER,
            &entry.label,
            font,
            text,
        );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::table_controls::search_entries::entries;

    fn demo() -> Desktop {
        let ctx = egui::Context::default();
        let mut app = Desktop::default();
        app.open_demo(&ctx, None);
        let deadline = std::time::Instant::now() + crate::desktop::TEST_LIMIT;
        while app.job.is_some() && std::time::Instant::now() < deadline {
            app.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.demo_is_open(), "{}", app.status);
        app
    }

    #[test]
    fn plain_words_find_the_setting() {
        let app = demo();
        let entries = app.action_entries();
        for (typed, first) in [
            ("log axis", "Log axis"),
            ("logarithmic", "Log axis"),
            ("deming", "Fitted line"),
            ("lowess", "Smooth trend"),
            ("hourly", "Hourly or daily means"),
            ("hourly m", "Hourly or daily means"),
            ("DPI", "Resolution (DPI)"),
            ("png", "Export the plot"),
            ("filt", "Filters"),
            ("csv", "Import CSV or Excel…"),
            ("save data", "Save dataset"),
            ("gridl", "Gridlines"),
            ("bland", "Bland–Altman view"),
            ("light", "Light theme"),
            ("pm2.5 against", "Help: PM2.5 against temperature"),
        ] {
            let found = found(&entries, typed);
            let labels: Vec<_> = found.iter().map(|entry| entry.label.as_str()).collect();
            assert_eq!(labels.first(), Some(&first), "{typed}: {labels:?}");
        }
        assert!(found(&entries, "log zebra").is_empty());
        // Nothing typed lists it all.
        assert_eq!(found(&entries, " ").len(), entries.len());
    }

    #[test]
    fn every_plot_section_can_be_found_by_its_name() {
        for (section, ..) in PlotSection::TABS {
            let named = PLOT_ENTRIES.iter().filter(|entry| entry.0.is_empty());
            assert_eq!(named.filter(|entry| entry.1 == section).count(), 1);
        }
    }

    #[test]
    fn settings_of_one_plot_type_are_listed_with_it() {
        let app = demo();
        let entries = app.action_entries();
        let of_one = |entry: &&Entry| matches!(entry.go, Go::Plot(_, Some(_)));
        assert_eq!(entries.iter().filter(of_one).count(), 10);
        let fit = found(&entries, "deming")[0];
        assert!(fit.place.starts_with("Scatter plots"), "{}", fit.place);
    }

    #[test]
    fn a_result_opens_its_section_or_view() {
        let ctx = egui::Context::default();
        let mut app = demo();
        app.app_settings.sidebars.left_open = false;
        app.app_settings.sidebars.right_open = false;
        app.go_to_action(&ctx, Go::Plot(PlotSection::Axes, None));
        assert_eq!(app.table_display(), ViewDisplay::Plot);
        assert!(app.open.plot_section == Some(PlotSection::Axes));
        assert!(app.app_settings.sidebars.right_open);
        let (_, filters, _) = entries().find(|entry| entry.0 == "Filters").unwrap();
        app.go_to_action(&ctx, Go::Table(filters));
        assert!(app.app_settings.sidebars.left_open);
        app.go_to_action(&ctx, Go::SavedView(crate::demo::HOURLY_VIEW.into()));
        assert_eq!(app.open.view_name, crate::demo::HOURLY_VIEW);
        app.go_to_action(&ctx, Go::Command(Command::Sources));
        assert!(app.open.tab == Tab::Sources);
        // Away from a view, its sections are not offered.
        let entries = app.action_entries();
        assert!(!entries.iter().any(|entry| matches!(entry.go, Go::Plot(..))));
        assert!(entries.iter().any(|entry| matches!(entry.go, Go::Help(_))));
        app.go_to_action(&ctx, Go::Help(2));
        assert!(app.open.tab == Tab::Help && app.help_page == 2);
    }

    #[test]
    fn typing_and_enter_go_to_the_first_result() {
        let ctx = egui::Context::default();
        let mut app = demo();
        app.open_action_search();
        let frame = |app: &mut Desktop, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.action_search_window(ctx));
        };
        frame(&mut app, Vec::new());
        frame(&mut app, vec![egui::Event::Text("deming".into())]);
        assert_eq!(app.action_search.as_ref().unwrap().query, "deming");
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.action_search.is_none());
        // The view's plot is of lines, which have no such fit.
        assert!(app.open.plot_section == Some(PlotSection::General));
        assert!(app.status.contains("choose Scatter"), "{}", app.status);
        app.load_saved_view(crate::demo::SCATTER_VIEW);
        app.go_to_action(&ctx, Go::Plot(PlotSection::Components, Some("Fitted line")));
        assert!(app.open.plot_section == Some(PlotSection::Components));
    }
}
