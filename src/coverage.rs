//! Coverage: how completely each monitor recorded a measurement, window by
//! window, against the readings it was expected to have: one per cadence
//! from its first reading to its last, as Aggregate's completeness
//! statistic counts them.
use crate::{
    dataset::{Condition, Value},
    line_plot::PlotSeries,
    model::{Revision, ELAPSED, IDENTIFIER},
    query::{CadenceOrigin, Expectation, ViewIndex},
    table_view::{
        Aggregation, OwnedFilter, Statistic, TableEdit, TableHistory, TableLayout, TimeBasis,
        TimeBin, TimeUnit,
    },
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The most windows a coverage map shows, so it stays legible and quick.
pub const MAX_WINDOWS: usize = 5_000;

/// What a coverage view measures and how it shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoverageSettings {
    /// The value column whose readings count; empty for any reading, a row
    /// logged at all.
    pub measurement: String,
    /// Each window's width: an amount of a unit, a day by default.
    pub window_amount: u32,
    pub window_unit: TimeUnit,
    /// The share of its expected readings a window needs to be complete.
    pub minimum_percent: u8,
    /// Source columns that name each monitor's row, such as a room.
    pub label_by: Vec<String>,
    /// The clock windows follow: each source's own, or UTC.
    pub time_basis: TimeBasis,
    /// Only monitors whose `filter_column` holds one of `filter_values`;
    /// every monitor when either is empty.
    pub filter_column: String,
    pub filter_values: Vec<String>,
    /// The two-level rule: a window's completeness is the share of its
    /// inner windows (an hour by default) that are themselves complete, at
    /// `inner_percent` of their readings, rather than its share of readings.
    pub two_level: bool,
    pub inner_amount: u32,
    pub inner_unit: TimeUnit,
    pub inner_percent: u8,
    /// The shortest time from a reading to the next that counts as a gap.
    pub gap_minutes: u32,
}

impl Default for CoverageSettings {
    fn default() -> Self {
        Self {
            measurement: String::new(),
            window_amount: 1,
            window_unit: TimeUnit::Day,
            minimum_percent: 75,
            label_by: Vec::new(),
            time_basis: TimeBasis::default(),
            filter_column: String::new(),
            filter_values: Vec::new(),
            two_level: false,
            inner_amount: 1,
            inner_unit: TimeUnit::Hour,
            inner_percent: 75,
            gap_minutes: 60,
        }
    }
}

impl CoverageSettings {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.window_amount > 0, "The window must be positive");
        ensure!(
            self.minimum_percent <= 100,
            "The minimum completeness must be between 0 and 100 percent"
        );
        ensure!(self.gap_minutes > 0, "The shortest gap must be positive");
        if self.two_level {
            ensure!(
                self.inner_percent <= 100,
                "The inner windows' minimum must be between 0 and 100 percent"
            );
            let (outer, inner) = (self.window().width_ms(), self.inner().width_ms());
            ensure!(
                inner > 0 && inner < outer && outer % inner == 0,
                "The inner window must divide the window, and be shorter, such as hours in a day"
            );
        }
        Ok(())
    }

    fn inner(&self) -> TimeBin {
        TimeBin {
            field: "timestamp".into(),
            amount: self.inner_amount,
            unit: self.inner_unit,
        }
    }

    /// The column whose readings count: the measurement, or, for any
    /// reading, the elapsed time each row has.
    pub fn counted(&self) -> &str {
        match self.measurement.trim() {
            "" => ELAPSED,
            measurement => measurement,
        }
    }

    fn window(&self) -> TimeBin {
        TimeBin {
            field: "timestamp".into(),
            amount: self.window_amount,
            unit: self.window_unit,
        }
    }
}

