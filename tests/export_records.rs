//! The records saved beside exports say what each was made from, with the
//! rows each step left.
use sensor_workbench::{
    coverage::CoverageSettings,
    dataset::{Condition, Value},
    demo,
    demo::project::{create_in, HOUSEHOLDS, MONITORS, STOVE_VIEW, VILLAGES, VILLAGE_VIEW},
    export_record::{ExportRecord, SharedFilters, Shown},
    ingest,
    linked::{
        pairs::PlacedLink,
        shared::{shared, Hop, Kept, Restriction},
        DatasetLink, LinkColumn, LinkPair, LinkRule, Several,
    },
    model::{Config, Document, Revision, IDENTIFIER},
    plot_view::{
        PlotAxes, PlotComponents, PlotEdit, PlotGeneral, PlotType, ScatterFit, ScatterMarks,
    },
    project,
    projects::Project,
    table_view::{
        Aggregation, ColumnEdit, ColumnKind, CompletenessScreen, OwnedFilter, Statistic, TableEdit,
        TableHistory, TableLayout, TimeBasis, TimeBin, TimeUnit,
    },
};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};

fn record(document: Document, revision: Revision, shown: Shown) -> ExportRecord {
    ExportRecord {
        dataset: "Kitchens".into(),
        file: Some("kitchens.swb".into()),
        unsaved: true,
        view: Some("A view".into()),
        info: "For the paper.".into(),
        document,
        revision: Arc::new(revision),
        shared: None,
        shown,
    }
}

fn text(record: &ExportRecord) -> String {
    // 2026-12-28 11:40 UTC.
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_458_000);
    let export = Path::new("/home/ada/figures/kitchens.png");
    let text = record.text(export, at).unwrap();
    assert!(!text.contains("/home/ada"), "{text}");
    assert!(!text.contains("could not"), "{text}");
    text
}

/// Whether the lines are in the text, in this order, whatever their indent.
#[track_caller]
fn has(text: &str, lines: &[&str]) {
    let mut rest = text.lines().map(str::trim);
    for line in lines {
        assert!(rest.any(|other| other == *line), "{line:?} in:\n{text}");
    }
}

fn plotted(history: &TableHistory) -> Shown {
    Shown::Plot(
        history.settings().unwrap(),
        Box::new(history.plot_settings()),
    )
}

/// A monitor that read every hour of one day, and six hours of the next:
/// a blank, two zeros and a negative among them.
fn two_days(folder: &Path) -> (Document, Revision) {
    let logs = folder.join("logs/kitchen");
    std::fs::create_dir_all(&logs).unwrap();
    let mut csv = String::from("timestamp,pm\n");
    for hour in 0..24 {
        let value = match hour {
            3 => "NA".to_owned(),
            5 => "0".to_owned(),
            6 => "-1".to_owned(),
            hour => (hour * 10).to_string(),
        };
        csv += &format!("2026-01-05T{hour:02}:00:00Z,{value}\n");
    }
    for hour in [0, 1, 2, 3, 4, 23] {
        csv += &format!("2026-01-06T{hour:02}:00:00Z,50\n");
    }
    std::fs::write(logs.join("one.csv"), csv).unwrap();
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference/schema.toml");
    let config = Config::load(&schema).unwrap();
    let cache = folder.join("cache");
    let revision = ingest::scan(&folder.join("logs"), &cache, &config).unwrap();
    let document = Document::new(cache.canonicalize().unwrap(), revision.id.clone());
    (document, revision)
}

fn keep(field: &str, condition: Condition) -> TableEdit {
    TableEdit::AddFilter {
        filter: OwnedFilter {
            field: field.into(),
            condition,
        },
    }
}

fn hourly(unit: TimeUnit) -> TimeBin {
    TimeBin {
        field: "timestamp".into(),
        amount: 1,
        unit,
    }
}

