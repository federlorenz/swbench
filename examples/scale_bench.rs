//! How long the app's work takes, and how much memory, on datasets of many
//! rows. `examples/scale_bench.py` runs this for each size and operation.
use anyhow::{bail, Context, Result};
use sensor_workbench::{
    coverage::{compute, CoverageSettings},
    dataset::{Condition, Value},
    export_record::{ExportRecord, Shown},
    linked::{DatasetLink, LinkColumn, LinkPair, LinkRule, Several},
    model::{Document, Revision, IDENTIFIER},
    plot_view::{ErrorBars, PlotComponents, PlotEdit, PlotGeneral, PlotType, ScatterFit},
    project,
    query::ViewIndex,
    render::{export, ExportFormat, ViewPlot},
    table_view::{
        Aggregation, ColumnEdit, ColumnKind, CompletenessScreen, OwnedFilter, Sort, Statistic,
        TableEdit, TableHistory, TableLayout, TimeBasis, TimeBin, TimeUnit, WindowOperation,
    },
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime},
};

/// Every operation, in the order they are run.
const OPERATIONS: [&str; 24] = [
    "open",
    "filter",
    "sort",
    "calculate",
    "running-mean",
    "hourly-mean",
    "daily-median",
    "hourly-time-weighted",
    "hourly-complete-days",
    "link",
    "coverage",
    "plot-line",
    "plot-line-one-day",
    "plot-line-hourly",
    "plot-box",
    "plot-violin",
    "plot-histogram",
    "plot-bar",
    "plot-scatter",
    "record-of-line",
    "record-of-hourly",
    "record-of-complete-days",
    "export-csv",
    "export-parquet",
];

const USAGE: &str = "Usage: scale_bench generate FOLDER FILES ROWS_PER_FILE | scale_bench list | \
                     scale_bench run DATASET.swb HOMES.swb OPERATION OUTPUT_FOLDER";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["generate", folder, files, rows] => {
            generate(Path::new(folder), files.parse()?, rows.parse()?)
        }
        ["list"] => {
            println!("{}", OPERATIONS.join("\n"));
            Ok(())
        }
        ["run", dataset, homes, operation, output] => run(
            Path::new(dataset),
            Path::new(homes),
            operation,
            Path::new(output),
        ),
        _ => bail!(USAGE),
    }
}

/// Seeded numbers, so that every run has the same readings.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// One monitor a file, in a folder for its home, reading every 10 seconds;
/// and the homes' own table. Files that are there are kept, so that a larger
/// set can go on from a smaller one.
fn generate(folder: &Path, files: usize, rows: usize) -> Result<()> {
    let field = |name: &str, kind: &str| {
        format!("[[schemas.fields]]\nname = \"{name}\"\nsource = \"{name}\"\nkind = \"{kind}\"\n")
    };
    let head = "tag_levels = [\"home\"]\n[[schemas]]\nid = \"air\"\nversion = 1\ntimestamp = \
                \"timestamp\"\ntime_zone = \"Africa/Kigali\"\nmissing = [\"\"]\n";
    std::fs::create_dir_all(folder)?;
    let numbers = ["pm25", "co", "temperature", "humidity"].map(|name| field(name, "number"));
    std::fs::write(
        folder.join("air.toml"),
        format!("{head}{}{}", numbers.concat(), field("status", "text")),
    )?;
    let head = head.replace("\"home\"", "").replace("\"air\"", "\"homes\"");
    std::fs::write(
        folder.join("homes.toml"),
        format!("{head}{}{}", field("house", "text"), field("stove", "text")),
    )?;
    let start = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")?;
    let mut homes = String::from("timestamp,house,stove\n");
    for file in 0..files {
        let home = format!("home-{file:04}");
        homes += &format!(
            "2026-01-01T00:00:00Z,{home},{}\n",
            ["wood", "charcoal", "LPG"][file % 3]
        );
        let place = folder.join("logs").join(&home);
        let path = place.join("monitor.csv");
        if path.exists() {
            continue;
        }
        std::fs::create_dir_all(&place)?;
        let mut random =
            Random(0x9E37_79B9_7F4A_7C15 ^ (file as u64 + 1).wrapping_mul(0x1234_5677));
        let mut out = std::io::BufWriter::new(std::fs::File::create(&path)?);
        writeln!(out, "timestamp,pm25,co,temperature,humidity,status")?;
        // Smoke that builds up now and then and clears.
        let mut smoke = 0.0;
        for row in 0..rows {
            let time = start + chrono::Duration::seconds((file * 3600 + row * 10) as i64);
            if random.next() < 0.0005 {
                smoke += 400.0 * random.next();
            }
            smoke *= 0.995;
            let pm = 8.0 + smoke + 6.0 * random.next();
            write!(out, "{},", time.format("%Y-%m-%dT%H:%M:%SZ"))?;
            // One reading in 200 is missing.
            match random.next() < 0.005 {
                true => write!(out, ",")?,
                false => write!(out, "{pm:.1},")?,
            }
            writeln!(
                out,
                "{:.2},{:.1},{:.0},{}",
                0.4 + smoke / 40.0 + 0.3 * random.next(),
                21.0 + 4.0 * random.next(),
                55.0 + 20.0 * random.next(),
                if random.next() < 0.02 {
                    "low battery"
                } else {
                    "ok"
                }
            )?;
        }
        out.flush()?;
    }
    std::fs::create_dir_all(folder.join("homes"))?;
    std::fs::write(folder.join("homes/homes.csv"), homes)?;
    Ok(())
}

