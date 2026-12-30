//! Bar plots that count rows, against `tests/reference/counted`, where
//! `make.py` works them out with Python's sets and SciPy.

use super::*;
use crate::ingest::{
    table_import::{self, ImportFile, Role},
    ScanCancellation,
};
use crate::line_plot::prepare_plot;
use crate::plot_view::{ErrorBars, PlotSettings, RowShare};
use crate::table_view::{TableHistory, TableLayout};
use std::{collections::BTreeMap, path::Path};

#[derive(serde::Deserialize)]
struct Expected {
    x: String,
    groups: Vec<String>,
    panel: Option<String>,
    unit: Option<String>,
    no_answer: bool,
    share: RowShare,
    series: Vec<ExpectedSeries>,
    /// How many each category has, by panel.
    n: BTreeMap<String, BTreeMap<String, usize>>,
    /// Rows, then households.
    left_out: [usize; 2],
}

#[derive(serde::Deserialize)]
struct ExpectedSeries {
    key: Vec<String>,
    /// The count alone, or the share and its interval.
    bars: BTreeMap<String, Vec<f64>>,
}

/// A table as one source, its text columns as they are.
pub(super) fn import(path: &Path, cache: &Path) -> Result<crate::model::Revision> {
    let file = ImportFile {
        path: path.to_owned(),
        sheet: None,
    };
    let (_, mut plan) = table_import::read(&file, None, &ScanCancellation::default())?;
    for column in &mut plan.columns {
        if column.role == Role::Metadata {
            column.role = Role::Measurement;
        }
    }
    table_import::import(&plan, cache, &ScanCancellation::default())
}

#[test]
fn counts_and_shares_are_what_the_reference_works_out() -> Result<()> {
    let folder = Path::new("tests/reference/counted");
    let expected: Vec<Expected> =
        serde_json::from_str(&std::fs::read_to_string(folder.join("plots.json"))?)?;
    assert!(expected.len() > 100);
    let temp = tempfile::tempdir()?;
    let revision = import(&folder.join("survey.csv"), temp.path())?;
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let field = |name: &String| format!("survey_{name}");

    for wanted in expected {
        let name = format!(
            "{} by {:?} in {:?}, {:?} of {:?}, blanks {}",
            wanted.x, wanted.groups, wanted.panel, wanted.share, wanted.unit, wanted.no_answer
        );
        let mut settings = PlotSettings {
            general: PlotGeneral {
                plot_type: PlotType::Bar,
                x: vec![field(&wanted.x)],
                count_rows: true,
                unit: wanted.unit.iter().map(field).collect(),
                no_answer: wanted.no_answer,
                ..PlotGeneral::default()
            },
            groups: wanted.groups.iter().map(field).collect(),
            ..PlotSettings::default()
        };
        if wanted.x == "fuels" || wanted.groups.iter().any(|group| group == "fuels") {
            settings.general.answers_in = vec!["survey_fuels".into()];
        }
        settings.components.row_share = wanted.share;
        settings.components.error_bars = ErrorBars::Ci95;
        settings.components.show_counts = true;
        let series = prepare_plot(temp.path(), &revision, &table, &settings)?;
        let plot = PreparedPlot::new(series, settings.general.clone(), Vec::new());
        let panel: Vec<String> = wanted.panel.iter().map(field).collect();
        let panels = plot_panels(&plot, &panel);
        let geometry = plot.geometry(&settings.components, &panels, &panel, &[], false)?;
        let XAxis::Categories(names) = &geometry.x_axis else {
            panic!("{name}: categories")
        };
        let (left_out, _) = plot.counted().unwrap();
        assert_eq!([left_out.rows, left_out.units], wanted.left_out, "{name}");
        assert_eq!(plot.series.len(), wanted.series.len(), "{name}");
        for (index, series) in plot.series.iter().enumerate() {
            // The groups are kept in their columns' order.
            let of = |group: &String| {
                let value = series.identity.group_value(&field(group)).unwrap();
                display_view_cell(&field(group), value.clone())
            };
            let key: Vec<String> = wanted.groups.iter().map(of).collect();
            let expected = wanted
                .series
                .iter()
                .find(|series| series.key == key)
                .unwrap_or_else(|| panic!("{name}: no {key:?}"));
            let Marks::Bars(bars) = &geometry.marks[index] else {
                panic!("{name}: bars")
            };
            assert_eq!(bars.len(), expected.bars.len(), "{name} {key:?}");
            for bar in bars {
                let category = &names[bar.category];
                let found: Vec<f64> = std::iter::once(bar.top)
                    .chain(
                        bar.error
                            .iter()
                            .flat_map(|(down, up)| [bar.top - down, bar.top + up]),
                    )
                    .collect();
                let expected = &expected.bars[category];
                assert_eq!(found.len(), expected.len(), "{name} {key:?} {category}");
                for (found, expected) in found.iter().zip(expected) {
                    assert!(
                        (found - expected).abs() < 1e-9,
                        "{name} {key:?} {category}: {found} is not {expected}"
                    );
                }
            }
        }
        for shown in &panels {
            let first = shown.series[0];
            let of = match &panel[..] {
                [panel] => {
                    let value = plot.series[first].identity.group_value(panel).unwrap();
                    display_view_cell(panel, value.clone())
                }
                _ => String::new(),
            };
            // Shares of a group say how many of its whole.
            if wanted.share == RowShare::Group {
                continue;
            }
            for (place, category) in names.iter().enumerate() {
                let n = wanted.n[&of].get(category).copied().unwrap_or(0);
                let label = geometry.count_label(place, &shown.series);
                assert_eq!(label, Some(format!("n = {n}")), "{name} {of} {category}");
            }
        }
    }
    Ok(())
}

