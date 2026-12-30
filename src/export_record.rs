//! The record saved beside an exported figure or table: a plain text file
//! saying what it was made from and how, so that it can be explained, and
//! made again, long after. It names the dataset and its source files, the
//! shared filters and steps with the rows each left, and what the plot
//! shows, but holds no readings.
use crate::{
    combined::{part_letter, FigureMode, FigureSettings},
    coverage::CoverageSettings,
    dataset::{Condition, FieldKind, Value},
    linked::{self, DatasetLink, LinkColumn, LinkCounts, LinkPair, LinkSummary, Several},
    model::{Document, Revision, Source},
    plot_view::{
        BarStatistic, ErrorBand, EventSource, HistogramScale, MapMarks, NoEffect, NotePlace,
        PairSummary, PlotAxes, PlotSettings, PlotType, ReferenceAxis, RowShare, ScatterFit,
        ScatterView, ShownStatistic,
    },
    project,
    query::{table_field_kinds, ViewIndex},
    summary::thousands,
    table_view::{
        heading, Aggregation, ColumnEdit, ColumnKind, MatchMode, OwnedFilter, Statistic, TableEdit,
        TableSettings, TimeBasis, TimeBin, TimeUnit, WindowOperation,
    },
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// What an export shows.
#[derive(Clone)]
pub enum Shown {
    /// A view's table, whose columns are listed.
    Table(TableSettings),
    /// A view's plot.
    Plot(TableSettings, Box<PlotSettings>),
    /// Several plots in one figure.
    Figure(Box<FigureSettings>),
    /// A Coverages View's map or one of its tables.
    Coverage {
        settings: CoverageSettings,
        monitors: usize,
        windows: usize,
    },
}

/// Filters shared from linked datasets while it was exported.
#[derive(Clone, Debug, Default)]
pub struct SharedFilters {
    /// Each with the dataset it is on.
    pub filters: Vec<(String, OwnedFilter)>,
    /// What else there is to say of them, such as why they don't apply.
    pub notes: Vec<String>,
}

/// What a record is made from: everything as it was when exported, so that
/// it can be written in the background.
#[derive(Clone)]
pub struct ExportRecord {
    /// The dataset's name, and that of its file if it is saved.
    pub dataset: String,
    pub file: Option<String>,
    /// Whether it had changes not saved in its file.
    pub unsaved: bool,
    pub view: Option<String>,
    /// The view's own info text, if it has one.
    pub info: String,
    pub document: Document,
    pub revision: Arc<Revision>,
    pub shared: Option<SharedFilters>,
    pub shown: Shown,
}

/// The second line of every record starts with this, by which one is told
/// from another file of its name.
const EXPORTED: &str = "Exported ";

impl ExportRecord {
    /// Write the record beside `export`, a file just exported. Returns where.
    pub fn write(&self, export: &Path) -> Result<PathBuf> {
        let path = beside(export);
        let text = self.text(export, std::time::SystemTime::now())?;
        std::fs::write(&path, text)
            .with_context(|| format!("Could not write {}", path.display()))?;
        Ok(path)
    }

    /// The record's text. A count that cannot be worked out is said to be
    /// so, rather than failing the rest.
    pub fn text(&self, export: &Path, at: std::time::SystemTime) -> Result<String> {
        crate::records::check_cancelled()?;
        let app = crate::app();
        let mut out = Lines::default();
        out.add(0, file_name(export));
        out.add(
            0,
            format!(
                "{EXPORTED}{} UTC by {} {}",
                chrono::DateTime::<chrono::Utc>::from(at).format("%Y-%m-%d %H:%M"),
                app.name,
                app.version
            ),
        );
        self.data(&mut out);
        let mut linked = Vec::new();
        match &self.shown {
            Shown::Table(table) => {
                self.table(&mut out, table, &mut linked);
                self.columns(&mut out, table);
            }
            Shown::Plot(table, plot) => {
                self.table(&mut out, table, &mut linked);
                out.section("Plot");
                self.plot(&mut out, 1, table, plot);
            }
            Shown::Figure(figure) => self.figure(&mut out, figure, &mut linked),
            Shown::Coverage {
                settings,
                monitors,
                windows,
            } => self.coverage(&mut out, settings, *monitors, *windows),
        }
        let linked = self.linked(&mut out, linked);
        let title = match linked.is_empty() {
            true => "Source files".to_owned(),
            false => format!("Source files of {}", self.dataset),
        };
        source_files(&mut out, &title, &self.revision);
        for (name, revision) in &linked {
            source_files(&mut out, &format!("Source files of {name}"), revision);
        }
        out.add(0, "");
        out.add(
            0,
            "A file's fingerprint is the start of the BLAKE3 hash of its contents as read.",
        );
        Ok(out.0)
    }

    fn data(&self, out: &mut Lines) {
        out.section("Data");
        let mut dataset = format!("Dataset: {}", self.dataset);
        match &self.file {
            Some(file) => dataset += &format!(" ({file})"),
            None => dataset += " (not saved)",
        }
        if self.unsaved && self.file.is_some() {
            dataset += ", with changes not saved in it";
        }
        out.add(1, dataset);
        if let Some(view) = &self.view {
            out.add(1, format!("View: {view}"));
        }
        let files = files_of(&self.revision).len();
        out.add(
            1,
            format!(
                "{} and {}",
                counted(rows_of(&self.revision), "row"),
                counted(files, "source file")
            ),
        );
        let schemas: BTreeSet<_> = self.revision.sources.iter().map(schema_of).collect();
        if !schemas.is_empty() {
            let schemas: Vec<_> = schemas.into_iter().collect();
            out.add(1, format!("Read with: {}", schemas.join(", ")));
        }
        let skipped: usize = self
            .revision
            .sources
            .iter()
            .filter_map(|source| Some(source.skipped_times.as_ref()?.rows))
            .sum();
        if skipped > 0 {
            out.add(
                1,
                format!(
                    "{} left out when read, at local times the clock skipped",
                    counted(skipped, "reading")
                ),
            );
        }
        match self.revision.issues.len() {
            0 => {}
            issues => out.add(
                1,
                format!(
                    "Needs attention, under Sources, lists {}, such as files or rows left out",
                    counted(issues, "thing")
                ),
            ),
        }
        let calculated: BTreeMap<_, _> = self
            .revision
            .sources
            .iter()
            .flat_map(|source| &source.schema.calculated_columns)
            .map(|column| ((&column.name, &column.expression), ()))
            .collect();
        if !calculated.is_empty() {
            out.add(1, "Columns its schemas calculate:");
            for (name, expression) in calculated.into_keys() {
                out.add(2, format!("{name} = {}", one_line(expression)));
            }
        }
        out.info("The dataset's info text", self.document.info());
        out.info("The view's info text", &self.info);
        if let Some(shared) = &self.shared {
            out.section("Filters shared from the project's datasets");
            if matches!(self.shown, Shown::Coverage { .. }) {
                out.add(1, "Not applied: a Coverages View takes all rows.");
                return;
            }
            for (dataset, filter) in &shared.filters {
                out.add(1, format!("{dataset}: {}", filter.in_full()));
            }
            for note in &shared.notes {
                out.add(1, note);
            }
        }
    }

    /// The steps that make a table, with the rows each leaves.
    fn table<'a>(
        &self,
        out: &mut Lines,
        table: &'a TableSettings,
        linked: &mut Vec<&'a DatasetLink>,
    ) {
        out.section("Steps");
        let mut steps = Steps {
            record: Some(self),
            revision: &self.revision,
            number: 0,
            indent: 1,
            linked,
        };
        let rows = steps.settings(out, table);
        if steps.number == 0 {
            out.add(1, "None: the dataset's own table");
        }
        if let Some(sort) = &table.sort {
            let order = if sort.descending { "falling" } else { "rising" };
            out.add(1, format!("Sorted by {}, {order}", sort.field));
        }
        out.add(
            1,
            format!("Times are in {}", clock(table.time_basis, &self.revision)),
        );
        out.add(
            1,
            match rows {
                Some(rows) => format!("The table has {}", counted(rows, "row")),
                None => "Its rows could not be counted".to_owned(),
            },
        );
    }

    fn columns(&self, out: &mut Lines, table: &TableSettings) {
        let fields = crate::query::view_columns(&self.revision, table).selected;
        out.section("Columns");
        for field in fields {
            out.add(1, field);
        }
    }

    fn count(&self, settings: &TableSettings) -> Option<usize> {
        let index = ViewIndex::new(&self.document.workspace, &self.revision, settings).ok()?;
        Some(index.row_count())
    }

    /// How the links since a table's last aggregation matched.
    fn link_counts(&self, settings: &TableSettings) -> Vec<LinkCounts> {
        ViewIndex::new(&self.document.workspace, &self.revision, settings)
            .map(|index| index.links().to_vec())
            .unwrap_or_default()
    }

    /// For each value column of an aggregation, the values that its minimum
    /// completeness leaves, of all there are.
    fn screened(
        &self,
        input: &TableSettings,
        aggregation: &Aggregation,
    ) -> Result<Vec<(usize, usize)>> {
        let count = |screened: bool| -> Result<Vec<usize>> {
            let mut only = aggregation.clone();
            only.statistics = vec![Statistic::Count];
            only.empty_windows = false;
            if !screened {
                only.completeness = None;
            }
            let settings = input.after(&TableEdit::Aggregate {
                specification: only,
            })?;
            let index = ViewIndex::new(&self.document.workspace, &self.revision, &settings)?;
            // The counts are the last columns, in the order of the values.
            let first = index.fields().len() - aggregation.values.len();
            let mut totals = vec![0; aggregation.values.len()];
            self.each_row(&index, |row| {
                for (total, value) in totals.iter_mut().zip(&row[first..]) {
                    if let Value::Record(count) = value {
                        *total += *count as usize;
                    }
                }
            })?;
            Ok(totals)
        };
        Ok(count(true)?.into_iter().zip(count(false)?).collect())
    }

    fn each_row(&self, index: &ViewIndex, mut visit: impl FnMut(&[Value])) -> Result<()> {
        const ROWS: usize = 50_000;
        let mut start = 0;
        while start < index.row_count() {
            crate::records::check_cancelled()?;
            let end = (start + ROWS).min(index.row_count());
            for row in index.read(&self.document.workspace, &self.revision, start..end)? {
                visit(&row);
            }
            start = end;
        }
        Ok(())
    }

    /// How many of a table's rows are blank in each of `fields`, and at or
    /// below zero in those of them in `logged`.
    fn not_drawn(
        &self,
        table: &TableSettings,
        fields: &[&String],
        logged: &[&String],
    ) -> Result<Vec<[usize; 2]>> {
        let mut table = table.clone();
        table.sort = None;
        if !table.is_aggregated() && table.column_edits.is_empty() {
            // Filters read whole columns, which is quicker.
            let kinds = |field: &String| {
                table_field_kinds(&self.revision, &table, std::slice::from_ref(field))
            };
            return fields
                .iter()
                .map(|field| {
                    let count = |condition| -> Result<usize> {
                        let settings = table.after(&TableEdit::AddFilter {
                            filter: OwnedFilter {
                                field: (*field).clone(),
                                condition,
                            },
                        })?;
                        self.count(&settings).context("Not counted")
                    };
                    let number = kinds(field)?.first() == Some(&FieldKind::Number);
                    Ok([
                        count(Condition::IsMissing)?,
                        match number && logged.contains(field) {
                            true => count(Condition::Le(Value::Number(0.0)))?,
                            false => 0,
                        },
                    ])
                })
                .collect();
        }
        table.fields = Some(fields.iter().map(|field| (*field).clone()).collect());
        let index = ViewIndex::new(&self.document.workspace, &self.revision, &table)?;
        let mut counts = vec![[0, 0]; fields.len()];
        self.each_row(&index, |row| {
            for ((count, field), value) in counts.iter_mut().zip(fields).zip(row) {
                match value {
                    Value::Missing => count[0] += 1,
                    Value::Number(number) if *number <= 0.0 && logged.contains(field) => {
                        count[1] += 1;
                    }
                    _ => {}
                }
            }
        })?;
        Ok(counts)
    }

    fn plot(&self, out: &mut Lines, indent: usize, table: &TableSettings, plot: &PlotSettings) {
        let general = &plot.general;
        let agreement = plot.components.scatter_view == ScatterView::Agreement
            && general.plot_type == PlotType::Scatter;
        let time_x = general.x.first().is_some_and(|x| {
            let kinds = table_field_kinds(&self.revision, table, std::slice::from_ref(x));
            kinds.is_ok_and(|kinds| kinds == [FieldKind::Timestamp])
        });
        let [log_x, log_y] = [
            plot.axes.x_log && PlotAxes::x_log_applies(general.plot_type, time_x) && !agreement,
            plot.axes.y_log && PlotAxes::y_log_applies(general.plot_type) && !agreement,
        ];
        for line in plot_lines(plot, [log_x, log_y]) {
            out.add(indent, line);
        }
        let mut fields: Vec<&String> = Vec::new();
        // Rows counted by group have blank groups left out, and with blanks
        // shown only those of the column that counts once.
        let counts = general.counts_rows();
        let timeline = general.plot_type == PlotType::Timeline;
        let groups = plot.groups.iter().filter(|_| counts && !general.no_answer);
        for field in general
            .x
            .iter()
            // A timeline names a row of blanks "Missing", and has no values.
            .chain(general.rows.iter().filter(|_| !timeline))
            .chain(general.y.iter().filter(|_| !timeline))
            .chain(general.state.iter().filter(|_| timeline))
            .chain(general.unit())
            .chain(general.interval())
            .filter(|field| !(counts && general.no_answer) || general.unit() == Some(*field))
            .chain(groups)
        {
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
        // Boxes, bars and the like are worked out first, and only then put
        // on the log scale.
        let logged: Vec<&String> = match general.plot_type {
            PlotType::Histogram if log_x => general.y.iter().collect(),
            PlotType::Line | PlotType::Scatter => {
                let x = general.x.iter().filter(|_| log_x);
                x.chain(general.y.iter().filter(|_| log_y)).collect()
            }
            PlotType::Estimates if log_y => general.y.iter().collect(),
            _ => Vec::new(),
        };
        match self.not_drawn(table, &fields, &logged) {
            Ok(counts) => {
                let of = |which: usize| -> Vec<String> {
                    fields
                        .iter()
                        .zip(&counts)
                        .filter(|(_, count)| count[which] > 0)
                        .map(|(field, count)| {
                            format!("{} in {}", counted(count[which], "row"), heading(field))
                        })
                        .collect()
                };
                for (which, why) in ["Blank", "At or below zero on a log axis"]
                    .into_iter()
                    .enumerate()
                {
                    let rows = of(which);
                    if !rows.is_empty() {
                        out.add(indent, format!("{why}, so not drawn: {}", rows.join(", ")));
                    }
                }
            }
            Err(_) => out.add(indent, "The rows not drawn could not be counted"),
        }
    }

    fn figure<'a>(
        &self,
        out: &mut Lines,
        figure: &'a FigureSettings,
        linked: &mut Vec<&'a DatasetLink>,
    ) {
        out.section("Figure");
        out.add(
            1,
            match figure.options.mode {
                FigureMode::Grid => {
                    format!("{} in a grid", counted(figure.parts.part_count(), "plot"))
                }
                FigureMode::Overlay => format!(
                    "{} on one set of axes",
                    counted(figure.parts.part_count(), "plot")
                ),
            },
        );
        for (index, part) in figure.parts.parts().enumerate() {
            out.section(&format!("({}) {}", part_letter(index), part.title));
            out.add(1, format!("Copied from the view {}", part.source));
            let made = part.history().and_then(|history| {
                let info = history.info().to_owned();
                Ok((history.settings()?, history.plot_settings(), info))
            });
            let Ok((table, plot, info)) = made else {
                out.add(1, "Its steps could not be read");
                continue;
            };
            out.info("Its info text", &info);
            linked.extend(part.steps.iter().filter_map(TableEdit::link));
            self.table(out, &table, &mut Vec::new());
            out.section("Plot");
            self.plot(out, 1, &table, &plot);
        }
    }

    fn coverage(
        &self,
        out: &mut Lines,
        settings: &CoverageSettings,
        monitors: usize,
        windows: usize,
    ) {
        out.section("Coverage");
        let measurement = match settings.measurement.trim() {
            "" => "any reading",
            measurement => measurement,
        };
        out.add(1, format!("Readings counted: {measurement}"));
        out.add(
            1,
            format!(
                "{} over {} of {}, in {}",
                counted(monitors, "monitor"),
                counted(windows, "window"),
                bin_width(settings.window_amount, settings.window_unit),
                clock(settings.time_basis, &self.revision)
            ),
        );
        out.add(
            1,
            match settings.two_level {
                false => format!(
                    "Complete with {}% or more of the readings expected",
                    settings.minimum_percent
                ),
                true => format!(
                    "Complete when {}% or more of its windows of {} have {}% or more of the \
                     readings expected",
                    settings.minimum_percent,
                    bin_width(settings.inner_amount, settings.inner_unit),
                    settings.inner_percent
                ),
            },
        );
        out.add(
            1,
            format!(
                "Shortest gap: {}",
                counted(settings.gap_minutes as usize, "minute")
            ),
        );
        if !settings.label_by.is_empty() {
            out.add(1, format!("Rows named by {}", settings.label_by.join(", ")));
        }
        if !settings.filter_column.is_empty() && !settings.filter_values.is_empty() {
            out.add(
                1,
                format!(
                    "Only monitors whose {} is {}",
                    settings.filter_column,
                    settings.filter_values.join(" or ")
                ),
            );
        }
    }

    /// The linked datasets, with the steps of their views that are linked,
    /// and those of views they link to in turn. Returns their contents.
    fn linked(&self, out: &mut Lines, links: Vec<&DatasetLink>) -> Vec<(String, Revision)> {
        let mut found = BTreeMap::<PathBuf, (String, Revision)>::new();
        let mut told = BTreeSet::new();
        let mut waiting: Vec<(PathBuf, DatasetLink)> = links
            .into_iter()
            .map(|link| (self.document.workspace.clone(), link.clone()))
            .collect();
        waiting.reverse();
        let mut workspaces = Vec::new();
        let mut title = Some("Linked datasets");
        while let Some((workspace, link)) = waiting.pop() {
            // The last hop is to the dataset itself.
            let between = &link.through[..link.through.len().saturating_sub(1)];
            let between = between.iter().map(|hop| (&hop.dataset, None));
            for (dataset, view) in between.chain([(&link.dataset, link.view.as_ref())]) {
                let path = linked::resolve(&workspace, dataset);
                let key = path.as_ref().map_or_else(|_| dataset.into(), Clone::clone);
                if !told.insert((key.clone(), view.cloned())) {
                    continue;
                }
                if let Some(title) = title.take() {
                    out.section(title);
                }
                let file = file_name(Path::new(dataset));
                let opened = path.and_then(|path| project::open(&path));
                let Ok((document, revision, opened)) = opened else {
                    out.add(1, format!("{file}: could not be read again"));
                    continue;
                };
                let name = Path::new(dataset)
                    .file_stem()
                    .map_or(file.clone(), |name| name.to_string_lossy().into_owned());
                let described = format!(
                    "{file}: {} from {}",
                    counted(rows_of(&revision), "row"),
                    counted(files_of(&revision).len(), "source file")
                );
                let settings = view.map(|view| {
                    let history = document.table_view_named(view)?;
                    history.settings().ok()
                });
                match (view, settings) {
                    (Some(view), Some(Some(settings))) => {
                        out.add(1, format!("{described}, by its view {view}:"));
                        let mut inner = Vec::new();
                        let mut steps = Steps {
                            record: None,
                            revision: &revision,
                            number: 0,
                            indent: 2,
                            linked: &mut inner,
                        };
                        steps.settings(out, &settings);
                        if steps.number == 0 {
                            out.add(2, "No steps");
                        }
                        waiting.extend(
                            inner
                                .into_iter()
                                .rev()
                                .map(|link| (document.workspace.clone(), link.clone())),
                        );
                        // Its own links are found from its folder.
                        workspaces.push(opened);
                    }
                    (Some(view), _) => {
                        out.add(1, format!("{described}, by its view {view}"));
                    }
                    (None, _) => out.add(1, described),
                }
                found.entry(key).or_insert((name, revision));
            }
        }
        found.into_values().collect()
    }
}

