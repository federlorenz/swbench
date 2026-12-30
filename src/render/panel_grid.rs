//! Panels in rows and columns: a season across and a study arm down, where
//! one arm was not followed in one season.

use super::reference_counts::import;
use super::*;
use crate::dataset::{Condition, Value};
use crate::line_plot::prepare_plot;
use crate::plot_view::{
    BarOrder, ErrorBand, EventSettings, HistogramView, MapMarks, PairSummary, PlotEdit, PlotPanel,
    PlotSettings, ScatterMarks,
};
use crate::table_view::{TableEdit, TableHistory, TableLayout};
use std::{collections::BTreeMap, path::Path};

/// Two households in each arm, at two times of day and in two seasons; those
/// stacking stoves were not followed in the wet season.
fn readings() -> String {
    let mut text =
        "time,season,arm,household,room,meal,pm25,temperature,low,high,stove,lat,lon,visit\n"
            .to_owned();
    for (arm_index, arm) in ["Control", "LPG", "Stacking"].iter().enumerate() {
        for (season_index, season) in ["Dry", "Wet"].iter().enumerate() {
            if *arm == "Stacking" && *season == "Wet" {
                continue;
            }
            for house in 0..2 {
                for step in 0..48 {
                    let (day, hour) = (2 + step / 24, step % 24);
                    let cooking = matches!(hour, 7 | 8 | 18..=20);
                    let level = 60.0 - 15.0 * arm_index as f64 - 8.0 * season_index as f64;
                    let wave = (step as f64 * 0.7 + house as f64).sin() * 5.0;
                    let pm = level + wave + if cooking { 90.0 } else { 0.0 };
                    let room = if step % 2 == 0 { "Kitchen" } else { "Bedroom" };
                    let meal = if hour < 12 { "Morning" } else { "Evening" };
                    text.push_str(&format!(
                        "2026-03-{day:02} {hour:02}:00:00,{season},{arm},H{},{room},{meal},{pm:.2},\
                         {:.2},{:.2},{:.2},{},{:.5},{:.5},{}\n",
                        arm_index * 2 + house + 1,
                        22.0 + wave * 0.6 + 3.0 * season_index as f64,
                        pm - 8.0,
                        pm + 12.0,
                        if cooking { "Lit" } else { "Out" },
                        -1.28 + 0.002 * arm_index as f64 + 0.0001 * step as f64,
                        36.81 + 0.003 * season_index as f64 + 0.0002 * f64::from(step % 7),
                        if step == 7 { "First" } else { "Later" },
                    ));
                }
            }
        }
    }
    text
}

pub(super) fn field(name: &str) -> String {
    match name {
        "time" => "timestamp".to_owned(),
        name => format!("study_{name}"),
    }
}

pub(super) fn fields(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| field(name)).collect()
}

pub(super) fn grid(down: &[&str]) -> PlotPanel {
    PlotPanel {
        enabled: true,
        variables: fields(&["arm", "season"]),
        grid: Some(PanelGrid {
            down: fields(down),
            ..PanelGrid::default()
        }),
        ..PlotPanel::default()
    }
}

/// A plot with the seasons across and the arms down, `groups` as series.
pub(super) fn settings(
    plot_type: PlotType,
    x: &[&str],
    y: &[&str],
    groups: &[&str],
) -> PlotSettings {
    let mut settings = PlotSettings {
        general: PlotGeneral {
            plot_type,
            x: fields(x),
            y: fields(y),
            ..PlotGeneral::default()
        },
        groups: fields(&["arm", "season"]).into_iter().collect(),
        panel: grid(&["arm"]),
        ..PlotSettings::default()
    };
    settings.groups.extend(fields(groups));
    settings
}

pub(super) struct Study {
    pub folder: tempfile::TempDir,
    pub revision: crate::model::Revision,
}