/// One monitor's coverage.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorCoverage {
    pub identifier: String,
    /// Its row's name: its label columns' values, else its identifier.
    pub label: String,
    /// Its first and last readings, UTC milliseconds.
    pub first: i64,
    pub last: i64,
    /// Its first and last readings on the map's clock, as shown.
    pub first_shown: String,
    pub last_shown: String,
    /// The measurement's cadence, in milliseconds, and where it comes from.
    pub cadence: Option<(i64, CadenceOrigin)>,
    pub readings: i64,
    pub expected: Option<f64>,
    /// Its readings as a share of those expected, in percent.
    pub percent: Option<f64>,
    /// Each window's completeness, in the coverage's window order; None
    /// outside the monitor's span.
    pub cells: Vec<Option<f64>>,
    /// Each window's readings, alongside the cells.
    pub counts: Vec<i64>,
    /// Each window's expected readings, alongside the cells.
    pub expected_in: Vec<f64>,
    /// Under the two-level rule, each window's complete inner windows and
    /// those within the span; empty otherwise.
    pub inner: Vec<(usize, usize)>,
    /// The longest time from a reading to the next: when it starts and
    /// ends, in UTC milliseconds.
    pub longest_gap: Option<(i64, i64)>,
    /// How many gaps of at least the shortest gap's length it has.
    pub gaps: usize,
    /// Those gaps: the readings either side, in UTC milliseconds.
    pub gap_list: Vec<(i64, i64)>,
}

impl MonitorCoverage {
    /// The windows within its span, and those complete enough.
    pub fn windows(&self, minimum_percent: u8) -> (usize, usize) {
        let spanned = self.cells.iter().flatten().count();
        let complete = self
            .cells
            .iter()
            .flatten()
            .filter(|percent| **percent >= f64::from(minimum_percent))
            .count();
        (spanned, complete)
    }
}

/// Each monitor's coverage, window by window.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub settings: CoverageSettings,
    /// Each window's start on the table's clock, in order.
    pub windows: Vec<i64>,
    /// Each window's name, as the map labels it: in the same order, which
    /// is also their order as text.
    pub window_names: Vec<String>,
    /// The monitors, in their rows' order.
    pub monitors: Vec<MonitorCoverage>,
    /// Every gap of at least the shortest gap's length, by monitor and time.
    pub gaps: Vec<Gap>,
}

/// A time from a reading to the next of at least the shortest gap's length.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    /// The monitor's place in [`Coverage::monitors`].
    pub monitor: usize,
    /// The reading before and the reading after, in UTC milliseconds.
    pub start: i64,
    pub end: i64,
    /// The same on the map's clock, as shown.
    pub start_shown: String,
    pub end_shown: String,
}

impl Coverage {
    /// The map as a heatmap's cells: each window by each monitor's row, its
    /// completeness the one reading.
    pub fn heatmap_series(&self) -> PlotSeries {
        let cells = self
            .monitors
            .iter()
            .flat_map(|monitor| {
                monitor
                    .cells
                    .iter()
                    .zip(&self.window_names)
                    .filter_map(|(cell, window)| {
                        cell.map(|percent| {
                            (
                                (
                                    Value::Text(window.clone()),
                                    Value::Text(monitor.label.clone()),
                                ),
                                vec![percent],
                            )
                        })
                    })
            })
            .collect();
        PlotSeries::cells(cells)
    }
}

impl Coverage {
    /// The summary as CSV: a row per monitor, its times in UTC.
    pub fn summary_csv(&self) -> Result<String> {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record([
            "monitor",
            "identifier",
            "first_reading_utc",
            "last_reading_utc",
            "cadence_s",
            "cadence_from",
            "readings",
            "expected",
            "completeness_percent",
            "windows",
            "complete_windows",
            "longest_gap_s",
            "gaps",
        ])?;
        for monitor in &self.monitors {
            let (windows, complete) = monitor.windows(self.settings.minimum_percent);
            writer.write_record([
                monitor.label.clone(),
                monitor.identifier.clone(),
                utc(monitor.first),
                utc(monitor.last),
                monitor.cadence.map_or(String::new(), |(cadence, _)| {
                    (cadence as f64 / 1000.0).to_string()
                }),
                monitor
                    .cadence
                    .map_or(String::new(), |(_, origin)| origin.label().to_owned()),
                monitor.readings.to_string(),
                monitor
                    .expected
                    .map_or(String::new(), |expected| expected.to_string()),
                monitor
                    .percent
                    .map_or(String::new(), |percent| percent.to_string()),
                windows.to_string(),
                complete.to_string(),
                monitor.longest_gap.map_or(String::new(), |(start, end)| {
                    ((end - start) as f64 / 1000.0).to_string()
                }),
                monitor.gaps.to_string(),
            ])?;
        }
        Ok(String::from_utf8(writer.into_inner()?)?)
    }

