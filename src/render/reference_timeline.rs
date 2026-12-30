//! Timelines against `tests/reference/timeline`, where `make.py` works out
//! each minute's state in NumPy.

use super::reference_counts::import;
use super::*;
use crate::line_plot::{prepare_plot, SEVERAL_STATES};
use crate::plot_view::{PlotSettings, RowOrder};
use crate::table_view::{TableHistory, TableLayout};
use std::{collections::BTreeMap, path::Path};

const FOLDER: &str = "tests/reference/timeline";
const MINUTE: i64 = 60_000;

/// A stretch: from and to, in minutes, its state, and whether all of the
/// row's loggers that were recording have one.
type Stretch = (i64, i64, String, bool);

#[derive(serde::Deserialize)]
struct Expected {
    rows: Vec<String>,
    panel: Option<String>,
    told_apart: bool,
    gap: Option<u32>,
    gaps: (i64, i64),
    blank: usize,
    known: i64,
    several: i64,
    partly: i64,
    stretches: BTreeMap<String, Vec<Stretch>>,
    /// The minutes of each state in each row and day.
    days: BTreeMap<String, BTreeMap<String, i64>>,
}

fn field(name: &str) -> String {
    match name {
        "time" => "timestamp".to_owned(),
        name => format!("readings_{name}"),
    }
}

fn settings(rows: &[&str], panel: Option<&str>) -> PlotSettings {
    let mut settings = PlotSettings {
        general: PlotGeneral {
            plot_type: PlotType::Timeline,
            x: vec![field("time")],
            rows: rows.iter().map(|name| field(name)).collect(),
            state: vec![field("state")],
            monitor: vec![field("logger")],
            ..PlotGeneral::default()
        },
        ..PlotSettings::default()
    };
    if let Some(panel) = panel {
        settings.groups = [field(panel)].into();
        settings.panel.enabled = true;
        settings.panel.variables = vec![field(panel)];
    }
    settings
}

fn prepared(
    cache: &Path,
    revision: &crate::model::Revision,
    settings: &PlotSettings,
) -> Result<PreparedPlot> {
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let series = prepare_plot(cache, revision, &table, settings)?;
    Ok(PreparedPlot::new(
        series,
        settings.general.clone(),
        Vec::new(),
    ))
}

/// Every block with its row's name and its state, by row and then time.
fn blocks(plot: &PreparedPlot, settings: &PlotSettings) -> Result<Vec<(String, String, Block)>> {
    let panel: Vec<String> = settings.panel_variables().cloned().collect();
    let panels = plot_panels(plot, &panel);
    let geometry = plot.geometry(&settings.components, &panels, &panel, &[], false)?;
    let mut found = Vec::new();
    for (line, marks) in plot.series.iter().zip(&geometry.marks) {
        let Marks::Blocks(blocks) = marks else {
            panic!("a timeline's blocks");
        };
        for block in blocks {
            found.push((geometry.rows[block.row].clone(), line.label.clone(), *block));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.from.total_cmp(&b.2.from)));
    Ok(found)
}

#[test]
fn timelines_are_what_the_reference_works_out_by_the_minute() -> Result<()> {
    let expected: Vec<Expected> = serde_json::from_str(&std::fs::read_to_string(
        Path::new(FOLDER).join("timelines.json"),
    )?)?;
    assert_eq!(expected.len(), 7);
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("readings.csv"), temp.path())?;
    let start = chrono::NaiveDate::from_ymd_opt(2026, 3, 2)
        .and_then(|day| day.and_hms_opt(5, 0, 0))
        .unwrap()
        .and_utc()
        .timestamp_millis();
    for wanted in expected {
        let name = format!(
            "{:?} in {:?}, apart {}, gap {:?}",
            wanted.rows, wanted.panel, wanted.told_apart, wanted.gap
        );
        let rows: Vec<&str> = wanted.rows.iter().map(String::as_str).collect();
        let mut settings = settings(&rows, wanted.panel.as_deref());
        settings.general.gap_minutes = wanted.gap;
        if !wanted.told_apart {
            settings.general.monitor.clear();
        }
        let plot = prepared(temp.path(), &revision, &settings)?;
        let told = plot.told().unwrap();
        assert_eq!(told.known, wanted.known * MINUTE, "{name}");
        assert_eq!(told.several, wanted.several * MINUTE, "{name}");
        assert_eq!(told.partly, wanted.partly * MINUTE, "{name}");
        assert_eq!(told.blank, wanted.blank, "{name}");
        let gaps = (wanted.gaps.0 * MINUTE, wanted.gaps.1 * MINUTE);
        assert_eq!(told.gap, Some(gaps), "{name}");

        let mut found: BTreeMap<String, Vec<Stretch>> = BTreeMap::new();
        for (row, state, block) in blocks(&plot, &settings)? {
            let minute = |time: f64| (time as i64 - start) / MINUTE;
            found.entry(row).or_default().push((
                minute(block.from),
                minute(block.to),
                state,
                block.whole,
            ));
        }
        assert_eq!(found, wanted.stretches, "{name}");

        settings.components.day_rows = true;
        let mut days: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
        for (row, state, block) in blocks(&plot, &settings)? {
            assert!(0.0 <= block.from && block.from < block.to && block.to <= 24.0);
            *days.entry(row).or_default().entry(state).or_default() +=
                (block.to - block.from) * 60.0;
        }
        let days: BTreeMap<String, BTreeMap<String, i64>> = days
            .into_iter()
            .map(|(row, states)| {
                let rounded = states.into_iter().map(|(state, minutes)| {
                    assert!((minutes - minutes.round()).abs() < 1e-6);
                    (state, minutes.round() as i64)
                });
                (row, rounded.collect())
            })
            .collect();
        assert_eq!(days, wanted.days, "{name} by day");
    }
    Ok(())
}