/// A bar plot of rows, its bars' bottoms and tops by category and series,
/// and why they do not stack.
fn stacked(plot: &PreparedPlot, components: &PlotComponents) -> Result<Stacked> {
    let panels = plot_panels(plot, &[]);
    let geometry = plot.geometry(components, &panels, &[], &[], false)?;
    let XAxis::Categories(names) = &geometry.x_axis else {
        panic!("categories")
    };
    let bars = geometry
        .marks
        .iter()
        .map(|marks| match marks {
            Marks::Bars(bars) => bars
                .iter()
                .map(|bar| (names[bar.category].clone(), bar.bottom, bar.top))
                .collect(),
            _ => panic!("bars"),
        })
        .collect();
    Ok((names.clone(), bars, plot.counted().unwrap().1))
}

type Stacked = (Vec<String>, Vec<Vec<(String, f64, f64)>>, Option<Beside>);

#[test]
fn bars_of_rows_stack_only_where_a_whole_is_shared() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("visits.csv");
    std::fs::write(
        &path,
        "hhid,season,stove,fuels\n\
         A,dry,LPG,Gas; Wood\n\
         A,wet,Three stones,Wood\n\
         B,dry,LPG,Gas\n\
         B,wet,LPG,Gas\n\
         C,dry,Three stones,Wood ;Dung cakes\n\
         C,dry,LPG,\n\
         D,wet,,Wood\n",
    )?;
    let cache = temp.path().join("cache");
    let revision = import(&path, &cache)?;
    let cache = cache.canonicalize()?;
    let table = TableHistory::new(TableLayout::Full).settings()?;
    let prepared = |settings: &PlotSettings| -> Result<PreparedPlot> {
        Ok(PreparedPlot::new(
            prepare_plot(&cache, &revision, &table, settings)?,
            settings.general.clone(),
            Vec::new(),
        ))
    };
    let mut settings = PlotSettings {
        general: PlotGeneral {
            plot_type: PlotType::Bar,
            x: vec!["visits_season".into()],
            count_rows: true,
            ..PlotGeneral::default()
        },
        groups: ["visits_stove".to_owned()].into(),
        ..PlotSettings::default()
    };
    settings.components.stacked_bars = true;
    settings.components.error_bars = ErrorBars::Ci95;
    settings.components.row_share = RowShare::Category;

    // Rows: each category's shares stack to 100%, without intervals.
    let plot = prepared(&settings)?;
    let (names, bars, beside) = stacked(&plot, &settings.components)?;
    assert_eq!(
        (names, beside),
        (vec!["dry".to_owned(), "wet".to_owned()], None)
    );
    let of = |name: &str, bottom, top| (name.to_owned(), bottom, top);
    assert_eq!(bars[0], [of("dry", 0.0, 75.0), of("wet", 0.0, 50.0)]);
    assert_eq!(bars[1], [of("dry", 75.0, 100.0), of("wet", 50.0, 100.0)]);
    assert_eq!(plot.counted().unwrap().0.rows, 1);
    let title = |plot: &PreparedPlot, components: &PlotComponents| {
        y_axis_title(
            plot,
            components,
            &PlotAxes::default(),
            &PlotStyle::default(),
        )
    };
    assert_eq!(title(&plot, &settings.components), "Share of rows (%)");

    // Household C has both stoves in the dry season, so households' bars
    // stand side by side; so do shares of each group, whatever they count.
    let mut households = settings.clone();
    households.general.unit = vec!["visits_hhid".into()];
    let plot = prepared(&households)?;
    let (_, bars, beside) = stacked(&plot, &households.components)?;
    assert_eq!(beside, Some(Beside::Repeated));
    assert_eq!(bars[1][0], of("dry", 0.0, 100.0 / 3.0));
    assert_eq!(plot.counted().unwrap().0.units, 1);
    assert_eq!(
        title(&plot, &households.components),
        "Share of visits_hhid (%)"
    );
    let mut shares = settings.clone();
    shares.components.row_share = RowShare::Group;
    let plot = prepared(&shares)?;
    let (_, bars, beside) = stacked(&plot, &shares.components)?;
    assert_eq!(beside, Some(Beside::Groups));
    assert_eq!(bars[0], [of("dry", 0.0, 75.0), of("wet", 0.0, 25.0)]);
    shares.components.show_counts = true;
    let panels = plot_panels(&plot, &[]);
    let shown = plot.geometry(&shares.components, &panels, &[], &[], false)?;
    assert_eq!(
        shown.count_label(0, &[0, 1]).as_deref(),
        Some("n = 3/4, 1/2")
    );

    // Blanks as an answer of their own, after the others and counted in the
    // shares.
    let mut blanks = settings.clone();
    blanks.general.no_answer = true;
    let plot = prepared(&blanks)?;
    let (_, bars, _) = stacked(&plot, &blanks.components)?;
    assert_eq!(plot.series[2].label, "No answer");
    assert_eq!(bars[2][0], of("dry", 100.0, 100.0));
    assert_eq!(bars[2][1].0, "wet");
    assert!((bars[2][1].2 - 100.0).abs() < 1e-9);
    assert_eq!(plot.counted().unwrap().0, Default::default());

    // Answers with spaces of their own, between semicolons.
    let mut fuels = settings.clone();
    fuels.groups.clear();
    fuels.general.x = vec!["visits_fuels".into()];
    fuels.general.answers_in = fuels.general.x.clone();
    fuels.general.answer_separator = crate::plot_view::AnswerSeparator::Semicolons;
    fuels.general.no_answer = true;
    fuels.components.row_share = RowShare::Count;
    let plot = prepared(&fuels)?;
    let (names, bars, beside) = stacked(&plot, &fuels.components)?;
    assert_eq!(names, ["Dung cakes", "Gas", "Wood", "No answer"]);
    let tops: Vec<f64> = bars[0].iter().map(|bar| bar.2).collect();
    assert_eq!(tops, [1.0, 3.0, 4.0, 1.0]);
    assert_eq!(beside, Some(Beside::Repeated));
    assert_eq!(title(&plot, &fuels.components), "Count of rows");

    // Several answers must be in a column of the plot.
    let mut stray = settings.clone();
    stray.general.answers_in = vec!["visits_fuels".into()];
    let error = prepared(&stray).err().unwrap().to_string();
    assert!(
        error.contains("neither a category nor a grouping"),
        "{error}"
    );
    // Without categories, one bar of every row; a hidden category keeps
    // its part in the whole.
    let mut all = settings.clone();
    all.groups.clear();
    all.general.x.clear();
    all.components.row_share = RowShare::Count;
    let plot = prepared(&all)?;
    assert_eq!(stacked(&plot, &all.components)?.1, [[of("", 0.0, 7.0)]]);
    let mut hidden = shares.clone();
    hidden.components.hidden_categories = ["wet".to_owned()].into();
    let plot = prepared(&hidden)?;
    assert_eq!(
        stacked(&plot, &hidden.components)?.1[0],
        [of("dry", 0.0, 75.0)]
    );

    // How they look: stacked shares, and households by fuel with intervals.
    let survey = import(
        Path::new("tests/reference/counted/survey.csv"),
        &temp.path().join("s"),
    )?;
    let looks = [
        ("stacked", "village", "arm", RowShare::Category, true, false),
        ("fuels", "fuels", "arm", RowShare::Group, false, false),
        ("across", "fuels", "arm", RowShare::Group, false, true),
    ];
    for (name, x, group, share, stacks, horizontal) in looks {
        let mut look = settings.clone();
        look.general.x = vec![format!("survey_{x}")];
        look.groups = [format!("survey_{group}")].into();
        look.general.unit = vec!["survey_hhid".into()];
        if x == "fuels" {
            look.general.answers_in = look.general.x.clone();
        }
        look.components.row_share = share;
        look.components.stacked_bars = stacks;
        look.components.horizontal = horizontal;
        look.components.show_counts = true;
        look.legend.show = true;
        let series = prepare_plot(&temp.path().join("s"), &survey, &table, &look)?;
        let plot = PreparedPlot::new(series, look.general.clone(), Vec::new());
        let colors = series_colors(&plot, &[], &mut SeriesColors::default())?;
        let figure = Figure {
            plot: &plot,
            legend: &look.legend,
            visual: &look.visual,
            canvas: &look.canvas,
            panel_variables: &[],
            panel_layout: PanelLayout::default(),
            colors: &colors,
            components: &look.components,
            axes: &look.axes,
            references: &look.references,
            notes: &look.notes,
            style: &PlotStyle::default(),
        };
        let image = render_bitmap(&figure, 96.0)?;
        reference_renders::check_image(&format!("counted-{name}.png"), &image)?;
    }
    Ok(())
}