/// Steps being described, in the order they apply.
struct Steps<'r, 'a> {
    /// Counts rows, if they are the exported dataset's.
    record: Option<&'r ExportRecord>,
    /// The dataset they are of.
    revision: &'r Revision,
    number: usize,
    indent: usize,
    linked: &'r mut Vec<&'a DatasetLink>,
}

impl<'a> Steps<'_, 'a> {
    /// Describe what makes a table. Returns how many rows it has.
    fn settings(&mut self, out: &mut Lines, table: &'a TableSettings) -> Option<usize> {
        let mut base = TableSettings {
            sort: None,
            fields: None,
            column_edits: Vec::new(),
            filters: Vec::new(),
            filter_stages: Vec::new(),
            ..table.clone()
        };
        let mut rows = match &table.aggregate {
            Some(stage) => {
                let before = self.settings(out, &stage.input);
                let after = self.count(&base);
                self.aggregation(out, &stage.input, &stage.specification, before, after);
                after
            }
            None => {
                let all = self.record.map(|record| rows_of(&record.revision));
                match self.record {
                    Some(record) if !table.kept.is_all() => {
                        let kept = record.count(&base);
                        self.add(out, format!("Shared filters{}", change(all, kept)));
                        kept
                    }
                    _ => all,
                }
            }
        };
        let has_links = table
            .column_edits
            .iter()
            .any(|edit| matches!(edit, ColumnEdit::Link { .. }));
        let mut links = match self.record {
            Some(record) if has_links => record.link_counts(&TableSettings {
                sort: None,
                fields: None,
                ..table.clone()
            }),
            _ => Vec::new(),
        }
        .into_iter();
        for stage in 0..=table.column_edits.len() {
            for (index, filter) in table.filters.iter().enumerate() {
                if table.filter_stage(index) != stage {
                    continue;
                }
                base.filters.push(filter.clone());
                base.filter_stages.push(stage);
                let left = self.count(&base);
                self.add(
                    out,
                    format!("Keep rows where {}{}", filter.in_full(), change(rows, left)),
                );
                rows = left;
            }
            let Some(edit) = table.column_edits.get(stage) else {
                break;
            };
            base.column_edits.push(edit.clone());
            self.add(out, column_edit(edit));
            if let ColumnEdit::Link { link } = edit {
                self.linked.push(link);
                let kind = |column: &String| {
                    let kinds =
                        table_field_kinds(self.revision, &base, std::slice::from_ref(column));
                    kinds.ok()?.first().copied()
                };
                for line in link_lines(link, kind) {
                    out.add(self.indent + 1, line);
                }
                // Links are worked out for the whole dataset, so these count
                // rows that filters had already left out, if any had.
                let counts = links.next().filter(|counts| Some(counts.rows) == rows);
                let unmatched = match &counts {
                    Some(counts) => Some(counts.unmatched),
                    None => self.unmatched(&base, link),
                };
                if let (Some(unmatched @ 1..), Some(rows)) = (unmatched, rows) {
                    out.add(
                        self.indent + 1,
                        format!(
                            "{} of {} have no match, so are blank",
                            thousands(unmatched),
                            counted(rows, "row")
                        ),
                    );
                }
                if link.several == Several::Repeat {
                    let made = match &counts {
                        Some(counts) => Some(counts.made),
                        None => self.count(&base),
                    };
                    if rows != made {
                        let text = format!("With rows repeated{}", change(rows, made));
                        out.add(self.indent + 1, text);
                    }
                    rows = made;
                }
            }
        }
        rows
    }

    fn count(&self, settings: &TableSettings) -> Option<usize> {
        self.record?.count(settings)
    }

    /// The rows that a table's last step, `link`, finds no match for: those
    /// for which it counts none, by a column that it matches by.
    fn unmatched(&self, table: &TableSettings, link: &DatasetLink) -> Option<usize> {
        const MATCHES: &str = "matches counted for the record";
        let pairs = link.through.last().map_or(&link.pairs, |hop| &hop.pairs);
        let counting = DatasetLink {
            columns: vec![LinkColumn {
                column: pairs.first()?.other.clone(),
                name: MATCHES.to_owned(),
                kind: ColumnKind::Number,
                summary: Some(LinkSummary::Count),
            }],
            several: Several::Summarise,
            joined: false,
            ..link.clone()
        };
        let mut table = table.clone();
        *table.column_edits.last_mut()? = ColumnEdit::Link {
            link: Box::new(counting),
        };
        let none = TableEdit::AddFilter {
            filter: OwnedFilter {
                field: MATCHES.to_owned(),
                condition: Condition::Range {
                    min: None,
                    max: Some(Value::Number(0.0)),
                    include_missing: true,
                    time_only: false,
                },
            },
        };
        self.count(&table.after(&none).ok()?)
    }

    fn add(&mut self, out: &mut Lines, text: String) {
        self.number += 1;
        out.add(self.indent, format!("{}. {text}", self.number));
    }

    fn aggregation(
        &mut self,
        out: &mut Lines,
        input: &TableSettings,
        aggregation: &Aggregation,
        before: Option<usize>,
        after: Option<usize>,
    ) {
        let mut by: Vec<String> = aggregation.group_by.clone();
        if let Some(bin) = &aggregation.time {
            by.push(format!("{} of {}", windows(bin), heading(&bin.field)));
        }
        if let Some(calendar) = &aggregation.calendar {
            for part in &calendar.components {
                by.push(format!(
                    "{} of {}",
                    part.label()
                        .to_lowercase()
                        .replace("(mon = 0)", "(Monday is 0)"),
                    heading(&calendar.field)
                ));
            }
        }
        let mut text = match (&aggregation.events, by.is_empty()) {
            (Some(_), true) => "Aggregate to one row for each event".to_owned(),
            (Some(_), false) => format!(
                "Aggregate to one row for each event of each {}",
                by.join(", ")
            ),
            (None, true) => "Aggregate to one row".to_owned(),
            (None, false) => format!("Aggregate by {}", by.join(", ")),
        };
        if aggregation.time.is_some() || aggregation.calendar.is_some() {
            text += &format!(", in {}", clock(aggregation.time_basis, self.revision));
        }
        self.add(out, text + &change(before, after));
        let indent = self.indent + 1;
        if let Some(events) = &aggregation.events {
            out.add(
                indent,
                format!(
                    "An event starts where {} rises above {} after {} at or below it{}",
                    events.column,
                    events.level,
                    counted(events.gap_minutes as usize, "minute"),
                    match events.minimum_minutes {
                        0 => String::new(),
                        least => format!(
                            "; those shorter than {} are left out",
                            counted(least as usize, "minute")
                        ),
                    }
                ),
            );
        }
        let statistics: Vec<_> = aggregation
            .statistics
            .iter()
            .map(|statistic| match statistic {
                statistic if statistic.is_interval() => {
                    format!("{} ({}%)", statistic.name(), aggregation.confidence)
                }
                _ => statistic.name().into_owned(),
            })
            .collect();
        out.add(
            indent,
            format!(
                "{} of {}",
                statistics.join(", "),
                aggregation.values.join(", ")
            ),
        );
        if let Some(threshold) = aggregation.threshold {
            out.add(indent, format!("Threshold: {threshold}"));
        }
        if aggregation.statistics.iter().any(|of| of.is_geometric()) {
            out.add(
                indent,
                match aggregation.skip_nonpositive {
                    true => {
                        "Readings at or below zero are left out of the geometric mean, its \
                         spread and its interval"
                    }
                    false => "The geometric mean is blank where a reading is at or below zero",
                },
            );
        }
        if aggregation.empty_windows {
            out.add(indent, "Windows without readings are included");
        }
        if let Some(screen) = &aggregation.completeness {
            out.add(
                indent,
                format!(
                    "Minimum completeness: {}% of the readings expected in {}",
                    screen.minimum_percent,
                    windows(&screen.interval)
                ),
            );
            let Some(record) = self.record else {
                return;
            };
            match record.screened(input, aggregation) {
                Ok(counts) => {
                    for (value, (kept, all)) in aggregation.values.iter().zip(counts) {
                        out.add(
                            indent + 1,
                            format!(
                                "{value}: {} of {} left out",
                                thousands(all.saturating_sub(kept)),
                                counted(all, "value")
                            ),
                        );
                    }
                }
                Err(_) => out.add(indent + 1, "What it left out could not be counted"),
            }
        }
    }
}