#[test]
fn each_step_says_the_rows_it_left() {
    let temp = tempfile::tempdir().unwrap();
    let (document, revision) = two_days(temp.path());
    let bytes = std::fs::read(temp.path().join("logs/kitchen/one.csv")).unwrap();
    let fingerprint = &blake3::hash(&bytes).to_hex()[..16];
    let mut history = TableHistory::new(TableLayout::Full);
    for edit in [
        // Leaves out 200 to 230.
        keep(
            "m_pm",
            Condition::Negated(Box::new(Condition::Ge(Value::Number(200.0)))),
        ),
        TableEdit::ColumnValues {
            edit: ColumnEdit::Calculate {
                target: "mg".into(),
                expression: "col('m_pm') /\n 1000".into(),
                kind: ColumnKind::Number,
            },
        },
        TableEdit::Aggregate {
            specification: Aggregation {
                group_by: vec![IDENTIFIER.into(), "site".into()],
                values: vec!["m_pm".into(), "mg".into()],
                statistics: vec![Statistic::Mean, Statistic::CiLow, Statistic::CiHigh],
                time: Some(hourly(TimeUnit::Hour)),
                calendar: None,
                completeness: Some(CompletenessScreen {
                    interval: hourly(TimeUnit::Day),
                    minimum_percent: 75,
                }),
                events: None,
                threshold: None,
                empty_windows: false,
                skip_nonpositive: false,
                time_basis: TimeBasis::SourceLocal,
                confidence: 90,
            },
        },
        keep("m_pm_mean", Condition::Gt(Value::Number(100.0))),
    ] {
        history.push(edit).unwrap();
    }
    let settings = history.settings().unwrap();
    let text = text(&record(document, revision, Shown::Table(settings)));
    assert!(
        text.starts_with("kitchens.png\nExported 2026-12-28 11:40 UTC by Sensor Workbench "),
        "{text}"
    );
    has(
        &text,
        &[
            "Dataset: Kitchens (kitchens.swb), with changes not saved in it",
            "View: A view",
            "30 rows and 1 source file",
            "Read with: m v1",
            "The view's info text:",
            "For the paper.",
            "Steps",
            "1. Keep rows where not (m_pm ≥ 200) (30 → 26 rows)",
            "2. New column mg = col('m_pm') / 1000",
            // Of the first day 19 values are left, and of the second 6.
            "3. Aggregate by identifier, site, windows of 1 hour of Datetime, in each source's \
             local time (Europe/London) (26 → 20 rows)",
            "mean, ci_low (90%), ci_high (90%) of m_pm, mg",
            "Minimum completeness: 75% of the readings expected in windows of 1 day",
            "m_pm: 6 of 25 values left out",
            "mg: 6 of 25 values left out",
            "Times are in each source's local time (Europe/London)",
            "Columns",
            "m_pm_ci90_low",
            "Source files",
            &format!("kitchen/one.csv  {fingerprint}"),
        ],
    );
}