impl Study {
    pub fn new() -> Result<Self> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("study.csv");
        std::fs::write(&file, readings())?;
        let revision = import(&file, &folder.path().join("cache"))?;
        Ok(Self { folder, revision })
    }

    pub fn plot(&self, settings: &PlotSettings) -> Result<PreparedPlot> {
        let mut table = TableHistory::new(TableLayout::Full);
        if settings.general.plot_type == PlotType::Estimates {
            // One row for each household and season.
            table.push(TableEdit::SetFilter {
                field: field("visit"),
                condition: Some(Condition::Eq(Value::Text("First".into()))),
            })?;
        }
        let table = table.settings()?;
        let cache = self.folder.path().join("cache");
        let series = prepare_plot(&cache, &self.revision, &table, settings)?;
        Ok(PreparedPlot::new(
            series,
            settings.general.clone(),
            Vec::new(),
        ))
    }

    /// The plot drawn as a picture and as SVG text, and its panels' ranges.
    fn draw(&self, settings: &PlotSettings) -> Result<(Bitmap, String, Vec<DrawnRange>)> {
        let (image, svg, ranges, _) = self.draw_noted(settings)?;
        Ok((image, svg, ranges))
    }

    /// The same, with what became of its notes.
    pub fn draw_noted(
        &self,
        settings: &PlotSettings,
    ) -> Result<(Bitmap, String, Vec<DrawnRange>, Vec<NoteDrawn>)> {
        let (image, svg, ranges, shown) = self.draw_shown(settings)?;
        Ok((image, svg, ranges, shown.notes))
    }

    /// The same, with its panels as the mouse finds them.
    pub fn draw_shown(
        &self,
        settings: &PlotSettings,
    ) -> Result<(Bitmap, String, Vec<DrawnRange>, NotesShown)> {
        let plot = self.plot(settings)?;
        let panel: Vec<String> = settings.panel_variables().cloned().collect();
        let colors = series_colors(&plot, &panel, &mut SeriesColors::default())?;
        let ranges = std::cell::RefCell::new(Vec::new());
        let notes = std::cell::RefCell::new(NotesShown::default());
        let figure = |drawn| Figure {
            plot: &plot,
            legend: &settings.legend,
            visual: &settings.visual,
            canvas: &settings.canvas,
            panel_variables: &panel,
            panel_layout: PanelLayout {
                columns: settings.panel.columns,
                order: &settings.panel.order,
                rows_by: settings.panel_grid(),
                drawn_ranges: drawn,
                notes: Some(&notes),
                ..PanelLayout::default()
            },
            colors: &colors,
            components: &settings.components,
            axes: &settings.axes,
            references: &settings.references,
            notes: &settings.notes,
            style: &settings.style,
        };
        let image = render_bitmap(&figure(Some(&ranges)), 96.0)?;
        let path = self.folder.path().join("plot.svg");
        export(&figure(None), ExportFormat::Svg, &path)?;
        let svg = std::fs::read_to_string(&path)?;
        Ok((image, svg, ranges.into_inner(), notes.into_inner()))
    }
}