/// Text built line by line.
#[derive(Default)]
struct Lines(String);

impl Lines {
    fn add(&mut self, indent: usize, text: impl AsRef<str>) {
        let text = text.as_ref();
        if !text.is_empty() {
            self.0.push_str(&"  ".repeat(indent));
            self.0.push_str(text);
        }
        self.0.push('\n');
    }

    fn info(&mut self, title: &str, text: &str) {
        let mut lines = text.trim().lines().peekable();
        if lines.peek().is_some() {
            self.add(1, format!("{title}:"));
        }
        for line in lines {
            self.add(2, line.trim_end());
        }
    }

    fn section(&mut self, title: &str) {
        self.add(0, "");
        self.add(0, title);
    }
}

/// Where the record of `export` goes: `figure-record.txt` for `figure.png`,
/// unless that is the record of another export, such as `figure.csv`, or
/// another file.
fn beside(export: &Path) -> PathBuf {
    let stem = export.file_stem().unwrap_or_default().to_string_lossy();
    let extension = export.extension().unwrap_or_default().to_string_lossy();
    let own = file_name(export);
    let free = |path: &Path| match std::fs::read_to_string(path) {
        Ok(text) => {
            let mut lines = text.lines();
            lines.next() == Some(&own)
                && lines.next().is_some_and(|line| line.starts_with(EXPORTED))
        }
        // One that cannot be read, or is not text, is not a record.
        Err(_) => !path.exists(),
    };
    let numbered = (2..).map(|number| format!("{stem}-{extension}-record-{number}.txt"));
    [
        format!("{stem}-record.txt"),
        format!("{stem}-{extension}-record.txt"),
    ]
    .into_iter()
    .chain(numbered)
    .map(|name| export.with_file_name(name))
    .find(|path| free(path))
    .expect("some number is free")
}