#[test]
fn a_plot_says_what_it_leaves_out() {
    let temp = tempfile::tempdir().unwrap();
    let (document, revision) = two_days(temp.path());
    let mut history = TableHistory::new(TableLayout::Full);
    let plot = |edit| TableEdit::Plot { edit };
    for edit in [
        plot(PlotEdit::General {
            settings: PlotGeneral {
                plot_type: PlotType::Line,
                x: vec!["timestamp".into()],
                y: vec!["m_pm".into()],
                ..PlotGeneral::default()
            },
        }),
        plot(PlotEdit::Axes {
            settings: PlotAxes {
                y_log: true,
                x_log: true,
                y_max: "500".into(),
                ..PlotAxes::default()
            },
        }),
    ] {
        history.push(edit).unwrap();
    }
    let said = [
        "Type: Line",
        "X: Datetime",
        "Y: m_pm",
        // A time axis has no log scale.
        "Y axis: log scale, up to 500",
        "Blank, so not drawn: 1 row in m_pm",
        "At or below zero on a log axis, so not drawn: 3 rows in m_pm",
    ];
    let of = |history: &TableHistory| {
        text(&record(
            document.clone(),
            revision.clone(),
            plotted(history),
        ))
    };
    let without_steps = of(&history);
    has(&without_steps, &["Steps", "None: the dataset's own table"]);
    has(&without_steps, &said);
    assert!(!without_steps.contains("X axis"), "{without_steps}");
    // Counted another way where a column was made.
    history
        .push(TableEdit::ColumnValues {
            edit: ColumnEdit::Add {
                name: "note".into(),
                kind: ColumnKind::Text,
            },
        })
        .unwrap();
    let with_a_step = of(&history);
    has(&with_a_step, &["1. New blank column note (text)"]);
    has(&with_a_step, &said);
    // Bars are worked out before they go on a log scale.
    for edit in [
        plot(PlotEdit::General {
            settings: PlotGeneral {
                plot_type: PlotType::Bar,
                x: vec!["site".into()],
                y: vec!["m_pm".into()],
                ..PlotGeneral::default()
            },
        }),
        plot(PlotEdit::Components {
            settings: Box::new(PlotComponents {
                error_bars: sensor_workbench::plot_view::ErrorBars::Ci95,
                hidden_categories: ["porch".to_owned()].into(),
                ..PlotComponents::default()
            }),
        }),
    ] {
        history.push(edit).unwrap();
    }
    let bars = of(&history);
    has(
        &bars,
        &[
            "Categories: site",
            "Bars show the mean, with error bars: 95% confidence interval (Student's t)",
            "Categories hidden: porch",
        ],
    );
    assert!(!bars.contains("At or below zero"), "{bars}");
    // A scatter plot says how its line was fitted, and what its colours show.
    let scatter = PlotGeneral {
        plot_type: PlotType::Scatter,
        x: vec!["m_pm".into()],
        y: vec!["m_pm".into()],
        point_color: vec!["timestamp".into()],
        ..PlotGeneral::default()
    };
    let mut fits = PlotComponents {
        fit: ScatterFit::Deming,
        error_ratio: "4".into(),
        fit_band: true,
        trend: true,
        ..PlotComponents::default()
    };
    history
        .push(plot(PlotEdit::General { settings: scatter }))
        .unwrap();
    history
        .push(plot(PlotEdit::Components {
            settings: Box::new(fits.clone()),
        }))
        .unwrap();
    let coloured = of(&history);
    has(
        &coloured,
        &[
            "Coloured by: Datetime",
            "Line fitted: Deming's method, for errors in both X and Y, with the variance of Y's \
             errors 4 times that of X's",
            "Band: the fitted line's 95% confidence interval, taking the points as independent \
             of each other",
            "Smooth trend: LOWESS over the nearest 67% of the points",
        ],
    );
    fits.scatter_marks = ScatterMarks::Density;
    history
        .push(plot(PlotEdit::Components {
            settings: Box::new(fits),
        }))
        .unwrap();
    let dense = of(&history);
    has(
        &dense,
        &["Shown as density: how many points fall in each of 50 × 50 cells over their range"],
    );
    assert!(!dense.contains("Coloured by"), "{dense}");
    // A timeline says how long a state lasts.
    for edit in [
        plot(PlotEdit::General {
            settings: PlotGeneral {
                plot_type: PlotType::Timeline,
                x: vec!["timestamp".into()],
                y: vec!["m_pm".into()],
                rows: vec!["site".into()],
                state: vec!["site".into()],
                gap_minutes: Some(90),
                ..PlotGeneral::default()
            },
        }),
        plot(PlotEdit::Components {
            settings: Box::new(PlotComponents {
                day_rows: true,
                ..PlotComponents::default()
            }),
        }),
    ] {
        history.push(edit).unwrap();
    }
    let timeline = of(&history);
    has(
        &timeline,
        &[
            "Type: Timeline",
            "Time: Datetime",
            "State: site",
            "Rows: site",
            "Each reading's state lasts until its source's next one, unless that comes after \
             more than 90 minutes: then it lasts the source's usual time between readings, and \
             what follows is blank",
            "One row for each day, over its hours",
        ],
    );
    assert!(!timeline.contains("m_pm\n"), "{timeline}");
    // Estimates go on it as the table has them.
    for edit in [
        plot(PlotEdit::General {
            settings: PlotGeneral {
                plot_type: PlotType::Estimates,
                x: vec!["site".into()],
                y: vec!["m_pm".into()],
                low: vec!["m_pm".into()],
                high: vec!["m_pm".into()],
                ..PlotGeneral::default()
            },
        }),
        plot(PlotEdit::Components {
            settings: Box::new(PlotComponents {
                no_effect: sensor_workbench::plot_view::NoEffect::One,
                ..PlotComponents::default()
            }),
        }),
    ] {
        history.push(edit).unwrap();
    }
    has(
        &of(&history),
        &[
            "Rows named by: site",
            "Estimates: m_pm",
            "Interval from and to: m_pm, m_pm",
            "One table row each, drawn as given: nothing is calculated",
            "Dashed line at 1: a ratio of no difference",
            "At or below zero on a log axis, so not drawn: 3 rows in m_pm",
        ],
    );
    // Counted rows say of what a share is.
    for edit in [
        plot(PlotEdit::General {
            settings: PlotGeneral {
                plot_type: PlotType::Bar,
                x: vec!["site".into()],
                count_rows: true,
                answers_in: vec!["site".into()],
                unit: vec!["m_pm".into()],
                no_answer: true,
                ..PlotGeneral::default()
            },
        }),
        plot(PlotEdit::Components {
            settings: Box::new(PlotComponents {
                row_share: sensor_workbench::plot_view::RowShare::Group,
                error_bars: sensor_workbench::plot_view::ErrorBars::Ci95,
                ..PlotComponents::default()
            }),
        }),
    ] {
        history.push(edit).unwrap();
    }
    has(
        &of(&history),
        &[
            "Categories: site",
            "Each m_pm counts once in each category and group",
            "Bars show the percentage of those counted in each group",
            "Error bars: 95% confidence interval (Wilson's)",
            "Several answers in site, separated by spaces: a row counts under each",
            "Blanks are shown as No answer",
            "Blank, so not drawn: 1 row in m_pm",
        ],
    );
}