/// Every plot type, with the seasons across and the arms down.
pub(super) fn every_type() -> Vec<(&'static str, PlotSettings)> {
    use PlotType::*;
    let mut plots = vec![
        ("line", settings(Line, &["time"], &["pm25"], &["household"])),
        ("box", settings(Box, &["room"], &["pm25"], &[])),
        (
            "scatter",
            settings(Scatter, &["temperature"], &["pm25"], &["room"]),
        ),
        (
            "density",
            settings(Scatter, &["temperature"], &["pm25"], &[]),
        ),
        ("histogram", settings(Histogram, &["pm25"], &["pm25"], &[])),
        ("ecdf", settings(Histogram, &["pm25"], &["pm25"], &["room"])),
        ("bar", settings(Bar, &["room"], &["pm25"], &["meal"])),
        (
            "bars-on-side",
            settings(Bar, &["room"], &["pm25"], &["meal"]),
        ),
        ("rows-counted", settings(Bar, &["room"], &[], &["meal"])),
        ("heatmap", settings(Heatmap, &["time"], &["pm25"], &[])),
        ("paired", settings(Paired, &["meal"], &["pm25"], &[])),
        (
            "events",
            settings(Events, &["time"], &["pm25"], &["household"]),
        ),
        ("map", settings(Map, &["lon"], &["lat"], &[])),
        (
            "estimates",
            settings(Estimates, &["household"], &["pm25"], &[]),
        ),
        ("timeline", settings(Timeline, &["time"], &[], &[])),
    ];
    for (name, plot) in &mut plots {
        match *name {
            "box" => plot.components.show_counts = true,
            "density" => {
                plot.components.scatter_marks = ScatterMarks::Density;
                plot.components.density_cells = 12;
            }
            "ecdf" => plot.components.histogram_view = HistogramView::Ecdf,
            "bars-on-side" => {
                plot.components.horizontal = true;
                plot.components.bar_order = BarOrder::Falling;
            }
            "rows-counted" => plot.general.count_rows = true,
            "heatmap" => plot.general.rows = fields(&["room"]),
            "paired" => {
                plot.general.rows = fields(&["household"]);
                plot.components.pair_summary = PairSummary::Mean;
            }
            "events" => {
                plot.components.events = EventSettings {
                    level: "100".into(),
                    band: ErrorBand::None,
                    ..EventSettings::default()
                }
            }
            "map" => {
                plot.general.color = fields(&["pm25"]);
                plot.components.map_marks = MapMarks::Points;
            }
            "estimates" => {
                plot.general.low = fields(&["low"]);
                plot.general.high = fields(&["high"]);
                plot.components.write_estimates = true;
            }
            "timeline" => {
                plot.general.rows = fields(&["household"]);
                plot.general.state = fields(&["stove"]);
            }
            _ => {}
        }
    }
    plots
}

#[test]
fn every_plot_type_lies_in_rows_and_columns() -> Result<()> {
    let study = Study::new()?;
    for (name, mut plot) in every_type() {
        let (image, svg, ranges) = study
            .draw(&plot)
            .with_context(|| format!("drawing {name}"))?;
        if let Some(out) = std::env::var_os("REVIEW_OUT") {
            std::fs::create_dir_all(&out)?;
            std::fs::write(Path::new(&out).join(format!("{name}.svg")), &svg)?;
        }
        reference_renders::check_image(&format!("grid-{name}.png"), &image)?;
        // Six panels, one without data; a title for each row and column.
        assert_eq!(ranges.len(), 6, "{name}");
        for title in [
            "study_season = Dry",
            "study_season = Wet",
            "study_arm = Control",
            "study_arm = LPG",
            "study_arm = Stacking",
        ] {
            assert_eq!(svg.matches(title).count(), 1, "{name}: {title}");
        }
        // Its own ranges, without readings to give them, and a legend inside.
        plot.axes.share_x = false;
        plot.axes.share_y = false;
        plot.legend.inside = true;
        let (_, _, ranges) = study
            .draw(&plot)
            .with_context(|| format!("drawing {name} on its own axes"))?;
        if name == "map" {
            continue;
        }
        for (index, range) in ranges.iter().enumerate() {
            assert_eq!(range.0, ranges[index % 2].0, "{name}: columns share X");
            assert_eq!(range.1, ranges[index - index % 2].1, "{name}: rows share Y");
        }
    }
    Ok(())
}