fn file_name(path: &Path) -> String {
    // A path may be written as another system writes it.
    let text = path.to_string_lossy();
    text.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `1 row`, `12,345 rows`.
fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        count => format!("{} {what}s", thousands(count)),
    }
}

/// ` (1,204 → 1,150 rows)`, or nothing if neither is known.
fn change(before: Option<usize>, after: Option<usize>) -> String {
    match (before, after) {
        (Some(before), Some(after)) => {
            format!(" ({} → {})", thousands(before), counted(after, "row"))
        }
        (None, Some(after)) => format!(" ({})", counted(after, "row")),
        _ => String::new(),
    }
}

/// The clock of `revision`'s times: UTC, or where each source was.
fn clock(basis: TimeBasis, revision: &Revision) -> String {
    let zones: BTreeSet<_> = revision
        .sources
        .iter()
        .map(Source::time_zone_label)
        .collect();
    if basis == TimeBasis::Utc || zones.iter().all(|zone| zone == "UTC") {
        return "UTC".into();
    }
    let zones: Vec<_> = zones.into_iter().collect();
    format!("each source's local time ({})", zones.join(", "))
}

/// `1 hour`, `15 minutes`.
fn bin_width(amount: u32, unit: TimeUnit) -> String {
    let units = unit.label().to_lowercase();
    counted(amount as usize, units.trim_end_matches('s'))
}