/// The demo project's monitors, as its links and a filter on the villages
/// give them.
#[test]
fn links_and_shared_filters_are_told() {
    let temp = tempfile::tempdir().unwrap();
    let project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    let file = |name: &str| project.path_of(name).unwrap();
    let of_view = |name: &str, kept: Option<Kept>, filters: Option<SharedFilters>| {
        let view = project.view(name).unwrap();
        let (document, revision, _workspace) = project::open(&file(&view.dataset)).unwrap();
        let mut opened = project
            .open_view(view, &document.workspace, &revision)
            .history;
        if let Some(kept) = kept {
            opened.keep_rows(kept);
        }
        let mut record = record(document, revision, plotted(&opened));
        record.shared = filters;
        text(&record)
    };
    let stoves = of_view(STOVE_VIEW, None, None);
    has(
        &stoves,
        &[
            "1. Bring in stove from Households",
            "Matched where hhid equals hhid",
            "48 of 2,304 rows have no match, so are blank",
            "2. Aggregate by stove, hhid, round (2,304 → 48 rows)",
            "Blank, so not drawn: 1 row in stove",
            "Linked datasets",
            "Households.swb: 24 rows from 1 source file",
            "Source files of Kitchens",
            "Source files of Households",
        ],
    );
    let villages = of_view(VILLAGE_VIEW, None, None);
    has(
        &villages,
        &[
            "1. Bring in households (hhid), count of the matches from Households",
            "Matched where village equals village; several are summarised",
            "2. Bring in pm25_mean (pm25), mean of the matches from Monitors",
            "To Households where village equals village",
            "To Monitors where hhid equals hhid; several are summarised",
            "Households.swb: 24 rows from 1 source file",
            "Monitors.swb: 2,304 rows from 1 source file",
        ],
    );

    let back = |name: &str| {
        let mut links = project.links().iter();
        let (_, rule) = links.find(|(link, _)| link == name).unwrap();
        Hop {
            link: PlacedLink {
                from: file(&rule.from),
                to: file(&rule.to),
                rule: rule.clone(),
            },
            forward: false,
        }
    };
    let filter = OwnedFilter {
        field: "district".into(),
        condition: Condition::In(
            ["North", "East", "West", "Port"]
                .map(|name| Value::Text(name.into()))
                .to_vec(),
        ),
    };
    let north = Restriction {
        file: file(VILLAGES),
        filters: vec![filter.clone()],
        way: vec![back("village of household"), back("household monitored")],
    };
    let kept = shared(&file(MONITORS), &[north], false).unwrap();
    let filters = SharedFilters {
        filters: vec![(VILLAGES.to_owned(), filter)],
        notes: vec!["Of the rows left out, 48 have no match".into()],
    };
    let shared = of_view(STOVE_VIEW, Some(kept.kept), Some(filters));
    has(
        &shared,
        &[
            "Filters shared from the project's datasets",
            // Every value, where the app's own labels name the first few.
            "Villages: district is North or East or West or Port",
            "Of the rows left out, 48 have no match",
            "1. Shared filters (2,304 → 1,104 rows)",
            "2. Bring in stove from Households",
            "Matched where hhid equals hhid",
            "3. Aggregate by stove, hhid, round (1,104 → 23 rows)",
        ],
    );
    // H25, which is not among the households, is not in the North either.
    assert!(!shared.contains("no match, so"), "{shared}");
}