#[test]
fn rows_and_columns_are_the_values_and_a_missing_one_is_empty() -> Result<()> {
    let study = Study::new()?;
    let line = settings(PlotType::Line, &["time"], &["pm25"], &["household"]);
    let plot = study.plot(&line)?;
    let variables: Vec<String> = line.panel_variables().cloned().collect();
    let made = panel_rows(&plot, &variables, &line.panel_grid().unwrap().down);
    let titles =
        |keys: &[PanelKey]| -> Vec<String> { keys.iter().map(|key| key.title.clone()).collect() };
    assert_eq!(
        titles(&made.columns),
        ["study_season = Dry", "study_season = Wet"]
    );
    assert_eq!(
        titles(&made.rows),
        [
            "study_arm = Control",
            "study_arm = LPG",
            "study_arm = Stacking"
        ]
    );
    let sizes: Vec<usize> = made.panels.iter().map(|panel| panel.series.len()).collect();
    assert_eq!(sizes, [2, 2, 2, 2, 2, 0]);
    // Each series is in one panel, that of its season and arm.
    let mut seen = BTreeMap::new();
    for (index, panel) in made.panels.iter().enumerate() {
        for &series in &panel.series {
            assert!(seen.insert(series, index).is_none());
            let of = |name: &str| {
                let value = plot.series[series].identity.group_value(&field(name));
                panel_value(value.unwrap())
            };
            assert_eq!([of("season")], *made.columns[index % 2].values);
            assert_eq!([of("arm")], *made.rows[index / 2].values);
        }
    }
    assert_eq!(seen.len(), plot.series.len());

    // Both down make one column, without a title along the top.
    let both = panel_rows(&plot, &variables, &variables);
    assert_eq!(
        (both.rows.len(), titles(&both.columns)),
        (5, vec![String::new()])
    );
    let mut stacked = line.clone();
    stacked.panel = grid(&["arm", "season"]);
    let (_, svg, ranges) = study.draw(&stacked)?;
    assert_eq!(ranges.len(), 5);
    assert!(svg.contains("study_arm = LPG, study_season = Wet"));

    // The axis titles are written once, and a hidden legend or one outside
    // leaves the panels as they are.
    let (_, svg, _) = study.draw(&line)?;
    assert_eq!(svg.matches("study_pm25").count(), 1);

    // Two measurements coloured in a heatmap are columns of their own,
    // and so are the values of a grouping column that makes no panels.
    let measured = ["pm25", "temperature"];
    let mut heat = settings(PlotType::Heatmap, &["time"], &measured, &["household"]);
    heat.panel.variables = fields(&["arm"]);
    heat.general.rows = fields(&["room"]);
    heat.groups.remove(&field("season"));
    let made = panel_rows(&study.plot(&heat)?, &fields(&["arm"]), &fields(&["arm"]));
    assert_eq!((made.rows.len(), made.columns.len()), (3, 12));
    assert_eq!(made.columns[0].title, "study_household = H1, study_pm25");
    assert!(made.panels.iter().all(|panel| panel.series.len() <= 1));
    Ok(())
}

#[test]
fn a_designed_grid_orders_and_names_its_rows_and_columns() -> Result<()> {
    let study = Study::new()?;
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &["household"]);
    let named = |name: &str, title: Option<&str>| {
        Some(PanelRef::Values {
            values: vec![serde_json::json!({ "Text": name })],
            title: title.map(str::to_owned),
        })
    };
    let design = line.panel.grid.as_mut().unwrap();
    design.column_order = vec![named("Wet", None), named("Dry", Some("Dry season"))];
    design.row_order = vec![named("LPG", Some("Gas\\nonly"))];
    line.axes.share_y = false;
    let (image, svg, ranges) = study.draw(&line)?;
    reference_renders::check_image("grid-designed.png", &image)?;
    assert!(svg.contains("Dry season") && !svg.contains("season = Dry"));
    assert!(svg.contains("Gas") && !svg.contains("arm = LPG"));
    // The arm named comes first; the others follow in sorted order, so
    // the empty panel, wet and stacking, is at the bottom left.
    let highest = |index: usize| ranges[index].1 .1;
    assert!(highest(2) > highest(0) && highest(2) > highest(4));

    // Too small a canvas says so, naming the grid.
    line.visual.width = 200;
    let error = study.draw(&line).unwrap_err().to_string();
    assert!(error.contains("fit 3 × 2 panels"), "{error}");
    Ok(())
}

