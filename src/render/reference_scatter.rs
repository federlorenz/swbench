//! Density cells and coloured points of scatter plots, against
//! `tests/reference/scatter`, where `make.py` counts and sorts them with
//! NumPy and pandas.

use super::reference_counts::import;
use super::*;
use crate::line_plot::prepare_plot;
use crate::plot_view::{PlotSettings, ScatterFit, ScatterMarks};
use crate::table_view::{TableHistory, TableLayout};
use std::{collections::BTreeMap, path::Path};

const FOLDER: &str = "tests/reference/scatter";

#[derive(serde::Deserialize)]
struct Expected {
    density: Vec<Density>,
    colored: Vec<Colored>,
}

#[derive(serde::Deserialize)]
struct Density {
    view: String,
    log_x: bool,
    log_y: bool,
    cells: u32,
    panel: Option<String>,
    /// The first two edges and the last, along X and Y.
    across: [f64; 3],
    up: [f64; 3],
    /// Each panel's cells that hold points: column, row and count.
    counts: BTreeMap<String, Vec<(usize, usize, u32)>>,
}

#[derive(serde::Deserialize)]
struct Colored {
    view: String,
    log_x: bool,
    log_y: bool,
    brand: String,
    blank: usize,
    count: usize,
    /// Every 25th point, by value, X and Y.
    points: Vec<(f64, f64, Option<f64>)>,
}

fn field(name: &str) -> String {
    format!("points_{name}")
}

fn scatter(view: &str) -> PlotSettings {
    let mut settings = PlotSettings {
        general: PlotGeneral {
            plot_type: PlotType::Scatter,
            x: vec![field("reference")],
            y: vec![field("low_cost")],
            ..PlotGeneral::default()
        },
        ..PlotSettings::default()
    };
    if view == "agreement" {
        settings.components.scatter_view = ScatterView::Agreement;
    }
    settings
}

/// The prepared plot, on its scales.
fn prepared(
    cache: &Path,
    revision: &crate::model::Revision,
    settings: &PlotSettings,
    (log_x, log_y): (bool, bool),
) -> Result<std::sync::Arc<PreparedPlot>> {
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let series = prepare_plot(cache, revision, &table, settings)?;
    PreparedPlot::new(series, settings.general.clone(), Vec::new()).logged(log_x, log_y)
}

fn points(scatter: &Marks) -> &Scatter {
    match scatter {
        Marks::Points(scatter) => scatter,
        _ => panic!("scatter points"),
    }
}

fn close(found: f64, expected: f64) -> bool {
    (found - expected).abs() <= 1e-9 * expected.abs().max(1.0)
}