fn by_home() -> LinkPair {
    LinkPair {
        column: "hhid".into(),
        other: "hhid".into(),
        rule: LinkRule::Equal,
        within: None,
    }
}

/// A link that repeats rows, to a saved view with steps of its own.
#[test]
fn repeated_rows_and_linked_views_are_told() {
    let temp = tempfile::tempdir().unwrap();
    let project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    let monitors = project.path_of(MONITORS).unwrap();
    {
        let (mut document, revision, _workspace) = project::open(&monitors).unwrap();
        let mut history = TableHistory::new(TableLayout::Full);
        history
            .push(keep("round", Condition::Eq(Value::Number(1.0))))
            .unwrap();
        let view = document.add_named_table("Round 1", history).unwrap();
        document.save_view(view, "Round 1", false).unwrap();
        project::save(&monitors, &document, &revision).unwrap();
    }
    let households = project.path_of(HOUSEHOLDS).unwrap();
    let (document, revision, _workspace) = project::open(&households).unwrap();
    let mut history = TableHistory::new(TableLayout::Full);
    history
        .push(TableEdit::ColumnValues {
            edit: ColumnEdit::Link {
                link: Box::new(DatasetLink {
                    dataset: monitors.to_string_lossy().into_owned(),
                    view: Some("Round 1".into()),
                    pairs: vec![by_home()],
                    columns: vec![LinkColumn {
                        column: "pm25".into(),
                        name: "pm25".into(),
                        kind: ColumnKind::Number,
                        summary: None,
                    }],
                    condition: None,
                    several: Several::Repeat,
                    once: false,
                    through: Vec::new(),
                    joined: false,
                }),
            },
        })
        .unwrap();
    let shown = Shown::Table(history.settings().unwrap());
    let repeated = text(&record(document, revision, shown));
    has(
        &repeated,
        &[
            "1. Bring in pm25 from Monitors (Round 1)",
            "Matched where hhid equals hhid; the row is repeated for each of several",
            "With rows repeated (24 → 1,152 rows)",
            "The table has 1,152 rows",
            "Monitors.swb: 2,304 rows from 1 source file, by its view Round 1:",
            "1. Keep rows where round is 1",
            "Source files of Monitors",
        ],
    );

    // Of the rows a filter before it leaves, H25's have no match.
    let (document, revision, _workspace) = project::open(&monitors).unwrap();
    let mut history = TableHistory::new(TableLayout::Full);
    let two = ["H01", "H25"].map(|home| Value::Text(home.into())).to_vec();
    history.push(keep("hhid", Condition::In(two))).unwrap();
    history
        .push(TableEdit::ColumnValues {
            edit: ColumnEdit::Link {
                link: Box::new(DatasetLink {
                    dataset: households.to_string_lossy().into_owned(),
                    view: None,
                    pairs: vec![by_home()],
                    columns: vec![LinkColumn {
                        column: "stove".into(),
                        name: "stove".into(),
                        kind: ColumnKind::Text,
                        summary: None,
                    }],
                    condition: None,
                    several: Several::Stop,
                    once: false,
                    through: Vec::new(),
                    joined: false,
                }),
            },
        })
        .unwrap();
    let shown = Shown::Table(history.settings().unwrap());
    has(
        &text(&record(document, revision, shown)),
        &[
            "1. Keep rows where hhid is H01 or H25 (2,304 → 144 rows)",
            "2. Bring in stove from Households",
            "48 of 144 rows have no match, so are blank",
            "The table has 144 rows",
        ],
    );
}