fn windows(bin: &TimeBin) -> String {
    format!("windows of {}", bin_width(bin.amount, bin.unit))
}

/// A length of time, as `90 minutes` or `1.5 hours`.
fn span(millis: i64) -> String {
    let (unit, name) = [
        (86_400_000, "day"),
        (3_600_000, "hour"),
        (60_000, "minute"),
        (1_000, "second"),
    ]
    .into_iter()
    .find(|(unit, _)| millis % unit == 0 && millis != 0)
    .unwrap_or((1, "millisecond"));
    counted(usize::try_from(millis / unit).unwrap_or(0), name)
}

fn rows_of(revision: &Revision) -> usize {
    let shards = revision.sources.iter().flat_map(|source| &source.shards);
    shards.map(|shard| shard.rows).sum()
}

fn schema_of(source: &Source) -> String {
    format!("{} v{}", source.schema.id, source.schema.version)
}

/// Each file read, with its fingerprint: a folder read as one source has
/// that of all its files.
fn files_of(revision: &Revision) -> BTreeSet<(String, String)> {
    revision
        .sources
        .iter()
        .map(|source| {
            let path = Path::new(&source.path);
            // Only as the dataset lists it: never a whole path of this
            // computer.
            let mut name = match path.is_absolute() {
                true => file_name(path),
                false => source.path.clone(),
            };
            if let Some(sheet) = &source.sheet {
                name += &format!(" [{sheet}]");
            }
            let members: BTreeSet<_> = source
                .shards
                .iter()
                .filter_map(|shard| Some(&shard.origin.as_ref()?.key))
                .collect();
            if !members.is_empty() {
                name += &format!(" (a folder of {})", counted(members.len(), "file"));
            }
            let fingerprint = source.content_hash.as_deref().unwrap_or_default();
            (name, fingerprint.chars().take(16).collect())
        })
        .collect()
}

fn source_files(out: &mut Lines, title: &str, revision: &Revision) {
    out.section(title);
    let files = files_of(revision);
    let width = files.iter().map(|(name, _)| name.chars().count()).max();
    // A long name does not push every fingerprint off the page.
    let width = width.unwrap_or(0).min(60);
    for (name, fingerprint) in files {
        let fingerprint = match fingerprint.as_str() {
            "" => "no fingerprint kept",
            fingerprint => fingerprint,
        };
        out.add(1, format!("{name:<width$}  {fingerprint}"));
    }
}

fn kind(kind: ColumnKind) -> &'static str {
    match kind {
        ColumnKind::Text => "text",
        ColumnKind::Number => "number",
        ColumnKind::Boolean => "true/false",
        ColumnKind::Duration => "duration",
        ColumnKind::Datetime => "datetime",
    }
}

fn value(value: &Value) -> String {
    match value {
        Value::Missing => "blank".into(),
        value => crate::query::display_view_value(value.clone()),
    }
}