#[test]
fn density_cells_hold_what_numpy_counts() -> Result<()> {
    let expected: Expected = serde_json::from_str(&std::fs::read_to_string(
        Path::new(FOLDER).join("plots.json"),
    )?)?;
    assert_eq!(expected.density.len(), 24);
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("points.csv"), temp.path())?;
    for wanted in expected.density {
        let name = format!(
            "{} log {}/{} in {} cells by {:?}",
            wanted.view, wanted.log_x, wanted.log_y, wanted.cells, wanted.panel
        );
        let mut settings = scatter(&wanted.view);
        // Both sensors of a panel are counted together.
        settings.groups = [field("brand"), field("room")].into();
        settings.components.scatter_marks = ScatterMarks::Density;
        settings.components.density_cells = wanted.cells;
        let plot = prepared(
            temp.path(),
            &revision,
            &settings,
            (wanted.log_x, wanted.log_y),
        )?;
        let panel: Vec<String> = wanted.panel.iter().map(|name| field(name)).collect();
        let panels = plot_panels(&plot, &panel);
        assert_eq!(panels.len(), wanted.counts.len(), "{name}");
        for log_density in [false, true] {
            settings.components.log_density = log_density;
            let geometry = plot.geometry(&settings.components, &panels, &panel, &[], false)?;
            let mut range = (f64::INFINITY, f64::NEG_INFINITY);
            for shown in &panels {
                let title = shown.title.clone().unwrap_or_default();
                let (_, cells) = wanted
                    .counts
                    .iter()
                    .find(|(name, _)| title.ends_with(name.as_str()))
                    .unwrap();
                let mut found = BTreeMap::new();
                for &index in &shown.series {
                    for &([left, bottom, right, top], count) in
                        points(&geometry.marks[index]).density.as_ref().unwrap()
                    {
                        let place = |low: f64, [first, next, _]: [f64; 3]| {
                            ((low - first) / (next - first)).round() as usize
                        };
                        assert!(close(right - left, wanted.across[1] - wanted.across[0]));
                        assert!(close(top - bottom, wanted.up[1] - wanted.up[0]));
                        range = (range.0.min(count), range.1.max(count));
                        let count = match log_density {
                            true => 10f64.powf(count),
                            false => count,
                        };
                        let cell = (place(left, wanted.across), place(bottom, wanted.up));
                        let twice = found.insert(cell, count.round() as u32);
                        assert_eq!(twice, None, "{name}: a cell drawn twice");
                    }
                }
                let cells: BTreeMap<_, _> = cells
                    .iter()
                    .map(|&(column, row, count)| ((column, row), count))
                    .collect();
                assert_eq!(found, cells, "{name} {title}");
            }
            assert_eq!(geometry.cell_range, Some(range), "{name}");
        }
    }
    Ok(())
}

#[test]
fn coloured_points_keep_their_values_and_are_mixed() -> Result<()> {
    let expected: Expected = serde_json::from_str(&std::fs::read_to_string(
        Path::new(FOLDER).join("plots.json"),
    )?)?;
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("points.csv"), temp.path())?;
    for wanted in expected.colored {
        let name = format!("{} log {} {}", wanted.view, wanted.log_x, wanted.brand);
        let mut settings = scatter(&wanted.view);
        settings.groups = [field("brand")].into();
        settings.general.point_color = vec![field("temperature")];
        let plot = prepared(
            temp.path(),
            &revision,
            &settings,
            (wanted.log_x, wanted.log_y),
        )?;
        let panels = plot_panels(&plot, &[]);
        let geometry = plot.geometry(&settings.components, &panels, &[], &[], false)?;
        let index = plot
            .series
            .iter()
            .position(|series| series.label == wanted.brand)
            .unwrap();
        // Both brands are drawn together, those without a value first.
        let panel = points(&geometry.marks[0]).colored.as_ref().unwrap();
        assert!(points(&geometry.marks[1])
            .colored
            .as_ref()
            .unwrap()
            .is_empty());
        let blank = panel.iter().take_while(|p| p.value.is_nan()).count();
        assert!(panel[blank..].iter().all(|p| p.value.is_finite()));
        // Neither half of the rest is mostly high, or mostly of one brand.
        let (under, over) = panel[blank..].split_at((panel.len() - blank) / 2);
        let mean = |points: &[ColoredMark], of: &dyn Fn(&ColoredMark) -> f64| {
            points.iter().map(of).sum::<f64>() / points.len() as f64
        };
        for of in [&|p: &ColoredMark| p.value / 20.0, &|p| p.series as f64]
            as [&dyn Fn(&ColoredMark) -> f64; 2]
        {
            assert!((mean(under, of) - mean(over, of)).abs() < 0.08, "{name}");
        }
        let mut drawn: Vec<(f64, f64, f64)> = panel
            .iter()
            .filter(|point| point.series == index)
            .map(|point| (point.at.0, point.at.1, point.value))
            .collect();
        assert_eq!(drawn.len(), wanted.count, "{name}");
        let key = |value: f64| {
            if value.is_nan() {
                f64::NEG_INFINITY
            } else {
                value
            }
        };
        drawn.sort_by(|a, b| {
            key(a.2)
                .total_cmp(&key(b.2))
                .then(a.0.total_cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
        });
        let blank = drawn.iter().filter(|point| point.2.is_nan()).count();
        assert_eq!(blank, wanted.blank, "{name}");
        for (found, expected) in drawn.iter().step_by(25).zip(&wanted.points) {
            assert!(
                close(found.0, expected.0) && close(found.1, expected.1),
                "{name}: {found:?} is not {expected:?}"
            );
            assert_eq!(found.2.is_nan(), expected.2.is_none(), "{name}");
            assert!(expected.2.is_none_or(|value| value == found.2), "{name}");
        }
    }
    Ok(())
}