    /// Every gap as CSV: the readings either side, in UTC, and its length.
    pub fn gaps_csv(&self) -> Result<String> {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record(["monitor", "identifier", "from_utc", "to_utc", "length_s"])?;
        for gap in &self.gaps {
            let monitor = &self.monitors[gap.monitor];
            writer.write_record([
                monitor.label.clone(),
                monitor.identifier.clone(),
                utc(gap.start),
                utc(gap.end),
                ((gap.end - gap.start) as f64 / 1000.0).to_string(),
            ])?;
        }
        Ok(String::from_utf8(writer.into_inner()?)?)
    }

    /// Every window of every monitor's span as CSV: its readings, those
    /// expected and whether it is complete, its start on the map's clock.
    pub fn windows_csv(&self) -> Result<String> {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record([
            "monitor",
            "identifier",
            "window_start",
            "readings",
            "expected",
            "completeness_percent",
            "complete",
            "complete_inner_windows",
            "inner_windows",
        ])?;
        let minimum = f64::from(self.settings.minimum_percent);
        for monitor in &self.monitors {
            for (index, cell) in monitor.cells.iter().enumerate() {
                let Some(percent) = cell else {
                    continue;
                };
                writer.write_record([
                    monitor.label.clone(),
                    monitor.identifier.clone(),
                    window_name(self.windows[index], TimeUnit::Second),
                    monitor.counts[index].to_string(),
                    monitor.expected_in[index].to_string(),
                    percent.to_string(),
                    (*percent >= minimum).to_string(),
                    monitor
                        .inner
                        .get(index)
                        .map_or(String::new(), |inner| inner.0.to_string()),
                    monitor
                        .inner
                        .get(index)
                        .map_or(String::new(), |inner| inner.1.to_string()),
                ])?;
            }
        }
        Ok(String::from_utf8(writer.into_inner()?)?)
    }
}

fn utc(time: i64) -> String {
    chrono::DateTime::from_timestamp_millis(time).map_or_else(
        || time.to_string(),
        |time| time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
    )
}

/// The table of readings coverage counts: the dataset's measurements, in
/// the chosen clock, of the chosen monitors.
fn readings_table(settings: &CoverageSettings) -> Result<TableHistory> {
    let mut history = TableHistory::new(TableLayout::Full);
    history.push(TableEdit::TimeBasis {
        basis: settings.time_basis,
    })?;
    if !settings.filter_column.trim().is_empty() && !settings.filter_values.is_empty() {
        history.push(TableEdit::AddFilter {
            filter: OwnedFilter {
                field: settings.filter_column.clone(),
                condition: Condition::In(
                    settings
                        .filter_values
                        .iter()
                        .map(|value| Value::Text(value.clone()))
                        .collect(),
                ),
            },
        })?;
    }
    Ok(history)
}

/// Each monitor's group values and its completeness, by an aggregation of
/// the readings by monitor.
fn aggregate(
    workspace: &Path,
    revision: &Revision,
    settings: &CoverageSettings,
) -> Result<Vec<Vec<Value>>> {
    let mut history = readings_table(settings)?;
    let mut group_by = vec![IDENTIFIER.to_owned()];
    group_by.extend(settings.label_by.iter().cloned());
    history.push(TableEdit::Aggregate {
        specification: Aggregation {
            confidence: Aggregation::DEFAULT_CONFIDENCE,
            time_basis: settings.time_basis,
            group_by,
            values: vec![settings.counted().to_owned()],
            statistics: vec![Statistic::Completeness],
            time: None,
            calendar: None,
            completeness: None,
            events: None,
            threshold: None,
            empty_windows: false,
            skip_nonpositive: false,
        },
    })?;
    let index = ViewIndex::new(workspace, revision, &history.settings()?)?;
    index.read(workspace, revision, 0..index.row_count())
}