fn column_edit(edit: &ColumnEdit) -> String {
    match edit {
        ColumnEdit::Add { name, kind: of } => format!("New blank column {name} ({})", kind(*of)),
        ColumnEdit::Map {
            target,
            rules,
            when_true,
            otherwise,
        } => {
            let mut text = format!("Set {target} to {} where ", value(when_true));
            for (index, rule) in rules.iter().enumerate() {
                if index > 0 {
                    text += if rule.or { " or " } else { " and " };
                }
                let filter = OwnedFilter {
                    field: rule.field.clone(),
                    condition: rule.condition.clone(),
                };
                text += &filter.in_full();
            }
            if let Some(otherwise) = otherwise {
                text += &format!(", and to {} elsewhere", value(otherwise));
            }
            text
        }
        ColumnEdit::Cast { target, to } => {
            format!("Read {target} as {}", to.label().to_lowercase())
        }
        ColumnEdit::Calculate {
            target, expression, ..
        } => format!("New column {target} = {}", one_line(expression)),
        ColumnEdit::Window {
            target,
            column,
            operation,
            time,
            span_ms,
            centred,
            readings,
        } => {
            let mut text = format!(
                "New column {target}: {} of {column}",
                operation.label().to_lowercase()
            );
            if operation.is_running() {
                text += &format!(
                    " over {}{}",
                    span(*span_ms),
                    if *centred { " around each row" } else { "" }
                );
            } else {
                if matches!(operation, WindowOperation::Previous | WindowOperation::Next)
                    && *readings > 1
                {
                    text += &format!(", {} away", counted(*readings as usize, "reading"));
                }
                if *span_ms > 0 {
                    text += &format!(", across gaps of up to {}", span(*span_ms));
                }
            }
            text + &format!(", in order of {}", heading(time))
        }
        ColumnEdit::Match {
            target,
            column,
            mode,
            tolerance_ms,
            time,
            same,
            from,
        } => {
            let mut text = format!(
                "New column {target}: {} {column} of other sources within {} by {}",
                match mode {
                    MatchMode::Nearest => "nearest",
                    MatchMode::Mean => "mean",
                },
                span(*tolerance_ms),
                heading(time)
            );
            if let Some(same) = same {
                text += &format!(", with the same {same}");
            }
            if let Some(from) = from {
                text += &format!(", whose {} is {}", from.column, from.value);
            }
            text
        }
        ColumnEdit::Join { key, table } => {
            let columns: Vec<_> = table
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect();
            format!(
                "Bring in {} from the table {} ({}), where {} equals {key}",
                columns.join(", "),
                file_name(Path::new(&table.file)),
                counted(table.rows.len(), "row"),
                table.key
            )
        }
        ColumnEdit::Link { link } => {
            let columns: Vec<_> = link
                .columns
                .iter()
                .map(|column| {
                    let mut name = column.name.clone();
                    if column.name != column.column {
                        name += &format!(" ({})", column.column);
                    }
                    if let Some(summary) = column.summary {
                        name += &format!(", {} of the matches", summary.label().to_lowercase());
                    }
                    name
                })
                .collect();
            format!(
                "Bring in {} from {}",
                columns.join("; "),
                link.source_name()
            )
        }
    }
}

/// How a link matches, one line for each dataset on its way.
/// `kind` tells the kind of a column of the view.
fn link_lines(link: &DatasetLink, kind: impl Fn(&String) -> Option<FieldKind>) -> Vec<String> {
    let of_several = |several: &Several| match several {
        Several::Stop => String::new(),
        Several::First { by } => format!("; of several, the first by {by}"),
        Several::Last { by } => format!("; of several, the last by {by}"),
        Several::Smallest { of } => {
            format!("; of several, the one with the smallest {}", one_line(of))
        }
        Several::Repeat => "; the row is repeated for each of several".into(),
        Several::Summarise => "; several are summarised".into(),
    };
    let rule = |first: bool, pairs: &[LinkPair], condition: &Option<String>, several: &Several| {
        let mut parts: Vec<_> = pairs
            .iter()
            .map(|pair| {
                let mut text = format!("{} {} {}", pair.other, pair.rule.label(), pair.column);
                if let Some(within) = pair.within {
                    // Datetimes and durations are compared in milliseconds.
                    // On from another dataset, what a column holds isn't
                    // known here.
                    let within = match first.then(|| kind(&pair.column)).flatten() {
                        Some(FieldKind::Timestamp | FieldKind::Duration) => span(within as i64),
                        Some(_) => within.to_string(),
                        None => format!("{within} (in milliseconds, if times)"),
                    };
                    text += &format!(", no further than {within}");
                }
                text
            })
            .collect();
        parts.extend(condition.as_deref().map(one_line));
        parts.join(" and ") + &of_several(several)
    };
    if link.through.is_empty() {
        let once = if link.once {
            "; each used only once"
        } else {
            ""
        };
        let matched = rule(true, &link.pairs, &link.condition, &link.several);
        return vec![format!("Matched where {matched}{once}")];
    }
    let last = link.through.len() - 1;
    link.through
        .iter()
        .enumerate()
        .map(|(index, hop)| {
            // What is done with several matches at the end is the link's.
            let several = match index == last {
                true => of_several(&link.several),
                false => String::new(),
            };
            format!(
                "To {} where {}{several}",
                file_name(Path::new(&hop.dataset)).trim_end_matches(".swb"),
                rule(index == 0, &hop.pairs, &hop.condition, &hop.several)
            )
        })
        .collect()
}