#[test]
fn a_fit_is_of_the_points_however_they_are_shown() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("points.csv"), temp.path())?;
    let mut settings = scatter("values");
    settings.components.fit = ScatterFit::Linear;
    settings.components.error_metrics = true;
    let fitted = |settings: &PlotSettings| -> Result<_> {
        let plot = prepared(temp.path(), &revision, settings, (false, false))?;
        let panels = plot_panels(&plot, &[]);
        let geometry = plot.geometry(&settings.components, &panels, &[], &[], false)?;
        let scatter = points(&geometry.marks[0]);
        Ok((
            format!("{:?} {:?}", scatter.fit, scatter.errors),
            geometry.extents.clone(),
        ))
    };
    let plain = fitted(&settings)?;
    let mut dense = settings.clone();
    dense.components.scatter_marks = ScatterMarks::Density;
    assert_eq!(fitted(&dense)?, plain);
    settings.general.point_color = vec![field("temperature")];
    assert_eq!(fitted(&settings)?, plain);
    Ok(())
}

#[test]
fn a_colour_scale_is_ticked_as_what_it_shows() -> Result<()> {
    let mut components = PlotComponents::default();
    let number = plot_marks::format_number;
    let range = |components: &PlotComponents, scale, low, high| {
        layout::color_range(Some((low, high)), scale, components)
    };
    // Counts on a log scale: typed and labelled as they are.
    let log = range(&components, ColorScale::Log, 0.0, 3.2)?.unwrap();
    let (ticks, labels) = layout::color_ticks(log, ColorScale::Log, number);
    assert_eq!(ticks, [0.0, 1.0, 2.0, 3.0]);
    assert_eq!(labels, ["1", "10", "100", "1000"]);
    components.color_max = "100".into();
    let typed = range(&components, ColorScale::Log, 0.0, 3.2)?;
    assert_eq!(typed, Some((0.0, 2.0)));
    components.color_min = "0".into();
    assert!(range(&components, ColorScale::Log, 0.0, 3.2).is_err());
    assert_eq!(
        range(&components, ColorScale::Linear, 5.0, 7.0)?,
        Some((0.0, 100.0))
    );
    // Times: limits are typed as dates.
    let day = |day: u32| {
        chrono::NaiveDate::from_ymd_opt(2026, 3, day)
            .unwrap()
            .and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .timestamp_millis() as f64
    };
    assert!(range(&components, ColorScale::Time, day(1), day(9)).is_err());
    components.color_min = "2026-03-02".into();
    components.color_max = String::new();
    components.validate()?;
    let times = range(&components, ColorScale::Time, day(1), day(9))?.unwrap();
    assert_eq!(times, (day(2), day(9)));
    let (ticks, labels) = layout::color_ticks(times, ColorScale::Time, number);
    assert!((2..=7).contains(&ticks.len()), "{labels:?}");
    assert!(ticks.iter().all(|tick| (times.0..=times.1).contains(tick)));
    assert!(
        labels[0].contains("Mar") || labels[0].contains("03"),
        "{labels:?}"
    );
    assert!(range(&components, ColorScale::Linear, 0.0, 1.0).is_err());
    components.color_min = "soon".into();
    assert!(components.validate().is_err());
    Ok(())
}