/// Every kind of plot in the demo, its figures and a coverage.
#[test]
fn every_export_of_the_demo_has_a_record() {
    let temp = tempfile::tempdir().unwrap();
    let (document, revision) = demo::open(temp.path()).unwrap();
    let names: Vec<String> = document.saved_table_names().map(str::to_owned).collect();
    let mut types = std::collections::BTreeSet::new();
    let of = |shown| text(&record(document.clone(), revision.clone(), shown));
    for name in &names {
        let history = document.saved_table(name).unwrap();
        let text = of(plotted(history));
        println!("##### {name}\n{text}");
        types.insert(history.plot_settings().general.plot_type.label());
    }
    assert_eq!(types.len(), 9, "{types:?}");
    for name in [demo::GRID_FIGURE, demo::OVERLAY_FIGURE] {
        let figure = document.saved_figure(name).unwrap().settings();
        let parts = figure.parts.part_count();
        let text = of(Shown::Figure(Box::new(figure)));
        println!("##### {name}\n{text}");
        assert_eq!(text.matches("\nSteps\n").count(), parts);
        assert_eq!(text.matches("\nSource files\n").count(), 1);
    }
    let text = of(Shown::Coverage {
        settings: CoverageSettings {
            two_level: true,
            ..CoverageSettings::default()
        },
        monitors: 1,
        windows: 2,
    });
    has(
        &text,
        &[
            "Readings counted: any reading",
            "1 monitor over 2 windows of 1 day, in UTC",
            "Complete when 75% or more of its windows of 1 hour have 75% or more of the readings \
             expected",
            "Shortest gap: 60 minutes",
        ],
    );
}

#[test]
fn a_record_goes_beside_its_export_and_never_over_another_file() {
    let temp = tempfile::tempdir().unwrap();
    let (document, revision) = two_days(temp.path());
    let history = TableHistory::new(TableLayout::Full);
    let record = record(
        document,
        revision,
        Shown::Table(history.settings().unwrap()),
    );
    let write = |name: &str| {
        let path = record.write(&temp.path().join(name)).unwrap();
        path.file_name().unwrap().to_string_lossy().into_owned()
    };
    assert_eq!(write("pm.png"), "pm-record.txt");
    // Exported again, it is replaced.
    assert_eq!(write("pm.png"), "pm-record.txt");
    // Another export of that name keeps the first one's record.
    assert_eq!(write("pm.csv"), "pm-csv-record.txt");
    assert_eq!(write("pm.csv"), "pm-csv-record.txt");
    // Nor does it replace a file that is not a record.
    let notes = temp.path().join("notes-record.txt");
    std::fs::write(&notes, "My own notes").unwrap();
    assert_eq!(write("notes.png"), "notes-png-record.txt");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "My own notes");
}