fn bin(unit: TimeUnit) -> TimeBin {
    TimeBin {
        field: "timestamp".into(),
        amount: 1,
        unit,
    }
}

fn aggregate(by: &str, unit: Option<TimeUnit>, statistics: &[Statistic]) -> Aggregation {
    Aggregation {
        group_by: vec![by.into()],
        values: vec!["air_pm25".into()],
        statistics: statistics.to_vec(),
        time: unit.map(bin),
        calendar: None,
        completeness: None,
        events: None,
        threshold: None,
        empty_windows: false,
        skip_nonpositive: false,
        time_basis: TimeBasis::SourceLocal,
        confidence: 95,
    }
}

fn filter(field: &str, condition: Condition) -> TableEdit {
    TableEdit::AddFilter {
        filter: OwnedFilter {
            field: field.into(),
            condition,
        },
    }
}

fn plot(plot_type: PlotType, x: &str, y: &str) -> TableEdit {
    let fields = |field: &str| match field {
        "" => Vec::new(),
        field => vec![field.to_owned()],
    };
    TableEdit::Plot {
        edit: PlotEdit::General {
            settings: PlotGeneral {
                plot_type,
                x: fields(x),
                y: fields(y),
                ..PlotGeneral::default()
            },
        },
    }
}

fn components(settings: PlotComponents) -> TableEdit {
    TableEdit::Plot {
        edit: PlotEdit::Components {
            settings: Box::new(settings),
        },
    }
}