#[test]
fn a_scatter_plot_keeps_its_legend_for_its_groups_lines() -> Result<()> {
    let mut components = PlotComponents::default();
    let lines = |components: &PlotComponents, series| {
        components.draws_group_lines(PlotType::Scatter, series)
    };
    assert!(!lines(&components, vec![2, 2].into_iter()));
    components.fit = ScatterFit::Linear;
    assert!(lines(&components, vec![1, 2].into_iter()));
    assert!(!lines(&components, vec![1, 1].into_iter()));
    components.fit = ScatterFit::None;
    components.trend = true;
    assert!(lines(&components, vec![2].into_iter()));
    components.trend = false;
    components.scatter_view = ScatterView::Agreement;
    assert!(lines(&components, vec![2].into_iter()));
    Ok(())
}

#[test]
fn a_scatter_plot_is_coloured_by_numbers_or_times() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("points.csv"), temp.path())?;
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let mut settings = scatter("values");
    settings.general.point_color = vec![field("room")];
    let error = prepare_plot(temp.path(), &revision, &table, &settings).unwrap_err();
    assert!(error.to_string().contains("Group by it"), "{error}");
    // A column kept from a coloured map colours nothing.
    settings.general.point_color = Vec::new();
    settings.general.color = vec![field("temperature")];
    let series = prepare_plot(temp.path(), &revision, &table, &settings)?;
    assert!(matches!(
        series[0].data,
        crate::line_plot::SeriesData::Points(_)
    ));
    // Nothing to colour by is said, not drawn in one colour.
    settings.general.point_color = vec!["timestamp".into()];
    let plot = prepared(temp.path(), &revision, &settings, (false, false))?;
    let panels = plot_panels(&plot, &[]);
    let error = plot.geometry(&settings.components, &panels, &[], &[], false);
    let error = error
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("No point has a value"), "{error}");
    Ok(())
}

#[test]
fn how_coloured_points_and_density_look() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("points.csv"), temp.path())?;
    let room = field("room");
    for name in ["value", "panels", "agreement", "deming", "trend"] {
        let mut look = scatter(name);
        look.groups = [room.clone()].into();
        look.legend.show = true;
        let mut panel = Vec::new();
        match name {
            // On log axes, with a line for each room, which the legend names.
            "value" => {
                look.general.point_color = vec![field("temperature")];
                look.axes.x_log = true;
                look.axes.y_log = true;
                look.components.fit = ScatterFit::Linear;
            }
            "panels" => {
                look.components.scatter_marks = ScatterMarks::Density;
                look.components.log_density = true;
                panel.push(room.clone());
            }
            "deming" => {
                look.components.fit = ScatterFit::Deming;
                look.components.error_ratio = "4".into();
                look.components.fit_band = true;
            }
            // On cells and log axes, in one group.
            "trend" => {
                look.groups.clear();
                look.components.scatter_marks = ScatterMarks::Density;
                look.components.fit = ScatterFit::Linear;
                look.components.fit_band = true;
                look.components.trend = true;
                look.axes.x_log = true;
                look.axes.y_log = true;
            }
            _ => {
                look.components.scatter_marks = ScatterMarks::Density;
                look.components.density_cells = 25;
            }
        }
        let mut plot = prepared(temp.path(), &revision, &look, (false, false))?;
        if name == "deming" {
            // Few enough for the band to show.
            let table = TableHistory::new(TableLayout::Full).settings()?;
            let mut series = prepare_plot(temp.path(), &revision, &table, &look)?;
            for series in &mut series {
                if let crate::line_plot::SeriesData::Points(points) = &mut series.data {
                    points.truncate(12);
                }
            }
            plot = PreparedPlot::new(series, look.general.clone(), Vec::new()).into();
        }
        let colors = series_colors(&plot, &panel, &mut SeriesColors::default())?;
        let figure = Figure {
            plot: &plot,
            legend: &look.legend,
            visual: &look.visual,
            canvas: &look.canvas,
            panel_variables: &panel,
            panel_layout: PanelLayout::default(),
            colors: &colors,
            components: &look.components,
            axes: &look.axes,
            references: &look.references,
            notes: &look.notes,
            style: &PlotStyle::default(),
        };
        let image = render_bitmap(&figure, 96.0)?;
        reference_renders::check_image(&format!("scatter-{name}.png"), &image)?;
    }
    Ok(())
}