#[test]
fn a_view_saved_without_a_grid_stays_as_it_was() -> Result<()> {
    let saved = r#"{"enabled":true,"variables":["season"],"columns":2}"#;
    let panel: PlotPanel = serde_json::from_str(saved)?;
    assert_eq!(panel.grid, None);
    assert_eq!(serde_json::to_string(&panel)?, saved);
    let panel = grid(&["arm"]);
    let text = serde_json::to_string(&panel)?;
    assert!(
        text.ends_with(r#""grid":{"down":["study_arm"]}}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<PlotPanel>(&text)?, panel);
    // A grid whose rows' columns make no panels any more is not one.
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &[]);
    line.groups.remove(&field("arm"));
    assert!(line.panel_grid().is_none());
    Ok(())
}

/// A view's steps for a plot, as the app would record them.
pub(super) fn view(settings: &PlotSettings) -> Result<TableHistory> {
    let mut history = TableHistory::new(TableLayout::Full);
    for edit in [
        PlotEdit::General {
            settings: settings.general.clone(),
        },
        PlotEdit::Grouping {
            columns: settings.groups.clone(),
        },
        PlotEdit::Panel {
            settings: settings.panel.clone(),
        },
        PlotEdit::Components {
            settings: Box::new(settings.components.clone()),
        },
        PlotEdit::Notes {
            settings: settings.notes.clone(),
        },
    ] {
        history.push(TableEdit::Plot { edit })?;
    }
    Ok(history)
}

#[test]
fn a_combined_figure_and_a_command_line_export_draw_the_grid() -> Result<()> {
    use crate::combined::{FigureHistory, FigureOptions, FigurePart};
    let study = Study::new()?;
    let cache = study.folder.path().join("cache");
    let plots: std::collections::HashMap<_, _> = every_type().into_iter().collect();
    let mut plain = plots["line"].clone();
    plain.panel = PlotPanel::default();
    let mut parts = Vec::new();
    for (title, settings) in [
        ("Grid", &plots["line"]),
        ("Timeline", &plots["timeline"]),
        ("Plain", &plain),
    ] {
        parts.push(FigurePart::from_history(title, &view(settings)?));
    }
    let mut settings = FigureHistory::combine(parts, FigureOptions::default())?.settings();
    settings.parts.columns = Some(1);
    settings.visual.width = 900;
    settings.visual.height = 1300;
    let cells = settings
        .parts
        .cells
        .iter()
        .flatten()
        .map(|part| {
            let part = combined::prepare_part(&cache, &study.revision, part);
            part.map(combined::PartCell::Ready)
                .map_err(|message| anyhow!(message))
        })
        .collect::<Result<Vec<_>>>()?;
    let problems = std::cell::RefCell::new(Vec::new());
    let figure = combined::CombinedFigure {
        settings: &settings,
        cells: &cells,
        space: None,
        problems: Some(&problems),
    };
    reference_renders::check_image("grid-in-figure.png", &render_bitmap(&figure, 96.0)?)?;
    assert!(problems.borrow().is_empty());

    // A saved view with a grid, or one that counts rows or shows states and
    // so has no Y column, exports from the command line.
    for name in ["line", "timeline", "rows-counted"] {
        let drawn = ViewPlot::prepare(&cache, &study.revision, &view(&plots[name])?)
            .with_context(|| name.to_owned())?;
        let path = study.folder.path().join("view.svg");
        export(&drawn.figure(), ExportFormat::Svg, &path)?;
        let svg = std::fs::read_to_string(&path)?;
        assert_eq!(svg.matches("study_season = Dry").count(), 1, "{name}");
    }
    Ok(())
}