#[test]
fn a_timelines_panels_have_their_own_rows_and_its_states_one_colour() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("readings.csv"), temp.path())?;
    let mut settings = settings(&["household"], Some("arm"));
    let plot = prepared(temp.path(), &revision, &settings)?;
    let panel = vec![field("arm")];
    let panels = plot_panels(&plot, &panel);
    let geometry = plot.geometry(&settings.components, &panels, &panel, &[], false)?;
    // From the bottom: the last panel's last row is the lowest.
    assert_eq!(geometry.rows, ["H2", "H1", "H4", "H3"]);
    let ranges = panel_ranges(
        PlotType::Timeline,
        &geometry,
        &panels,
        None,
        &PlotAxes::default(),
        &[],
    )?;
    assert_eq!(ranges[0].1, (1.5, 3.5));
    assert_eq!(ranges[1].1, (-0.5, 1.5));
    assert_eq!(ranges[0].0, ranges[1].0, "time is shared");

    let colors = series_colors(&plot, &panel, &mut SeriesColors::default())?;
    let mut by_state: BTreeMap<&str, BTreeSet<[u8; 3]>> = BTreeMap::new();
    for (line, color) in plot.series.iter().zip(&colors) {
        let color = [color.0, color.1, color.2];
        by_state.entry(&line.label).or_default().insert(color);
    }
    assert!(by_state.values().all(|colors| colors.len() == 1));
    assert_eq!(by_state[SEVERAL_STATES], [[90, 90, 90]].into());

    // By first reading, the household that starts first is at the top.
    settings.components.row_order = RowOrder::Start;
    settings.panel.enabled = false;
    settings.groups.clear();
    let plot = prepared(temp.path(), &revision, &settings)?;
    let panels = plot_panels(&plot, &[]);
    let geometry = plot.geometry(&settings.components, &panels, &[], &[], false)?;
    assert_eq!(geometry.rows, ["H2", "H4", "H3", "H1"]);
    // A grouping column that makes no panels names rows of its own.
    settings.groups = [field("arm")].into();
    settings.components.row_order = RowOrder::Name;
    let plot = prepared(temp.path(), &revision, &settings)?;
    let panels = plot_panels(&plot, &[]);
    let geometry = plot.geometry(&settings.components, &panels, &[], &[], false)?;
    assert_eq!(geometry.rows[3], "Control · H3");
    assert_eq!(geometry.row_title, "readings_arm · readings_household");
    Ok(())
}

#[test]
fn a_timeline_says_what_it_cannot_show() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("readings.csv"), temp.path())?;
    let error = |settings: &PlotSettings| match prepared(temp.path(), &revision, settings) {
        Ok(_) => panic!("no error"),
        Err(error) => error.to_string(),
    };
    let mut wrong = settings(&["household"], None);
    wrong.general.state = vec!["timestamp".into()];
    assert!(error(&wrong).contains("holds times, not states"));
    wrong.general.state.clear();
    assert!(error(&wrong).contains("Select the column of states"));
    wrong = settings(&["household"], None);
    wrong.general.gap_minutes = Some(0);
    assert!(error(&wrong).contains("between 1 and 43200 minutes"));
    wrong = settings(&["village"], None);
    assert!(error(&wrong).contains("Rows: readings_village is unavailable"));

    // Too many values to be states.
    let many = temp.path().join("levels.csv");
    let rows: String = (0..40)
        .map(|i| format!("2026-03-02 05:{i:02}:00,{}\n", f64::from(i) * 1.5))
        .collect();
    std::fs::write(&many, format!("time,pm\n{rows}"))?;
    let cache = temp.path().join("many");
    std::fs::create_dir(&cache)?;
    let revision = import(&many, &cache)?;
    let mut levels = settings(&[], None);
    levels.general.state = vec!["levels_pm".into()];
    levels.general.monitor.clear();
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let error = prepare_plot(&cache, &revision, &table, &levels).unwrap_err();
    assert!(error.to_string().contains("if(levels_pm > 35"), "{error}");
    Ok(())
}

#[test]
fn how_timelines_look() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let revision = import(&Path::new(FOLDER).join("readings.csv"), temp.path())?;
    for name in ["rows", "panels", "days"] {
        let mut look = settings(&["household"], (name == "panels").then_some("arm"));
        look.legend.show = true;
        match name {
            "days" => look.components.day_rows = true,
            // From noon to midnight.
            "panels" => {
                look.axes.x_min = "2026-03-02 12:00".into();
                look.axes.x_max = "2026-03-03 00:00".into();
            }
            _ => {}
        }
        let panel: Vec<String> = look.panel_variables().cloned().collect();
        let plot = prepared(temp.path(), &revision, &look)?;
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
        reference_renders::check_image(&format!("timeline-{name}.png"), &image)?;
    }
    Ok(())
}
