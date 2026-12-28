//! The statistics against values worked out in Python with NumPy, SciPy and
//! pandas, not by the app: see `tests/reference/make.py`. The readings are
//! awkward on purpose: clock changes, gaps, uneven intervals, times written
//! twice and single readings.
use sensor_workbench::{
    coverage::{compute, CoverageSettings},
    dataset::Value,
    ingest,
    model::{Config, Revision, IDENTIFIER},
    plot_view::ErrorBars,
    query::ViewIndex,
    render::plot_marks::{error_bar, BoxStats},
    scatter_fit::{Agreement, ErrorMetrics, LinearFit},
    table_view::{
        Aggregation, Statistic, TableEdit, TableHistory, TableLayout, TimeBasis, TimeBin, TimeUnit,
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference")
}

fn records(file: &str) -> Vec<BTreeMap<String, String>> {
    csv::Reader::from_path(reference().join(file))
        .unwrap()
        .deserialize()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The readings scanned, and each monitor's name by its identifier.
fn scanned(workspace: &Path) -> (Revision, BTreeMap<String, String>) {
    let config = Config::load(&reference().join("schema.toml")).unwrap();
    let revision = ingest::scan(&reference().join("logs"), workspace, &config).unwrap();
    let names = revision
        .sources
        .iter()
        .map(|source| {
            let file = Path::new(&source.path).file_stem().unwrap();
            let name = file.to_str().unwrap().to_owned();
            (source.tags[IDENTIFIER].clone(), name)
        })
        .collect();
    (revision, names)
}

/// Whether two numbers agree to rounding error.
fn same(found: f64, expected: f64) -> bool {
    (found - expected).abs() <= 1e-9 * expected.abs().max(1.0)
}

const STATISTICS: [(Statistic, &str); 17] = [
    (Statistic::Count, "count"),
    (Statistic::Sum, "sum"),
    (Statistic::Mean, "mean"),
    (Statistic::Min, "min"),
    (Statistic::Max, "max"),
    (Statistic::Q1, "q1"),
    (Statistic::Median, "median"),
    (Statistic::Q3, "q3"),
    (Statistic::Std, "std"),
    (Statistic::Se, "se"),
    (Statistic::CiLow, "ci_low"),
    (Statistic::CiHigh, "ci_high"),
    (Statistic::TwMean, "twmean"),
    (Statistic::TimeAbove, "time_above_ms"),
    (Statistic::PctAbove, "pct_above"),
    (Statistic::Completeness, "completeness"),
    // Again last, so that each is also checked beside the others.
    (Statistic::Count, "count"),
];

#[test]
fn aggregated_statistics_match_the_reference() {
    let temp = tempfile::tempdir().unwrap();
    let (revision, names) = scanned(temp.path());
    let mut groups = BTreeMap::<(String, i64), Vec<_>>::new();
    for record in records("table.csv") {
        let key = (record["basis"].clone(), record["minutes"].parse().unwrap());
        groups.entry(key).or_default().push(record);
    }
    assert_eq!(groups.len(), 9);
    let mut checked = 0;
    for ((basis, minutes), expected) in groups {
        let time_basis = match basis.as_str() {
            "utc" => TimeBasis::Utc,
            _ => TimeBasis::SourceLocal,
        };
        // Alone, completeness is counted another way than beside the
        // time-weighted statistics.
        for statistics in [&STATISTICS[..16], &STATISTICS[15..]] {
            let mut history = TableHistory::new(TableLayout::Full);
            history
                .push(TableEdit::TimeBasis { basis: time_basis })
                .unwrap();
            history
                .push(TableEdit::Aggregate {
                    specification: Aggregation {
                        confidence: 95,
                        time_basis,
                        group_by: vec![IDENTIFIER.into()],
                        values: vec!["m_pm".into()],
                        statistics: statistics.iter().map(|(statistic, _)| *statistic).collect(),
                        time: (minutes > 0).then(|| TimeBin {
                            field: "timestamp".into(),
                            amount: minutes as u32,
                            unit: TimeUnit::Minute,
                        }),
                        calendar: None,
                        completeness: None,
                        events: None,
                        threshold: Some(25.0),
                        empty_windows: false,
                        skip_nonpositive: false,
                    },
                })
                .unwrap();
            let index =
                ViewIndex::new(temp.path(), &revision, &history.settings().unwrap()).unwrap();
            let rows = index
                .read(temp.path(), &revision, 0..index.row_count())
                .unwrap();
            // Each monitor's rows, in the order of their windows.
            let keys = 1 + usize::from(minutes > 0);
            let mut found = BTreeMap::<&str, Vec<&Vec<Value>>>::new();
            for row in &rows {
                let Value::Text(id) = &row[0] else {
                    panic!("{row:?}");
                };
                found.entry(&names[id]).or_default().push(row);
            }
            let mut wanted = BTreeMap::<&str, Vec<&BTreeMap<String, String>>>::new();
            for record in &expected {
                wanted.entry(&record["monitor"]).or_default().push(record);
            }
            assert_eq!(
                found.keys().collect::<Vec<_>>(),
                wanted.keys().collect::<Vec<_>>()
            );
            for (monitor, wanted) in wanted {
                let found = &found[monitor];
                assert_eq!(found.len(), wanted.len(), "{monitor}, {basis}, {minutes}");
                for (row, record) in found.iter().zip(wanted) {
                    if minutes > 0 {
                        let start: i64 = record["start"].parse().unwrap();
                        assert_eq!(row[1], Value::Timestamp(start), "{monitor}, {basis}");
                    }
                    for ((_, name), value) in statistics.iter().zip(&row[keys..]) {
                        let value = match value {
                            Value::Number(number) => Some(*number),
                            Value::Record(count) => Some(*count as f64),
                            Value::Duration(millis) => Some(*millis as f64),
                            Value::Missing => None,
                            other => panic!("{other:?}"),
                        };
                        let expected: Option<f64> = record[*name].parse().ok();
                        assert!(
                            match (value, expected) {
                                (Some(value), Some(expected)) => same(value, expected),
                                (None, None) => true,
                                _ => false,
                            },
                            "{name} of {monitor}, {basis}, {minutes} minutes from {}: {value:?} \
                             instead of {expected:?}",
                            record["start"]
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 15_000, "{checked}");
}

#[test]
fn coverages_match_the_reference() {
    let temp = tempfile::tempdir().unwrap();
    let (revision, names) = scanned(temp.path());
    let mut checked = 0;
    for minutes in [60, 480, 1440] {
        let settings = CoverageSettings {
            measurement: "m_pm".into(),
            window_amount: minutes,
            window_unit: TimeUnit::Minute,
            time_basis: TimeBasis::SourceLocal,
            ..CoverageSettings::default()
        };
        let coverage = compute(temp.path(), &revision, &settings).unwrap();
        let mut expected = BTreeMap::new();
        for record in records("coverage.csv") {
            if record["minutes"].parse() == Ok(minutes) {
                let number = |name: &str| record[name].parse::<f64>().unwrap();
                expected.insert(
                    (record["monitor"].clone(), number("start") as i64),
                    [number("readings"), number("expected"), number("percent")],
                );
            }
        }
        for monitor in &coverage.monitors {
            let name = &names[&monitor.identifier];
            for (index, &start) in coverage.windows.iter().enumerate() {
                let wanted = expected.remove(&(name.clone(), start));
                let Some(percent) = monitor.cells[index] else {
                    assert_eq!(wanted, None, "{name} at {start}");
                    continue;
                };
                let found = [
                    monitor.counts[index] as f64,
                    monitor.expected_in[index],
                    percent,
                ];
                let wanted = wanted.unwrap_or_else(|| panic!("{name} at {start}: {found:?}"));
                assert!(
                    found.iter().zip(wanted).all(|(a, b)| same(*a, b)),
                    "{name} at {start}: {found:?} instead of {wanted:?}"
                );
                checked += 1;
            }
            // Its readings are those of its windows.
            assert_eq!(monitor.readings, monitor.counts.iter().sum::<i64>());
        }
        assert!(expected.is_empty(), "{expected:?}");
    }
    assert!(checked > 150, "{checked}");
}

#[test]
fn plot_statistics_match_the_reference() {
    #[derive(serde::Deserialize)]
    struct Plots {
        x: Vec<f64>,
        y: Vec<f64>,
        fits: Fits,
        samples: Vec<Sample>,
    }
    #[derive(serde::Deserialize)]
    struct Fits {
        slope: f64,
        intercept: f64,
        r_squared: f64,
        slope_through_zero: f64,
        r_squared_through_zero: f64,
        bias: f64,
        sd: f64,
        limits: (f64, f64),
        mae: f64,
        rmse: f64,
    }
    #[derive(serde::Deserialize)]
    struct Sample {
        values: Vec<f64>,
        q1: f64,
        median: f64,
        q3: f64,
        low_whisker: f64,
        high_whisker: f64,
        sd: f64,
        se: f64,
        ci95: f64,
    }
    let text = std::fs::read_to_string(reference().join("plots.json")).unwrap();
    let plots: Plots = serde_json::from_str(&text).unwrap();
    let points: Vec<_> = plots.x.iter().copied().zip(plots.y).collect();
    let line = LinearFit::new(&points, false).unwrap();
    let origin = LinearFit::new(&points, true).unwrap();
    let agreement = Agreement::new(&points).unwrap();
    let errors = ErrorMetrics::new(&points).unwrap();
    let fits = &plots.fits;
    for (name, found, expected) in [
        ("slope", line.slope, fits.slope),
        ("intercept", line.intercept, fits.intercept),
        ("r²", line.r_squared, fits.r_squared),
        ("slope through zero", origin.slope, fits.slope_through_zero),
        (
            "r² through zero",
            origin.r_squared,
            fits.r_squared_through_zero,
        ),
        ("bias", agreement.bias, fits.bias),
        ("sd", agreement.sd, fits.sd),
        ("lower limit", agreement.limits().0, fits.limits.0),
        ("upper limit", agreement.limits().1, fits.limits.1),
        ("bias", errors.bias, fits.bias),
        ("mae", errors.mae, fits.mae),
        ("rmse", errors.rmse, fits.rmse),
    ] {
        assert!(same(found, expected), "{name}: {found}, not {expected}");
    }
    for sample in plots.samples {
        let values = &sample.values;
        let shown = BoxStats::new(values).unwrap();
        for (name, found, expected) in [
            ("q1", shown.q1, sample.q1),
            ("median", shown.median, sample.median),
            ("q3", shown.q3, sample.q3),
            ("lower whisker", shown.low_whisker, sample.low_whisker),
            ("upper whisker", shown.high_whisker, sample.high_whisker),
            ("sd", error_bar(values, ErrorBars::Sd).unwrap(), sample.sd),
            ("se", error_bar(values, ErrorBars::Se).unwrap(), sample.se),
            // Student's t, wide enough for a few readings too.
            (
                "95% interval",
                error_bar(values, ErrorBars::Ci95).unwrap(),
                sample.ci95,
            ),
        ] {
            assert!(
                same(found, expected),
                "{name} of {} values: {found}, not {expected}",
                values.len()
            );
        }
    }
}