fn text(value: &Value) -> String {
    match value {
        Value::Text(text) => text.clone(),
        Value::Missing => String::new(),
        other => crate::query::display_view_value(other.clone()),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number),
        Value::Record(number) => Some(*number as f64),
        _ => None,
    }
}

/// A window's name: its start, to the day for days and weeks, else to the
/// minute (or second), in an order that sorts as text as in time.
fn window_name(start: i64, unit: TimeUnit) -> String {
    let format = match unit {
        TimeUnit::Day | TimeUnit::Week => "%Y-%m-%d",
        TimeUnit::Hour | TimeUnit::Minute => "%Y-%m-%d %H:%M",
        TimeUnit::Second => "%Y-%m-%d %H:%M:%S",
    };
    chrono::DateTime::from_timestamp_millis(start)
        .map_or_else(|| start.to_string(), |time| time.format(format).to_string())
}

/// Each monitor's coverage of the measurement: its readings in each window
/// of its span as a share of those expected, with 0% for a window it has no
/// reading in, and over its whole span.
pub fn compute(
    workspace: &Path,
    revision: &Revision,
    settings: &CoverageSettings,
) -> Result<Coverage> {
    settings.validate()?;
    let bin = settings.window();
    let labels = settings.label_by.len();
    let local = revision.has_local_time() && settings.time_basis == TimeBasis::SourceLocal;
    let expectation = Expectation::new(revision, &[settings.counted().to_owned()]);
    // Each monitor's completeness over its span, and which monitors the
    // filter keeps.
    let overall = aggregate(workspace, revision, settings)?;
    let width = bin.width_ms();
    let inner_width = settings.inner().width_ms();
    struct Found {
        identifier: String,
        label: String,
        percent: Option<f64>,
        span: (i64, i64),
        cadence: Option<(i64, CadenceOrigin)>,
    }
    let mut found: Vec<Found> = Vec::new();
    let mut windows = BTreeSet::new();
    for row in &overall {
        let identifier = text(&row[0]);
        if identifier.is_empty() {
            continue;
        }
        let Some(span) = expectation.span(&identifier) else {
            continue;
        };
        let cadence = expectation.cadence(&identifier, 0);
        let label = row[1..=labels]
            .iter()
            .map(text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        // The windows the monitor's span reaches into, on the table's clock.
        let end = span
            .1
            .saturating_add(cadence.map_or(1, |(cadence, _)| cadence));
        let (from, to) = (
            expectation.clock(&identifier, span.0, local),
            expectation.clock(&identifier, end, local),
        );
        let mut start = bin.start(from)?;
        while start < to {
            windows.insert(start);
            ensure!(
                windows.len() <= MAX_WINDOWS,
                "The map would have more than {MAX_WINDOWS} windows: choose a wider window"
            );
            start = start
                .checked_add(width)
                .context("A window is out of range")?;
        }
        found.push(Found {
            label: if label.is_empty() {
                identifier.clone()
            } else {
                label
            },
            identifier,
            percent: number(&row[1 + labels]),
            span,
            cadence,
        });
    }
    // Monitors sharing a name are told apart by their identifiers.
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for monitor in &found {
        *names.entry(monitor.label.clone()).or_default() += 1;
    }
    for monitor in &mut found {
        if names[&monitor.label] > 1 && monitor.label != monitor.identifier {
            let short: String = monitor.identifier.chars().take(8).collect();
            monitor.label = format!("{} ({short})", monitor.label);
        }
    }
    found.sort_by(|a, b| a.label.cmp(&b.label).then(a.identifier.cmp(&b.identifier)));
    let windows: Vec<i64> = windows.into_iter().collect();
    let identifiers: Vec<&str> = found
        .iter()
        .map(|monitor| monitor.identifier.as_str())
        .collect();
    let mut tracks = tracks(workspace, revision, settings, &identifiers)?;
    let monitors: Vec<MonitorCoverage> = found
        .into_iter()
        .map(|monitor| {
            let track = tracks.remove(&monitor.identifier).unwrap_or_default();
            // The readings in a window as a share of those expected.
            let share =
                |readings: i64, expected: f64| (readings as f64 * 100.0 / expected).min(100.0);
            let mut cells = Vec::with_capacity(windows.len());
            let mut counts = Vec::with_capacity(windows.len());
            let mut expected_in = Vec::with_capacity(windows.len());
            let mut inner = Vec::new();
            for &start in &windows {
                let expected = expectation
                    .readings(&monitor.identifier, 0, Some((start, width)), local, None)
                    .unwrap_or(0.0);
                let count = track.windows.get(&start).copied().unwrap_or(0);
                expected_in.push(expected);
                counts.push(count);
                if expected <= 0.0 {
                    cells.push(None);
                    if settings.two_level {
                        inner.push((0, 0));
                    }
                    continue;
                }
                if settings.two_level {
                    // The share of its inner windows within the span that
                    // are complete themselves.
                    let (mut complete, mut spanned) = (0, 0);
                    let mut at = start;
                    while at < start + width {
                        let expected = expectation
                            .readings(&monitor.identifier, 0, Some((at, inner_width)), local, None)
                            .unwrap_or(0.0);
                        if expected > 0.0 {
                            spanned += 1;
                            let readings = track.inner.get(&at).copied().unwrap_or(0);
                            if share(readings, expected) >= f64::from(settings.inner_percent) {
                                complete += 1;
                            }
                        }
                        at += inner_width;
                    }
                    inner.push((complete, spanned));
                    cells.push(Some(if spanned == 0 {
                        0.0
                    } else {
                        complete as f64 * 100.0 / spanned as f64
                    }));
                } else {
                    cells.push(Some(share(count, expected)));
                }
            }
            let gap_list = track.gaps;
            let shown = |time: i64| {
                window_name(
                    expectation.clock(&monitor.identifier, time, local),
                    TimeUnit::Second,
                )
            };
            MonitorCoverage {
                expected: expectation.readings(&monitor.identifier, 0, None, local, None),
                first_shown: shown(monitor.span.0),
                last_shown: shown(monitor.span.1),
                identifier: monitor.identifier,
                label: monitor.label,
                first: monitor.span.0,
                last: monitor.span.1,
                cadence: monitor.cadence,
                readings: track.readings,
                percent: monitor.percent,
                cells,
                counts,
                expected_in,
                inner,
                longest_gap: track.longest,
                gaps: gap_list.len(),
                gap_list,
            }
        })
        .collect();
    let mut gap_rows = Vec::new();
    for (index, monitor) in monitors.iter().enumerate() {
        for &(start, end) in &monitor.gap_list {
            let shown = |time: i64| {
                window_name(
                    expectation.clock(&monitor.identifier, time, local),
                    TimeUnit::Second,
                )
            };
            gap_rows.push(Gap {
                monitor: index,
                start,
                end,
                start_shown: shown(start),
                end_shown: shown(end),
            });
        }
    }
    Ok(Coverage {
        settings: settings.clone(),
        window_names: windows
            .iter()
            .map(|start| window_name(*start, settings.window_unit))
            .collect(),
        windows,
        monitors,
        gaps: gap_rows,
    })
}

/// A monitor's readings so far, those at one time counted once: how many
/// there are, in all and in each window, and its gaps.
#[derive(Default)]
struct Track {
    readings: i64,
    windows: BTreeMap<i64, i64>,
    inner: BTreeMap<i64, i64>,
    last: Option<i64>,
    out_of_order: bool,
    longest: Option<(i64, i64)>,
    gaps: Vec<(i64, i64)>,
}

impl Track {
    /// Add a reading at `time`, shown as `shown` on the map's clock.
    fn read(&mut self, (time, shown): (i64, i64), rule: &Rule) -> Result<()> {
        match self.last.replace(time) {
            Some(last) if time < last => self.out_of_order = true,
            Some(last) if time == last => return Ok(()),
            Some(last) => {
                let length = time - last;
                if self.longest.is_none_or(|(start, end)| length > end - start) {
                    self.longest = Some((last, time));
                }
                if length >= rule.gap {
                    self.gaps.push((last, time));
                }
            }
            None => {}
        }
        self.readings += 1;
        *self.windows.entry(rule.window.start(shown)?).or_default() += 1;
        if let Some(inner) = &rule.inner {
            *self.inner.entry(inner.start(shown)?).or_default() += 1;
        }
        Ok(())
    }
}

/// What a [`Track`] counts in: the windows, the inner ones under the
/// two-level rule, and the shortest gap, in milliseconds.
struct Rule {
    window: TimeBin,
    inner: Option<TimeBin>,
    gap: i64,
}

/// Takes a reading: its monitor, and its time as an instant and as shown.
type Visit<'a> = dyn FnMut(&str, (i64, i64)) -> Result<()> + 'a;

/// Each monitor's readings in each window, its longest time from a reading
/// to the next and its gaps. Readings are read in table order, and a monitor
/// whose readings are not in time order is read again, its times gathered
/// and sorted, so only those monitors' times are held at once.
fn tracks(
    workspace: &Path,
    revision: &Revision,
    settings: &CoverageSettings,
    monitors: &[&str],
) -> Result<BTreeMap<String, Track>> {
    let rule = Rule {
        window: settings.window(),
        inner: settings.two_level.then(|| settings.inner()),
        gap: i64::from(settings.gap_minutes) * 60_000,
    };
    let mut history = readings_table(settings)?;
    let time = if revision.has_local_time() {
        "timestamp_utc"
    } else {
        "timestamp"
    };
    let mut fields = vec![IDENTIFIER, time, settings.counted()];
    if time != "timestamp" {
        fields.push("timestamp");
    }
    history.push(TableEdit::Columns {
        fields: Some(fields.into_iter().map(str::to_owned).collect()),
    })?;
    let index = ViewIndex::new(workspace, revision, &history.settings()?)?;
    let wanted: BTreeSet<&str> = monitors.iter().copied().collect();
    let readings = |visit: &mut Visit<'_>| -> Result<()> {
        const CHUNK: usize = 200_000;
        let total = index.row_count();
        let mut start = 0;
        while start < total {
            crate::records::check_cancelled()?;
            for row in index.read(workspace, revision, start..(start + CHUNK).min(total))? {
                let (Value::Text(id), Value::Timestamp(time)) = (&row[0], &row[1]) else {
                    continue;
                };
                // Its time on the map's clock.
                let shown = match row.get(3) {
                    Some(Value::Timestamp(shown)) => shown,
                    _ => time,
                };
                let counts = match row[2] {
                    Value::Number(number) => number.is_finite(),
                    _ => row[2] != Value::Missing,
                };
                if counts && wanted.contains(id.as_str()) {
                    visit(id, (*time, *shown))?;
                }
            }
            start += CHUNK;
        }
        Ok(())
    };
    let mut tracks: BTreeMap<String, Track> = BTreeMap::new();
    readings(&mut |id, time| {
        if !tracks.contains_key(id) {
            tracks.insert(id.to_owned(), Track::default());
        }
        tracks.get_mut(id).expect("track").read(time, &rule)
    })?;
    let out_of_order: BTreeSet<String> = tracks
        .iter()
        .filter(|(_, track)| track.out_of_order)
        .map(|(id, _)| id.clone())
        .collect();
    if !out_of_order.is_empty() {
        let mut times: BTreeMap<String, Vec<(i64, i64)>> = BTreeMap::new();
        readings(&mut |id, time| {
            if out_of_order.contains(id) {
                times.entry(id.to_owned()).or_default().push(time);
            }
            Ok(())
        })?;
        for (id, mut times) in times {
            times.sort_unstable();
            let mut track = Track::default();
            for time in times {
                track.read(time, &rule)?;
            }
            tracks.insert(id, track);
        }
    }
    Ok(tracks)
}