/// The steps of an operation's view.
fn steps(operation: &str, homes: &Path) -> Result<Vec<TableEdit>> {
    let aggregated = |specification| TableEdit::Aggregate { specification };
    let hourly = |statistics: &[Statistic]| aggregate(IDENTIFIER, Some(TimeUnit::Hour), statistics);
    let complete_days = || {
        let mut specification = hourly(&[Statistic::Mean]);
        specification.completeness = Some(CompletenessScreen {
            interval: bin(TimeUnit::Day),
            minimum_percent: 75,
        });
        aggregated(specification)
    };
    let high = || filter("air_pm25", Condition::Gt(Value::Number(35.0)));
    Ok(match operation {
        "open" | "coverage" | "export-csv" | "export-parquet" => Vec::new(),
        "filter" => vec![high()],
        "sort" => vec![TableEdit::Sort {
            by: Some(Sort {
                field: "air_pm25".into(),
                descending: true,
            }),
        }],
        "calculate" => vec![
            TableEdit::ColumnValues {
                edit: ColumnEdit::Calculate {
                    target: "corrected".into(),
                    expression: "0.52 * col('air_pm25') - 0.086 * col('air_humidity') + 5.75"
                        .into(),
                    kind: ColumnKind::Number,
                },
            },
            filter("corrected", Condition::Gt(Value::Number(15.0))),
        ],
        "running-mean" => vec![TableEdit::ColumnValues {
            edit: ColumnEdit::Window {
                target: "smoothed".into(),
                column: "air_pm25".into(),
                operation: WindowOperation::Mean,
                time: "timestamp".into(),
                span_ms: 3_600_000,
                centred: false,
                readings: 1,
            },
        }],
        "hourly-mean" => vec![aggregated(hourly(&[Statistic::Count, Statistic::Mean]))],
        "daily-median" => vec![aggregated(aggregate(
            IDENTIFIER,
            Some(TimeUnit::Day),
            &[Statistic::Median, Statistic::Q1, Statistic::Q3],
        ))],
        "hourly-time-weighted" => {
            let mut specification = hourly(&[
                Statistic::TwMean,
                Statistic::TimeAbove,
                Statistic::Completeness,
            ]);
            specification.threshold = Some(35.0);
            vec![aggregated(specification)]
        }
        "hourly-complete-days" => vec![complete_days()],
        "link" => vec![
            TableEdit::ColumnValues {
                edit: ColumnEdit::Link {
                    link: Box::new(DatasetLink {
                        dataset: homes.canonicalize()?.to_string_lossy().into_owned(),
                        view: None,
                        pairs: vec![LinkPair {
                            column: "home".into(),
                            other: "homes_house".into(),
                            rule: LinkRule::Equal,
                            within: None,
                        }],
                        columns: vec![LinkColumn {
                            column: "homes_stove".into(),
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
            },
            aggregated(aggregate(
                "stove",
                None,
                &[Statistic::Count, Statistic::Mean],
            )),
        ],
        "plot-line" | "record-of-line" => vec![plot(PlotType::Line, "timestamp", "air_pm25")],
        "plot-line-one-day" => {
            let day = chrono::DateTime::parse_from_rfc3339("2026-01-05T00:00:00Z")?;
            let time =
                |hours: i64| Some(Value::Timestamp(day.timestamp_millis() + hours * 3_600_000));
            vec![
                filter("home", Condition::In(vec![Value::Text("home-0003".into())])),
                filter(
                    "timestamp",
                    Condition::Range {
                        min: time(0),
                        max: time(24),
                        include_missing: false,
                        time_only: false,
                    },
                ),
                plot(PlotType::Line, "timestamp", "air_pm25"),
            ]
        }
        "plot-line-hourly" => vec![
            aggregated(hourly(&[Statistic::Mean])),
            plot(PlotType::Line, "window_start", "air_pm25_mean"),
        ],
        "plot-box" => vec![plot(PlotType::Box, "air_status", "air_pm25")],
        "plot-violin" => vec![
            plot(PlotType::Box, "air_status", "air_pm25"),
            components(PlotComponents {
                violin: true,
                ..PlotComponents::default()
            }),
        ],
        "plot-histogram" => vec![plot(PlotType::Histogram, "", "air_pm25")],
        "plot-bar" => vec![
            plot(PlotType::Bar, "air_status", "air_pm25"),
            components(PlotComponents {
                error_bars: ErrorBars::Ci95,
                ..PlotComponents::default()
            }),
        ],
        "plot-scatter" => vec![
            plot(PlotType::Scatter, "air_co", "air_pm25"),
            components(PlotComponents {
                fit: ScatterFit::Linear,
                ..PlotComponents::default()
            }),
        ],
        "record-of-hourly" => vec![high(), aggregated(hourly(&[Statistic::Mean]))],
        "record-of-complete-days" => vec![high(), complete_days()],
        _ => bail!("{USAGE}\nOperations: {}", OPERATIONS.join(", ")),
    })
}

/// Do one operation as the app does, and print its times and memory.
fn run(dataset: &Path, homes: &Path, operation: &str, output: &Path) -> Result<()> {
    let mut history = TableHistory::new(TableLayout::Full);
    for step in steps(operation, homes)? {
        history.push(step)?;
    }
    let mut report = Report::default();
    let started = Instant::now();
    let (document, revision, _workspace) = project::open(dataset)?;
    report.seconds("open_s", started);
    report.memory("opened_mb");
    let started = Instant::now();
    let settings = history.settings()?;
    match operation {
        "coverage" => {
            let settings = CoverageSettings {
                measurement: "air_pm25".into(),
                ..CoverageSettings::default()
            };
            let coverage = compute(&document.workspace, &revision, &settings)?;
            report.seconds("work_s", started);
            report.add("rows_out", coverage.monitors.len());
        }
        "export-csv" | "export-parquet" => {
            let path = output.join(operation.replace("export-", "table."));
            let index = ViewIndex::new(&document.workspace, &revision, &settings)?;
            match operation {
                "export-csv" => index.export_csv(&document.workspace, &revision, &path)?,
                _ => index.export_parquet(&document.workspace, &revision, &path)?,
            }
            report.seconds("work_s", started);
            report.add("rows_out", index.row_count());
            report.add("file_mb", std::fs::metadata(&path)?.len() / 1_000_000);
            std::fs::remove_file(&path)?;
        }
        _ if operation.starts_with("record-of-") => {
            let shown = match operation {
                "record-of-line" => Shown::Plot(settings, Box::new(history.plot_settings())),
                _ => Shown::Table(settings),
            };
            write_record(document, revision, shown, output)?;
            report.seconds("work_s", started);
        }
        _ if operation.starts_with("plot-") => {
            let plot = ViewPlot::prepare(&document.workspace, &revision, &history)?;
            report.seconds("work_s", started);
            let started = Instant::now();
            let path = output.join(format!("{operation}.png"));
            export(&plot.figure(), ExportFormat::Png, &path)?;
            report.seconds("draw_s", started);
        }
        _ => {
            let index = ViewIndex::new(&document.workspace, &revision, &settings)?;
            report.seconds("work_s", started);
            report.add("rows_out", index.row_count());
            scroll(&index, &document, &revision, &mut report)?;
        }
    }
    report.memory("peak_mb");
    println!("{}", serde_json::Value::Object(report.0));
    Ok(())
}

/// The time to show the first rows, and then 20 places all over the table.
fn scroll(
    index: &ViewIndex,
    document: &Document,
    revision: &Revision,
    report: &mut Report,
) -> Result<()> {
    const ROWS: usize = 256;
    let last = index.row_count().saturating_sub(ROWS);
    let mut times = Vec::new();
    for page in 0..=20 {
        let start = page * 7_368_787 % (last + 1);
        let started = Instant::now();
        let columns = 0..index.fields().len().min(12);
        let end = (start + ROWS).min(index.row_count());
        index.read_columns(&document.workspace, revision, start..end, columns)?;
        times.push(started.elapsed().as_secs_f64());
    }
    report.add("first_page_s", rounded(times.remove(0)));
    times.sort_by(f64::total_cmp);
    report.add("page_s", rounded(times[times.len() / 2]));
    report.add("slowest_page_s", rounded(times[times.len() - 1]));
    Ok(())
}

fn write_record(
    document: Document,
    revision: Revision,
    shown: Shown,
    output: &Path,
) -> Result<PathBuf> {
    let record = ExportRecord {
        dataset: "Air".into(),
        file: Some("air.swb".into()),
        unsaved: false,
        view: None,
        info: String::new(),
        document,
        revision: Arc::new(revision),
        shared: None,
        shown,
    };
    let text = record.text(Path::new("figure.png"), SystemTime::now())?;
    anyhow::ensure!(!text.contains("could not be counted"), "{text}");
    let path = output.join("record.txt");
    std::fs::write(&path, text).context("Could not write the record")?;
    Ok(path)
}

fn rounded(seconds: f64) -> f64 {
    (seconds * 10_000.0).round() / 10_000.0
}

#[derive(Default)]
struct Report(serde_json::Map<String, serde_json::Value>);

impl Report {
    fn add(&mut self, name: &str, value: impl Into<serde_json::Value>) {
        self.0.insert(name.into(), value.into());
    }

    fn seconds(&mut self, name: &str, started: Instant) {
        self.add(name, rounded(started.elapsed().as_secs_f64()));
    }

    /// The most memory the process has held so far, where the system says.
    fn memory(&mut self, name: &str) {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
        let kilobytes =
            line.and_then(|line| line.trim().trim_end_matches(" kB").parse::<u64>().ok());
        if let Some(kilobytes) = kilobytes {
            self.add(name, kilobytes / 1024);
        }
    }
}