/// What a plot shows: its type and columns, and the choices that change
/// what is seen of the data. Its look is left out.
fn plot_lines(plot: &PlotSettings, [log_x, log_y]: [bool; 2]) -> Vec<String> {
    let (general, components, axes) = (&plot.general, &plot.components, &plot.axes);
    let plot_type = general.plot_type;
    let listed = |fields: &[String]| -> String {
        let names: Vec<_> = fields.iter().map(|field| heading(field)).collect();
        names.join(", ")
    };
    let mut lines = vec![format!("Type: {}", plot_type.label())];
    let mut columns = |name: &str, fields: &[String]| {
        if !fields.is_empty() {
            lines.push(format!("{name}: {}", listed(fields)));
        }
    };
    let [x, y, rows] = match plot_type {
        PlotType::Heatmap => ["Columns", "Values", "Rows"],
        PlotType::Paired => ["Conditions", "Values", "Pairs"],
        PlotType::Map => ["Longitude", "Latitude", "Rows"],
        PlotType::Box | PlotType::Bar => ["Categories", "Values", "Rows"],
        PlotType::Estimates => ["Rows named by", "Estimates", "Rows"],
        PlotType::Timeline => ["Time", "Values", "Rows"],
        PlotType::Histogram => ["X", "Values", "Rows"],
        _ => ["X", "Y", "Rows"],
    };
    // A histogram leaves X unused.
    if plot_type != PlotType::Histogram {
        columns(x, &general.x);
    }
    if plot_type == PlotType::Timeline {
        columns("State", &general.state);
        columns("Monitor", &general.monitor);
    } else {
        columns(y, &general.y);
    }
    columns(rows, &general.rows);
    if plot_type == PlotType::Map {
        columns("Coloured by", &general.color);
    }
    if !plot.components.shows_density(plot_type) {
        let colour: Vec<String> = general.point_color().cloned().into_iter().collect();
        columns("Coloured by", &colour);
    }
    let interval: Vec<String> = general.interval().cloned().collect();
    columns("Interval from and to", &interval);
    let panels: Vec<String> = plot.panel_variables().cloned().collect();
    let groups: Vec<String> = plot
        .groups
        .iter()
        .filter(|group| !panels.contains(group))
        .cloned()
        .collect();
    columns("Grouped by", &groups);
    match plot.panel_grid() {
        Some(grid) => {
            let (down, across): (Vec<String>, Vec<String>) = panels
                .into_iter()
                .partition(|field| grid.down.contains(field));
            columns("Panels across by", &across);
            columns("Panels down by", &down);
        }
        None => columns("Panels by", &panels),
    }
    if let Some(unit) = general.unit() {
        let unit = listed(std::slice::from_ref(unit));
        lines.push(match general.counts_rows() {
            true => format!("Each {unit} counts once in each category and group"),
            false => {
                format!("One value per {unit}: the mean of its readings in each category and group")
            }
        });
    }
    let statistic = |shown: ShownStatistic| shown.label().to_lowercase();
    match plot_type {
        PlotType::Line => {
            if components.band != ErrorBand::None {
                lines.push(format!("Band: {}", components.band.label().to_lowercase()));
            }
            if components.hide_isolated {
                lines.push(
                    "Values with no neighbour within the expected interval are left out".into(),
                );
            }
        }
        PlotType::Box => {
            let shape = match components.violin {
                true => "Violins (kernel density, Silverman's bandwidth) around boxes",
                false => "Boxes",
            };
            lines.push(format!(
                "{shape} from the first to the third quartile, with whiskers to the furthest \
                 values within 1.5 times the interquartile range"
            ));
            if !components.outliers && !components.show_points {
                lines.push("Values beyond the whiskers are not shown".into());
            }
        }
        PlotType::Bar if general.counts_rows() => {
            let style = components.bar_style.label();
            let of = match general.unit().is_some() {
                true => "those counted",
                false => "the rows",
            };
            lines.push(match components.row_share {
                RowShare::Count => format!("{style} show how many there are"),
                RowShare::Category => {
                    format!("{style} show the percentage of {of} in each category")
                }
                RowShare::Group => format!("{style} show the percentage of {of} in each group"),
                RowShare::All => format!("{style} show the percentage of all {of} in the panel"),
            });
            if components.shows_share_intervals() {
                lines.push("Error bars: 95% confidence interval (Wilson's)".into());
            }
            if !general.answers_in.is_empty() {
                lines.push(format!(
                    "Several answers in {}, separated by {}: a row counts under each",
                    listed(&general.answers_in),
                    general.answer_separator.label().to_lowercase()
                ));
            } else if components.stacks_rows() {
                lines.push("Groups are stacked".into());
            }
            if general.no_answer {
                lines.push("Blanks are shown as No answer".into());
            }
        }
        PlotType::Bar => {
            lines.push(format!(
                "{} show the {}{}",
                components.bar_style.label(),
                statistic(components.shown()),
                match components.shows_error_bars() {
                    true => format!(
                        ", with error bars: {}{}",
                        components.error_bars.label().to_lowercase(),
                        match components.error_bars {
                            crate::plot_view::ErrorBars::Ci95 => " (Student's t)",
                            _ => "",
                        }
                        .to_owned()
                            + match components.statistic {
                                BarStatistic::GeoMean => " of the logarithms, turned back",
                                _ => "",
                            }
                    ),
                    false => String::new(),
                }
            ));
            if components.stacks_bars() {
                lines.push("Groups are stacked".into());
            }
        }
        PlotType::Timeline => {
            lines.push(format!(
                "Each reading's state lasts until its source's next one, unless that comes after \
                 more than {}: then it lasts the source's usual time between readings, and what \
                 follows is blank",
                match general.gap_minutes {
                    Some(minutes) => counted(minutes as usize, "minute"),
                    None => "twice the source's usual time between readings".into(),
                }
            ));
            if components.day_rows {
                lines.push("One row for each day, over its hours".into());
            }
        }
        PlotType::Estimates => {
            lines.push("One table row each, drawn as given: nothing is calculated".into());
            match components.no_effect {
                NoEffect::None => {}
                NoEffect::Zero => lines.push("Dashed line at 0: no difference".into()),
                NoEffect::One => lines.push("Dashed line at 1: a ratio of no difference".into()),
            }
        }
        PlotType::Histogram => {
            if components.histogram_view.is_curve() {
                lines.push(components.histogram_view.label().into());
            } else {
                let mut text = format!(
                    "{}, {}; heights: {}",
                    counted(components.bins as usize, "bin"),
                    components.histogram.label().to_lowercase(),
                    components.scale.label().to_lowercase()
                );
                if components.scale != HistogramScale::Count {
                    let whole = components.basis.whole_panel(components.histogram);
                    text += match whole {
                        true => " of all readings in the panel",
                        false => " of each group's readings",
                    };
                }
                lines.push(text);
            }
        }
        PlotType::Heatmap => {
            lines.push(format!(
                "Cells show the {}",
                statistic(components.cell_shown())
            ));
            if !components.cell_below.trim().is_empty() {
                lines.push(format!(
                    "Cells below {} are outlined",
                    components.cell_below.trim()
                ));
            }
        }
        PlotType::Paired => {
            lines.push(format!(
                "Each pair shows its {}",
                statistic(components.shown())
            ));
            if components.pair_summary != PairSummary::None {
                lines.push(format!(
                    "Bold line: {} of the pairs",
                    components.pair_summary.label().to_lowercase()
                ));
            }
        }
        PlotType::Events => {
            let events = &components.events;
            lines.push(match events.source {
                EventSource::Level => format!(
                    "An event starts where a reading rises above {} after {} at or below it",
                    events.level.trim(),
                    counted(events.gap_minutes as usize, "minute")
                ),
                EventSource::Marker => format!(
                    "An event starts where {} changes{}",
                    listed(&general.marker),
                    match events.marker_value.trim() {
                        "" => String::new(),
                        value => format!(" to {value}"),
                    }
                ),
            });
            lines.push(format!(
                "Drawn from {} before each start to {} after",
                counted(events.before_minutes as usize, "minute"),
                counted(events.after_minutes as usize, "minute")
            ));
            if events.summary != PairSummary::None {
                lines.push(format!(
                    "Bold line: {} of the events; band: {}",
                    events.summary.label().to_lowercase(),
                    events.band.label().to_lowercase()
                ));
            }
        }
        PlotType::Scatter => {
            if components.scatter_view == ScatterView::Agreement {
                lines.push(
                    "Bland–Altman: Y − X against their mean, with limits of agreement at the \
                     bias ± 1.96 standard deviations"
                        .into(),
                );
            }
            if components.shows_density(plot_type) {
                lines.push(format!(
                    "Shown as density: how many points fall in each of {cells} × {cells} cells \
                     over their range{}",
                    match components.log_density {
                        true => ", on a log colour scale",
                        false => "",
                    },
                    cells = components.density_cells
                ));
            }
            if components.fit != ScatterFit::None {
                lines.push(format!(
                    "Line fitted: {}",
                    match components.fit {
                        ScatterFit::Deming => format!(
                            "Deming's method, for errors in both X and Y, with the variance of \
                             Y's errors {} times that of X's",
                            components.error_ratio.trim()
                        ),
                        fit => fit.label().to_lowercase(),
                    }
                ));
                if components.fit_band {
                    lines.push(
                        "Band: the fitted line's 95% confidence interval, taking the points as \
                         independent of each other"
                            .into(),
                    );
                }
            }
            if components.trend {
                lines.push(format!(
                    "Smooth trend: LOWESS over the nearest {}% of the points",
                    components.trend_span
                ));
            }
        }
        PlotType::Map => {
            lines.push(match components.map_marks {
                MapMarks::Grid => format!(
                    "Grid cells{} show the {}",
                    match components.map_cell.trim() {
                        "" => String::new(),
                        metres => format!(" of {metres} m"),
                    },
                    statistic(components.cell_shown())
                ),
                marks => format!("Shown as {}", marks.label().to_lowercase()),
            });
            for overlay in &components.map_overlays {
                lines.push(format!("Overlay: {}", file_name(Path::new(&overlay.file))));
            }
            if let Some(background) = &components.map_background {
                let credit = match background.credit.trim() {
                    "" => file_name(Path::new(&background.file)),
                    credit => credit.to_owned(),
                };
                lines.push(format!("Background: {credit}"));
            }
        }
    }
    if components.draws_points(plot_type) && !general.counts_rows() {
        lines.push("Each value is drawn as a point, spread sideways where many are alike".into());
    }
    if components.show_counts && matches!(plot_type, PlotType::Box | PlotType::Bar) {
        lines.push(match general.counts_rows() {
            true if components.row_share == RowShare::Group => {
                "n: how many each category has of each group's".into()
            }
            true => "n: how many each category has over its groups, each once".into(),
            false => "n: how many values each box or bar is of".into(),
        });
    }
    if components.shows_geometric_mean(plot_type) && !general.counts_rows() {
        lines.push(
            match components.skip_nonpositive {
                true => "Readings at or below zero are left out of geometric means",
                false => "Geometric means are not shown where a reading is at or below zero",
            }
            .into(),
        );
    }
    if plot_type.categorical_x() && !components.hidden_categories.is_empty() {
        let hidden: Vec<_> = components.hidden_categories.iter().cloned().collect();
        lines.push(format!("Categories hidden: {}", hidden.join(", ")));
    }
    let coloured = matches!(plot_type, PlotType::Heatmap | PlotType::Map)
        || plot.general.point_color().is_some()
        || components.shows_density(plot_type);
    let turned = components.lies_horizontal(plot_type);
    for (name, min, max, log, shown) in [
        (
            "X",
            &axes.x_min,
            &axes.x_max,
            log_x,
            !plot_type.categorical_x(),
        ),
        (
            "Y",
            &axes.y_min,
            &axes.y_max,
            log_y,
            !matches!(plot_type, PlotType::Heatmap | PlotType::Timeline),
        ),
        (
            "Colour",
            &components.color_min,
            &components.color_max,
            false,
            coloured,
        ),
    ] {
        let name = if turned && name == "Y" { "Value" } else { name };
        let mut parts = Vec::new();
        if log {
            parts.push("log scale".to_owned());
        }
        if shown {
            match (min.trim(), max.trim()) {
                ("", "") => {}
                (min, "") => parts.push(format!("from {min}")),
                ("", max) => parts.push(format!("up to {max}")),
                (min, max) => parts.push(format!("from {min} to {max}")),
            }
        }
        if !parts.is_empty() {
            lines.push(
                format!("{name} axis: {}", parts.join(", ")).replace("Colour axis", "Colours"),
            );
        }
    }
    for line in &plot.references.lines {
        let axis = match line.axis {
            ReferenceAxis::X => "X",
            ReferenceAxis::Y => "Y",
        };
        let mut text = format!("Reference at {axis} {}", line.value.trim());
        if !line.to.trim().is_empty() {
            text += &format!(" to {}", line.to.trim());
        }
        if !line.label.trim().is_empty() {
            text += &format!(": {}", line.label.trim());
        }
        lines.push(text);
    }
    for note in &plot.notes.notes {
        let written = match note.text.trim() {
            "" => "an arrow".to_owned(),
            text => text.replace("\\n", " "),
        };
        let mut text = match note.place {
            NotePlace::Data => {
                format!("Note at X {}, Y {}", note.x.trim(), note.y.trim())
            }
            NotePlace::Plot => "Note".to_owned(),
        };
        if !note.panel.is_empty() {
            let columns: Vec<_> = note.panel.keys().map(|field| heading(field)).collect();
            text += &format!(", on some panels by {}", columns.join(", "));
        }
        lines.push(format!("{text}: {written}"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot_view::{PanelGrid, PlotNote, PlotPanel};

    #[test]
    fn notes_are_listed_with_their_positions() {
        let mut plot = PlotSettings::default();
        let peak = PlotNote {
            text: "Stove\\nlit".into(),
            x: "2026-03-01 19:00".into(),
            y: "150".into(),
            ..PlotNote::default()
        };
        let mut corner = PlotNote {
            text: "n = 24".into(),
            place: NotePlace::Plot,
            ..PlotNote::default()
        };
        corner.panel.insert("season".into(), "Wet".into());
        plot.notes.notes = vec![peak, corner];
        let lines = plot_lines(&plot, [false; 2]);
        for wanted in [
            "Note at X 2026-03-01 19:00, Y 150: Stove lit",
            "Note, on some panels by season: n = 24",
        ] {
            assert!(lines.iter().any(|line| line == wanted), "{lines:?}");
        }
    }

    #[test]
    fn a_grid_of_panels_says_what_runs_each_way() {
        let mut plot = PlotSettings {
            groups: ["arm", "season"].map(str::to_owned).into(),
            panel: PlotPanel {
                enabled: true,
                variables: vec!["arm".into(), "season".into()],
                ..PlotPanel::default()
            },
            ..PlotSettings::default()
        };
        let lines = plot_lines(&plot, [false; 2]);
        assert!(
            lines.iter().any(|line| line == "Panels by: arm, season"),
            "{lines:?}"
        );
        plot.panel.grid = Some(PanelGrid {
            down: vec!["arm".into()],
            ..PanelGrid::default()
        });
        let lines = plot_lines(&plot, [false; 2]);
        for wanted in ["Panels across by: season", "Panels down by: arm"] {
            assert!(lines.iter().any(|line| line == wanted), "{lines:?}");
        }
    }
}
