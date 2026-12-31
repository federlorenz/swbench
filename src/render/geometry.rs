//! What each plot type draws, in plot units: its marks, each series'
//! extent and the X axis, worked out from the prepared data before any
//! layout. One function per plot type; `geometry` picks among them.
use super::{
    events, exceedance_curve, heatmap_names, union, Bar, Block, ColorScale, ColoredMark, Geometry,
    Marks, Nonpositive, Panel, PreparedPlot, PreparedSeries, Scatter, XAxis,
};
use crate::render::plot_marks::{
    bin_edges, error_reach, estimate_decimals, histogram, normalise, spread_points,
    wilson_interval, write_estimate, BoxStats,
};
use crate::{
    dataset::Value,
    line_plot::{is_no_answer, Estimate, SeriesData, CATEGORY_SEPARATOR},
    plot_view::{
        BarOrder, BarStatistic, BarStyle, EventSource, HistogramLayout, HistogramView,
        PlotComponents, PlotType, RowOrder, RowShare, ScatterFit, ScatterView,
    },
    query::display_view_cell,
    records,
    scatter_fit::{agreement_point, Agreement, LinearFit},
};
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, BTreeSet};

pub fn geometry(
    plot: &PreparedPlot,
    components: &PlotComponents,
    panels: &[Panel],
    panel_variables: &[String],
) -> Result<Geometry> {
    match plot.general.plot_type {
        PlotType::Paired => paired(plot, components, panels),
        PlotType::Events => event_traces(plot, components),
        PlotType::Line => lines(plot, components),
        PlotType::Scatter => scatter(plot, components, panels),
        PlotType::Heatmap => heatmap(plot, components),
        PlotType::Histogram if components.histogram_view.is_curve() => {
            exceedance(plot, components.histogram_view == HistogramView::Ecdf)
        }
        PlotType::Histogram => bins(plot, components, panels),
        PlotType::Box => boxes(plot, components, panels),
        PlotType::Bar if plot.general.counts_rows() => counted_rows(plot, components, panels),
        PlotType::Bar => bars(plot, components, panels),
        PlotType::Estimates => estimates(plot, components, panels),
        PlotType::Timeline => timeline(plot, components, panels, panel_variables),
        PlotType::Map => super::map_marks::geometry(plot, components),
    }
}

impl Geometry {
    /// A geometry of `marks` and their `extents`, with each series in the
    /// middle of its category and none of the extras some plot types have.
    pub(super) fn plain(
        x_axis: XAxis,
        marks: Vec<Marks>,
        extents: Vec<super::Extent>,
        zero_based: bool,
    ) -> Self {
        let slots = vec![(0.0, 0.8); marks.len()];
        Self {
            x_axis,
            marks,
            extents,
            zero_based,
            slots,
            edges: Vec::new(),
            rows: Vec::new(),
            row_title: String::new(),
            horizontal: false,
            cell_range: None,
            color_scale: ColorScale::default(),
            single_readings: false,
            nonpositive: Nonpositive::default(),
            counts: Vec::new(),
            beside: None,
        }
    }
}

/// The readings in each category of a series.
fn values(line: &PreparedSeries) -> &[(Value, Vec<f64>)] {
    match &line.data {
        SeriesData::Values(categories) => categories,
        _ => &[],
    }
}

/// The readings in each cell of a series, by its column and row values.
fn cells(line: &PreparedSeries) -> &[((Value, Value), Vec<f64>)] {
    match &line.data {
        SeriesData::Cells(cells) => cells,
        _ => &[],
    }
}

/// An estimates plot's rows of a series, in table order.
fn estimated(line: &PreparedSeries) -> &[Estimate] {
    match &line.data {
        SeriesData::Estimates(estimates) => estimates,
        _ => &[],
    }
}

/// The rows a series of a bar plot counts.
fn counted(line: &PreparedSeries) -> &[(Value, Vec<u32>)] {
    match &line.data {
        SeriesData::Counted(counted) => &counted.categories,
        _ => &[],
    }
}

/// The distinct box or bar categories across every series, in order, or an
/// estimates plot's in the order the table first has them.
fn category_values(plot: &PreparedPlot) -> Vec<&Value> {
    if plot.general.plot_type == PlotType::Estimates {
        let mut rows: Vec<&Estimate> = plot.series.iter().flat_map(estimated).collect();
        rows.sort_by_key(|estimate| estimate.row);
        let mut seen = BTreeSet::new();
        return rows
            .into_iter()
            .map(|estimate| &estimate.category)
            .filter(|category| seen.insert(*category))
            .collect();
    }
    if plot.general.counts_rows() {
        let distinct: BTreeSet<&Value> = plot
            .series
            .iter()
            .flat_map(counted)
            .map(|(category, _)| category)
            .collect();
        // Those with an answer first.
        let mut values: Vec<&Value> = distinct.into_iter().collect();
        values.sort_by_key(|value| is_no_answer(value));
        return values;
    }
    let distinct: BTreeSet<&Value> = plot
        .series
        .iter()
        .flat_map(|line| match &line.data {
            SeriesData::Values(categories) => categories.as_slice(),
            _ => &[],
        })
        .map(|(category, _)| category)
        .collect();
    distinct.into_iter().collect()
}

/// The names the category axis shows for `values`; a combination of
/// several X columns' values shows them joined with a dot.
fn category_names(plot: &PreparedPlot, values: &[&Value]) -> Vec<String> {
    let fields = &plot.general.x;
    values
        .iter()
        .map(|value| match (fields.as_slice(), value) {
            ([], _) => String::new(),
            (_, Value::Missing) => "Missing".into(),
            ([field], value) => display_view_cell(field, (*value).clone()),
            (_, Value::Text(text)) => text.replace(CATEGORY_SEPARATOR, " · "),
            (fields, value) => display_view_cell(&fields[0], (*value).clone()),
        })
        .collect()
}

/// The X columns a plot was prepared with, and its box or bar categories by
/// name in their own order; no names for a plot without category columns.
pub fn plot_categories(plot: &PreparedPlot) -> (Vec<String>, Vec<String>) {
    let x = plot.general.x.clone();
    if x.is_empty() || !plot.general.plot_type.lists_categories() {
        return (x, Vec::new());
    }
    let names = category_names(plot, &category_values(plot));
    (x, names)
}

/// The positions in `names` in the order `order` puts them: the names it
/// lists first, then the rest in their own order.
pub fn ordered_categories(names: &[String], order: &[String]) -> Vec<usize> {
    let mut seen = BTreeSet::new();
    let mut positions: Vec<usize> = order
        .iter()
        .filter_map(|name| names.iter().position(|candidate| candidate == name))
        .filter(|index| seen.insert(*index))
        .collect();
    positions.extend((0..names.len()).filter(|index| !seen.contains(index)));
    positions
}

/// The positions in `names` of the categories drawn, in the order drawn,
/// leaving out hidden ones.
fn shown_categories(names: &[String], components: &PlotComponents) -> Vec<usize> {
    let mut shown = ordered_categories(names, &components.category_order);
    shown.retain(|&index| !components.hidden_categories.contains(&names[index]));
    shown
}

/// Box and bar categories as the plot's settings show and order them.
struct Categories<'a> {
    /// Every category in the data, in order.
    values: Vec<&'a Value>,
    /// Where each of `values` is drawn, if it is shown.
    place: Vec<Option<usize>>,
    /// The names of the categories drawn, in the order drawn.
    names: Vec<String>,
}

impl<'a> Categories<'a> {
    fn new(plot: &'a PreparedPlot, components: &PlotComponents) -> Self {
        let values = category_values(plot);
        let all_names = category_names(plot, &values);
        let shown = shown_categories(&all_names, components);
        let mut place = vec![None; values.len()];
        for (position, &index) in shown.iter().enumerate() {
            place[index] = Some(position);
        }
        let names = shown
            .iter()
            .map(|&index| all_names[index].clone())
            .collect();
        Self {
            values,
            place,
            names,
        }
    }

    /// Where `value`'s category is drawn; `None` when it is hidden.
    fn index(&self, value: &Value) -> Option<usize> {
        self.values
            .iter()
            .position(|category| *category == value)
            .and_then(|index| self.place[index])
    }

    /// The X extent of the categories drawn.
    fn extent(&self) -> (f64, f64) {
        (-0.5, self.names.len() as f64 - 0.5)
    }
}

/// Side-by-side slots within each category, among a panel's series, for
/// box plots and unstacked bars.
fn category_slots(series: usize, panels: &[Panel]) -> Vec<(f64, f64)> {
    let mut slots = vec![(0.0, 0.8); series];
    for panel in panels {
        let width = 0.8 / panel.series.len() as f64;
        for (position, &index) in panel.series.iter().enumerate() {
            slots[index] = (-0.4 + width * (position as f64 + 0.5), width);
        }
    }
    slots
}

/// A paired plot: each series in its panel gets a block of the conditions,
/// with each pair's line across them and a summary line over the pairs.
fn paired(plot: &PreparedPlot, components: &PlotComponents, panels: &[Panel]) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    // The conditions in order, across every series.
    let conditions: Vec<&Value> = series
        .iter()
        .flat_map(|line| cells(line).iter().map(|(key, _)| &key.0))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let condition_at: BTreeMap<&Value, usize> = conditions
        .iter()
        .enumerate()
        .map(|(index, value)| (*value, index))
        .collect();
    let names = heatmap_names(plot.general.x.first(), &conditions);
    // Each series in its panel gets a block of the conditions, with
    // a gap between blocks.
    let mut block = vec![0; series.len()];
    for panel in panels {
        for (position, &index) in panel.series.iter().enumerate() {
            block[index] = position;
        }
    }
    let blocks = block.iter().max().map_or(1, |last| last + 1);
    let width = conditions.len() + 1;
    let mut category_names = Vec::new();
    for index in 0..blocks {
        if index > 0 {
            category_names.push(String::new());
        }
        category_names.extend(names.iter().cloned());
    }
    let x_extent = (-0.5, category_names.len() as f64 - 0.5);
    let mut nonpositive = Nonpositive::default();
    let mut any_shown = false;
    for (index, line) in series.iter().enumerate() {
        records::check_cancelled()?;
        let start = (block[index] * width) as f64;
        // Each pair's statistic at each condition it has.
        let mut pairs: BTreeMap<&Value, Vec<Option<f64>>> = BTreeMap::new();
        for ((condition, pair), readings) in cells(line) {
            if let Some(value) = nonpositive.value(readings, components.shown()) {
                if value.is_finite() {
                    pairs
                        .entry(pair)
                        .or_insert_with(|| vec![None; conditions.len()])[condition_at[condition]] =
                        Some(value);
                }
            }
        }
        // Each pair's line, broken where it lacks a condition.
        let mut lines: Vec<Vec<(f64, f64)>> = Vec::new();
        for values in pairs.values() {
            let mut piece = Vec::new();
            for (condition, value) in values.iter().enumerate() {
                match value {
                    Some(value) => piece.push((start + condition as f64, *value)),
                    None if !piece.is_empty() => lines.push(std::mem::take(&mut piece)),
                    None => {}
                }
            }
            if !piece.is_empty() {
                lines.push(piece);
            }
        }
        let summary: Vec<(f64, f64)> = (0..conditions.len())
            .filter_map(|condition| {
                let mut values: Vec<f64> = pairs
                    .values()
                    .filter_map(|values| values[condition])
                    .collect();
                let shown = components.pair_shown()?;
                values.sort_by(f64::total_cmp);
                let value = nonpositive.value(&values, shown)?;
                Some((start + condition as f64, value))
            })
            .collect();
        let y = union(
            lines
                .iter()
                .flatten()
                .chain(&summary)
                .map(|(_, value)| (*value, *value)),
        );
        any_shown |= !lines.is_empty();
        extents.push((x_extent, y));
        marks.push(Marks::Pairs {
            centre: start + (conditions.len() as f64 - 1.0) / 2.0,
            lines,
            summary,
        });
    }
    nonpositive.check(any_shown)?;
    Ok(Geometry {
        nonpositive,
        ..Geometry::plain(XAxis::Categories(category_names), marks, extents, false)
    })
}

/// An events plot: each group's traces around its events, their summary
/// and band, over minutes before and after each event's start.
fn event_traces(plot: &PreparedPlot, components: &PlotComponents) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks: Vec<Marks> = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    let settings = &components.events;
    let before = f64::from(settings.before_minutes);
    let after = f64::from(settings.after_minutes);
    let level = settings.level()?;
    let marker = plot.general.marker.first();
    let mut nonpositive = Nonpositive::default();
    for line in series {
        records::check_cancelled()?;
        let starts: Vec<Vec<f64>> = match settings.source {
            EventSource::Level => {
                let level = level.ok_or_else(|| {
                    anyhow!(
                        "Set the level readings rise above to start an event, under \
                         Components."
                    )
                })?;
                let gap = f64::from(settings.gap_minutes) * 60_000.0;
                line.paths()
                    .iter()
                    .map(|path| events::level_starts(path, level, gap))
                    .collect()
            }
            EventSource::Marker => {
                let field = marker.ok_or_else(|| {
                    anyhow!(
                        "Choose a marker column under General to start events where \
                         it changes."
                    )
                })?;
                line.marker_changes
                    .iter()
                    .map(|changes| events::marker_starts(changes, field, &settings.marker_value))
                    .collect()
            }
        };
        let traces: Vec<events::Trace> = line
            .paths()
            .iter()
            .zip(&starts)
            .flat_map(|(path, starts)| {
                events::traces(path, starts, before * 60_000.0, after * 60_000.0)
            })
            .collect();
        let (summary, band) = events::summary(
            &traces,
            (before, after),
            settings.summary,
            settings.band,
            components.skip_nonpositive,
            &mut nonpositive,
        );
        // The window shows in full; Y spans what is drawn.
        let shown_traces = settings.traces.then_some(&traces).into_iter().flatten();
        let y = union(
            shown_traces
                .flatten()
                .flatten()
                .map(|point| point.1)
                .chain(summary.iter().filter_map(|point| point.1))
                .chain(band.iter().flatten().flat_map(|(low, high)| [*low, *high]))
                .map(|value| (value, value)),
        );
        extents.push(((-before, after), y));
        marks.push(Marks::Events {
            traces,
            summary,
            band,
        });
    }
    let found = marks
        .iter()
        .any(|marks| matches!(marks, Marks::Events { traces, .. } if !traces.is_empty()));
    if !found {
        let why = match (settings.source, settings.marker_value.trim()) {
            (EventSource::Level, _) => format!(
                "no reading rises above {} after {} minutes with none above it. Try a \
                 lower level or a shorter quiet gap",
                settings.level.trim(),
                settings.gap_minutes
            ),
            (EventSource::Marker, "") => {
                "the marker column never changes to a value that is set".to_owned()
            }
            (EventSource::Marker, value) => {
                format!("the marker column never changes to {value}")
            }
        };
        anyhow::bail!("No events: {why}.");
    }
    Ok(Geometry {
        nonpositive,
        ..Geometry::plain(XAxis::Numeric, marks, extents, false)
    })
}

/// A line plot over time, or over numbers such as calendar parts.
fn lines(plot: &PreparedPlot, components: &PlotComponents) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    for line in series {
        records::check_cancelled()?;
        let (mut x, mut y) = (
            (f64::INFINITY, f64::NEG_INFINITY),
            (f64::INFINITY, f64::NEG_INFINITY),
        );
        for (time, value) in line.paths().iter().flatten() {
            if let Some(value) = value {
                x = (x.0.min(*time), x.1.max(*time));
                y = (y.0.min(*value), y.1.max(*value));
            }
        }
        // A band shown around the line widens its range.
        for (low, high) in line
            .bands
            .get(components.band)
            .into_iter()
            .flatten()
            .flatten()
            .flatten()
        {
            if low.is_finite() && high.is_finite() {
                y = (y.0.min(*low), y.1.max(*high));
            }
        }
        // A series without readings has an empty extent.
        extents.push((x, y));
        marks.push(Marks::Lines);
    }
    // Lines over numbers, such as calendar parts, rather than times.
    // Weekdays and months are named.
    let axis = if series.iter().all(|line| line.time_x) {
        XAxis::Time
    } else {
        match &plot.general.x[..] {
            [x] => crate::line_plot::calendar_names(x).map_or(XAxis::Numeric, XAxis::Named),
            _ => XAxis::Numeric,
        }
    };
    Ok(Geometry::plain(axis, marks, extents, false))
}

/// A scatter plot, or its Bland–Altman agreement view, with each group's
/// fit and limits of agreement. Points are coloured by group, by a column's
/// values, or counted in density cells.
fn scatter(plot: &PreparedPlot, components: &PlotComponents, panels: &[Panel]) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    let agreement_view = components.scatter_view == ScatterView::Agreement;
    let density = components.shows_density(PlotType::Scatter);
    let mut spans: Vec<super::Extent> = Vec::with_capacity(series.len());
    let mut range = (f64::INFINITY, f64::NEG_INFINITY);
    let mut scale = ColorScale::default();
    for line in series {
        records::check_cancelled()?;
        let raw = line.data.points().unwrap_or_default();
        let moved: Option<Vec<_>> =
            agreement_view.then(|| raw.iter().copied().map(agreement_point).collect());
        let points = moved.as_deref().unwrap_or(raw);
        let fit = match components.fit {
            ScatterFit::None => None,
            ScatterFit::Linear => LinearFit::new(points, false),
            ScatterFit::Origin => LinearFit::new(points, true),
            ScatterFit::Deming => LinearFit::deming(points, components.error_ratio()?),
        };
        let band = fit
            .filter(|_| components.fit_band)
            .and_then(|fit| fit.uncertainty(points))
            .map(Box::new);
        let trend = match components.trend {
            true => crate::scatter_fit::trend(points, components.trend_span)?,
            false => None,
        };
        let agreement = agreement_view.then(|| Agreement::new(raw)).flatten();
        // Of the points as measured, in either view.
        let errors = components
            .error_metrics
            .then(|| crate::scatter_fit::ErrorMetrics::new(raw))
            .flatten();
        let x = union(points.iter().map(|(x, _)| (*x, *x)));
        let mut y = union(points.iter().map(|(_, y)| (*y, *y)));
        // The limits of agreement stay in view, as the points do.
        if let Some(agreement) = agreement {
            let (low, high) = agreement.limits();
            y = (y.0.min(low), y.1.max(high));
        }
        let colored = match &line.data {
            SeriesData::Colored(colored) if !density => {
                if colored.time {
                    scale = ColorScale::Time;
                }
                for value in colored.values.iter().filter(|value| value.is_finite()) {
                    range = (range.0.min(*value), range.1.max(*value));
                }
                Some(Vec::new())
            }
            _ => None,
        };
        spans.push((x, union(points.iter().map(|(_, y)| (*y, *y)))));
        extents.push((x, y));
        marks.push(Marks::Points(Scatter {
            moved,
            colored,
            density: density.then(Vec::new),
            fit,
            band,
            trend,
            agreement,
            errors,
            x_span: x,
        }));
    }
    if let Some(column) = plot.general.point_color().filter(|_| !density) {
        anyhow::ensure!(
            range.0 <= range.1,
            "No point has a value of {} to colour it by",
            crate::table_view::heading(column)
        );
        for panel in panels {
            let mixed = mixed_points(series, &marks, &panel.series);
            if let Some(Marks::Points(scatter)) = panel.series.first().map(|&i| &mut marks[i]) {
                scatter.colored = Some(mixed);
            }
        }
    }
    if density {
        if components.log_density {
            scale = ColorScale::Log;
        }
        // The same cells in every panel, so that their counts compare.
        let across = union(spans.iter().map(|span| span.0));
        let up = union(spans.iter().map(|span| span.1));
        anyhow::ensure!(across.0 <= across.1, "No data to plot");
        let count = components.density_cells as usize;
        let edges = (
            bin_edges(across.0, across.1, count),
            bin_edges(up.0, up.1, count),
        );
        for panel in panels {
            let Some(&first) = panel.series.first() else {
                continue;
            };
            let mut counts = vec![0_u32; count * count];
            for &index in &panel.series {
                let Marks::Points(scatter) = &marks[index] else {
                    continue;
                };
                let raw = series[index].data.points().unwrap_or_default();
                for (number, &(x, y)) in scatter.moved.as_deref().unwrap_or(raw).iter().enumerate()
                {
                    if number % 65_536 == 0 {
                        records::check_cancelled()?;
                    }
                    counts[cell_of(y, &edges.1) * count + cell_of(x, &edges.0)] += 1;
                }
            }
            let cells: Vec<_> = counts
                .iter()
                .enumerate()
                .filter(|(_, points)| **points > 0)
                .map(|(cell, &points)| {
                    let (column, row) = (cell % count, cell / count);
                    let points = f64::from(points);
                    let shown = match components.log_density {
                        true => points.log10(),
                        false => points,
                    };
                    range = (range.0.min(shown), range.1.max(shown));
                    (
                        [
                            edges.0[column],
                            edges.1[row],
                            edges.0[column + 1],
                            edges.1[row + 1],
                        ],
                        shown,
                    )
                })
                .collect();
            if let Marks::Points(scatter) = &mut marks[first] {
                scatter.density = Some(cells);
            }
        }
    }
    Ok(Geometry {
        cell_range: (range.0 <= range.1).then_some(range),
        color_scale: scale,
        ..Geometry::plain(XAxis::Numeric, marks, extents, false)
    })
}

/// The coloured points of a panel's series, `of` them, in a mixed order that
/// is the same each time: in table order the last readings, or the last
/// group, would cover the others, and make the values look like theirs.
/// Points without a value come first, beneath the others.
fn mixed_points(series: &[PreparedSeries], marks: &[Marks], of: &[usize]) -> Vec<ColoredMark> {
    let mut points = Vec::new();
    for &index in of {
        let (Marks::Points(scatter), SeriesData::Colored(colored)) =
            (&marks[index], &series[index].data)
        else {
            continue;
        };
        let at = scatter.moved.as_deref().unwrap_or(&colored.points);
        points.extend(at.iter().zip(&colored.values).map(|(&at, &value)| {
            let mark = ColoredMark {
                at,
                value,
                series: index,
            };
            (!value.is_nan(), mark)
        }));
    }
    let mut keyed: Vec<_> = points
        .into_iter()
        .enumerate()
        .map(|(place, (valued, mark))| ((valued, mixed(place as u64)), mark))
        .collect();
    keyed.sort_unstable_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, mark)| mark).collect()
}

/// A number's place in the mixed order: SplitMix64's output, which differs
/// for every number.
fn mixed(place: u64) -> u64 {
    let mut z = place.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The bin of `edges` that `value`, within them, falls in: from its low edge
/// up to its high one, which only the last bin takes in, as NumPy counts.
fn cell_of(value: f64, edges: &[f64]) -> usize {
    edges
        .partition_point(|edge| *edge <= value)
        .saturating_sub(1)
        .min(edges.len() - 2)
}

/// A heatmap: a statistic in each cell of X columns and rows.
fn heatmap(plot: &PreparedPlot, components: &PlotComponents) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    let positions = |pick: fn(&(Value, Value)) -> &Value| {
        let values: BTreeSet<&Value> = series
            .iter()
            .flat_map(|line| cells(line).iter().map(move |(key, _)| pick(key)))
            .collect();
        values.into_iter().collect::<Vec<_>>()
    };
    let columns = positions(|key| &key.0);
    let row_values = positions(|key| &key.1);
    let column_at: BTreeMap<&Value, usize> =
        columns.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    // The first row is drawn at the top, as Matplotlib's imshow and
    // seaborn's heatmap draw it.
    let row_at: BTreeMap<&Value, usize> = row_values
        .iter()
        .enumerate()
        .map(|(i, v)| (*v, row_values.len() - 1 - i))
        .collect();
    let mut range = (f64::INFINITY, f64::NEG_INFINITY);
    let mut nonpositive = Nonpositive::default();
    for line in series {
        records::check_cancelled()?;
        let mut drawn = Vec::new();
        for ((column, row), readings) in cells(line) {
            if let Some(value) = nonpositive.value(readings, components.cell_shown()) {
                if value.is_finite() {
                    range = (range.0.min(value), range.1.max(value));
                    drawn.push((column_at[column], row_at[row], value));
                }
            }
        }
        extents.push((
            (-0.5, columns.len() as f64 - 0.5),
            (-0.5, row_values.len() as f64 - 0.5),
        ));
        marks.push(Marks::Cells(drawn));
    }
    nonpositive.check(range.0 <= range.1)?;
    anyhow::ensure!(range.0 <= range.1, "No data to plot");
    let single_readings = series
        .iter()
        .flat_map(cells)
        .all(|(_, readings)| readings.len() == 1);
    let row_field = plot.general.rows.first();
    let mut rows = heatmap_names(row_field, &row_values);
    rows.reverse();
    Ok(Geometry {
        rows,
        cell_range: Some(range),
        single_readings,
        nonpositive,
        ..Geometry::plain(
            XAxis::Categories(heatmap_names(plot.general.x.first(), &columns)),
            marks,
            extents,
            false,
        )
    })
}

/// A histogram's exceedance curve: the share of readings above each value.
/// Each group's exceedance curve, or with `cumulative` its cumulative
/// distribution: the share of readings at or below each value.
fn exceedance(plot: &PreparedPlot, cumulative: bool) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    for line in series {
        records::check_cancelled()?;
        let mut readings: Vec<f64> = values(line)
            .iter()
            .flat_map(|(_, readings)| readings.iter().copied())
            .filter(|value| value.is_finite())
            .collect();
        readings.sort_by(f64::total_cmp);
        let mut curve = exceedance_curve(&readings);
        if cumulative {
            for point in &mut curve {
                point.1 = 100.0 - point.1;
            }
        }
        let x = union(readings.iter().map(|value| (*value, *value)));
        extents.push((x, (0.0, 100.0)));
        marks.push(Marks::Curve(curve));
    }
    Ok(Geometry::plain(XAxis::Numeric, marks, extents, true))
}

/// A histogram's bins: counts, shares or densities, side by side, stacked
/// or overlapping.
fn bins(plot: &PreparedPlot, components: &PlotComponents, panels: &[Panel]) -> Result<Geometry> {
    let series = &plot.series;
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    let range = union(
        series
            .iter()
            .flat_map(values)
            .flat_map(|(_, readings)| readings.iter().map(|value| (*value, *value))),
    );
    anyhow::ensure!(range.0.is_finite(), "No data to plot");
    let edges = bin_edges(range.0, range.1, components.bins as usize);
    let counts: Vec<Vec<f64>> = series
        .iter()
        .map(|line| {
            let readings: Vec<f64> = values(line)
                .iter()
                .flat_map(|(_, readings)| readings.iter().copied())
                .collect();
            histogram(&readings, &edges)
        })
        .collect();
    // Percentages and densities are of each series' readings, or of
    // all readings in its panel.
    let mut totals: Vec<f64> = counts.iter().map(|counts| counts.iter().sum()).collect();
    if components.basis.whole_panel(components.histogram) {
        for panel in panels {
            let total: f64 = panel.series.iter().map(|&index| totals[index]).sum();
            for &index in &panel.series {
                totals[index] = total;
            }
        }
    }
    let heights: Vec<Vec<f64>> = counts
        .iter()
        .zip(&totals)
        .map(|(counts, total)| normalise(counts, *total, &edges, components.scale))
        .collect();
    let mut bottoms = vec![vec![0.0; edges.len() - 1]; series.len()];
    if components.histogram == HistogramLayout::Stacked {
        for panel in panels {
            let mut base = vec![0.0; edges.len() - 1];
            for &index in &panel.series {
                bottoms[index].clone_from(&base);
                for (base, height) in base.iter_mut().zip(&heights[index]) {
                    *base += height;
                }
            }
        }
    }
    for (bottoms, heights) in bottoms.into_iter().zip(heights) {
        let tops: Vec<f64> = bottoms.iter().zip(&heights).map(|(b, h)| b + h).collect();
        extents.push((
            (edges[0], edges[edges.len() - 1]),
            union(std::iter::once((0.0, 0.0)).chain(tops.iter().map(|top| (*top, *top)))),
        ));
        marks.push(Marks::Bins { bottoms, tops });
    }
    Ok(Geometry {
        edges,
        ..Geometry::plain(XAxis::Numeric, marks, extents, true)
    })
}

/// The most points drawn over boxes or bars: more would hide each other,
/// and make an SVG file too large to open.
pub const MAX_POINTS: usize = 20_000;

/// Check that the points of `plot`'s shown categories are few enough to
/// draw, where they are to be.
fn check_points(
    plot: &PreparedPlot,
    components: &PlotComponents,
    categories: &Categories<'_>,
) -> Result<bool> {
    if !components.draws_points(plot.general.plot_type) {
        return Ok(false);
    }
    let shown = plot
        .series
        .iter()
        .flat_map(values)
        .filter(|(category, _)| categories.index(category).is_some());
    let count: usize = shown.map(|(_, readings)| readings.len()).sum();
    anyhow::ensure!(
        count <= MAX_POINTS,
        "There are {count} values to show as points, and at most {MAX_POINTS} are drawn. Choose \
         a column for one value per household or monitor under General, or untick Show points \
         under Plot options; violins show the shape of many values"
    );
    Ok(true)
}

/// Box plots: a box for each shown category, side by side among a panel's
/// series.
fn boxes(plot: &PreparedPlot, components: &PlotComponents, panels: &[Panel]) -> Result<Geometry> {
    let series = &plot.series;
    let categories = Categories::new(plot, components);
    let points = check_points(plot, components, &categories)?;
    let mut counts: Vec<Vec<String>> = Vec::new();
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    for line in series {
        let mut boxes = Vec::new();
        let mut count = vec![0; categories.names.len()];
        let mut y = (f64::INFINITY, f64::NEG_INFINITY);
        let mut extend = |value: f64| y = (y.0.min(value), y.1.max(value));
        for (category, readings) in values(line) {
            records::check_cancelled()?;
            let Some(category) = categories.index(category) else {
                continue;
            };
            count[category] = readings.len();
            if let Some(stats) = BoxStats::new(readings) {
                let mut stats = if components.violin {
                    stats.with_violin(readings)
                } else {
                    stats
                };
                extend(stats.low_whisker);
                extend(stats.high_whisker);
                // A violin reaches the lowest and highest readings.
                if let (Some(first), Some(last)) = (stats.shape.first(), stats.shape.last()) {
                    extend(first.0);
                    extend(last.0);
                }
                if points {
                    stats.points = spread_points(readings);
                }
                if components.outliers || points {
                    stats.outliers.iter().copied().for_each(&mut extend);
                }
                if components.means {
                    extend(stats.mean);
                }
                boxes.push((category, stats));
            }
        }
        extents.push((categories.extent(), y));
        marks.push(Marks::Boxes(boxes));
        if components.show_counts {
            counts.push(count.iter().map(usize::to_string).collect());
        }
    }
    Ok(Geometry {
        counts,
        slots: category_slots(series.len(), panels),
        ..Geometry::plain(XAxis::Categories(categories.names), marks, extents, false)
    })
}

/// Move `bars` to categories sorted by their mean value across the groups,
/// those without values last, and give the old places in the new order;
/// None to keep the categories' own.
fn by_value(bars: &mut [Vec<Bar>], categories: usize, order: BarOrder) -> Option<Vec<usize>> {
    if order == BarOrder::Categories {
        return None;
    }
    let mut totals = vec![(0.0, 0_usize); categories];
    for bar in bars.iter().flatten() {
        if bar.top.is_finite() {
            totals[bar.category].0 += bar.top;
            totals[bar.category].1 += 1;
        }
    }
    let key = |index: usize| {
        let (sum, count) = totals[index];
        (count > 0).then_some(sum / count as f64)
    };
    let mut places: Vec<usize> = (0..categories).collect();
    places.sort_by(|&a, &b| match (key(a), key(b)) {
        (Some(a), Some(b)) if order == BarOrder::Rising => a.total_cmp(&b),
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let mut rank = vec![0; places.len()];
    for (place, &old) in places.iter().enumerate() {
        rank[old] = place;
    }
    for bar in bars.iter_mut().flatten() {
        bar.category = rank[bar.category];
    }
    Some(places)
}

/// Bars and points share their category only with the groups that have a
/// value there, so a group's lone bar sits on the centre. Where every group
/// has one, they sit in their series' slots.
fn share_categories(bars: &mut [Vec<Bar>], panels: &[Panel], categories: usize, span: f64) {
    for panel in panels {
        for category in 0..categories {
            let present: Vec<usize> = panel
                .series
                .iter()
                .copied()
                .filter(|&index| bars[index].iter().any(|bar| bar.category == category))
                .collect();
            let width = span / present.len().max(1) as f64;
            for (position, &index) in present.iter().enumerate() {
                for bar in &mut bars[index] {
                    if bar.category == category {
                        bar.place = Some((-span / 2.0 + width * (position as f64 + 0.5), width));
                    }
                }
            }
        }
    }
}

/// Estimates with their intervals as the table gives them: a point for each
/// row, those of one name side by side among a panel's series.
fn estimates(
    plot: &PreparedPlot,
    components: &PlotComponents,
    panels: &[Panel],
) -> Result<Geometry> {
    let series = &plot.series;
    let categories = Categories::new(plot, components);
    let shown = |line| {
        estimated(line)
            .iter()
            .filter_map(|estimate| Some((categories.index(&estimate.category)?, estimate)))
    };
    let decimals = components.estimate_decimals.map_or_else(
        || estimate_decimals(series.iter().flat_map(shown).map(|(_, estimate)| estimate)),
        |decimals| decimals as usize,
    );
    // Beside its row, which only a plot on its side has room for.
    let written = components.write_estimates && !components.upright_estimates;
    let mut bars: Vec<Vec<Bar>> = series
        .iter()
        .map(|line| {
            shown(line)
                .map(|(category, estimate)| Bar {
                    category,
                    bottom: 0.0,
                    top: estimate.value,
                    error: estimate
                        .interval
                        .map(|(low, high)| (estimate.value - low, high - estimate.value)),
                    place: None,
                    points: Vec::new(),
                    text: written.then(|| write_estimate(estimate, decimals)),
                })
                .collect()
        })
        .collect();
    let extent = categories.extent();
    let mut names = categories.names;
    if let Some(order) = by_value(&mut bars, names.len(), components.bar_order) {
        names = order.iter().map(|&old| names[old].clone()).collect();
    }
    share_categories(&mut bars, panels, names.len(), 0.6);
    let extents = bars
        .iter()
        .map(|bars| {
            // An interval need not hold its estimate, such as quartiles
            // around a mean.
            let ends = bars.iter().flat_map(|bar| {
                let (down, up) = bar.error.unwrap_or((0.0, 0.0));
                [bar.top, bar.top - down, bar.top + up]
            });
            (extent, union(ends.map(|value| (value, value))))
        })
        .collect();
    Ok(Geometry {
        slots: category_slots(series.len(), panels),
        ..Geometry::plain(
            XAxis::Categories(names),
            bars.into_iter().map(Marks::Bars).collect(),
            extents,
            false,
        )
    })
}

/// The most rows a timeline shows: more would be thinner than a pixel.
const MAX_TIMELINE_ROWS: usize = 1000;

/// A timeline: blocks along time in named rows, or over the hours of a day in
/// a row for each day. Panels lie one above the other along Y, each with the
/// rows of its own readings, the first at the top.
fn timeline(
    plot: &PreparedPlot,
    components: &PlotComponents,
    panels: &[Panel],
    panel_variables: &[String],
) -> Result<Geometry> {
    const DAY: i64 = 86_400_000;
    const HOUR: f64 = 3_600_000.0;
    let series = &plot.series;
    let days = components.day_rows;
    // A row is named by its grouping columns that make no panels, its row
    // columns, and its day.
    type Row<'a> = (Vec<&'a (String, Value)>, u32, i64);
    let mut marks: Vec<Vec<Block>> = series.iter().map(|_| Vec::new()).collect();
    let mut extents = vec![((f64::INFINITY, f64::NEG_INFINITY), (0.0, 0.0)); series.len()];
    // From the top, until the number of rows is known.
    let mut names: Vec<String> = Vec::new();
    for panel in panels {
        let of_panel = || {
            panel
                .series
                .iter()
                .filter_map(|&index| match &series[index].data {
                    SeriesData::Timeline(timeline) => {
                        let (_, groups) = series[index].identity.groups().split_last()?;
                        let named: Vec<_> = groups
                            .iter()
                            .filter(|(field, _)| {
                                !panel_variables.contains(field)
                                    && !plot.general.rows.contains(field)
                            })
                            .collect();
                        Some((index, named, timeline))
                    }
                    _ => None,
                })
        };
        // The part of a spell in each row: whole, or in one day.
        let parts = |from: i64, to: i64| {
            let first = if days { from.div_euclid(DAY) } else { 0 };
            let last = if days { (to - 1).div_euclid(DAY) } else { 0 };
            (first..=last).map(move |day| match days {
                true => {
                    let midnight = day * DAY;
                    let hour = |time: i64| (time - midnight) as f64 / HOUR;
                    (day, hour(from.max(midnight)), hour(to.min(midnight + DAY)))
                }
                false => (0, from as f64, to as f64),
            })
        };
        let mut rows: BTreeMap<Row, i64> = BTreeMap::new();
        for (_, named, timeline) in of_panel() {
            records::check_cancelled()?;
            for spell in &timeline.spells {
                for (day, ..) in parts(spell.from, spell.to) {
                    let first = rows
                        .entry((named.clone(), spell.row, day))
                        .or_insert(spell.from);
                    *first = (*first).min(spell.from);
                }
            }
        }
        let first = names.len();
        anyhow::ensure!(
            first + rows.len() <= MAX_TIMELINE_ROWS,
            "This timeline has more than {MAX_TIMELINE_ROWS} rows, thinner than a pixel. Name \
             the rows by fewer columns, or filter to some of them."
        );
        let mut order: Vec<(&Row, i64)> = rows.iter().map(|(row, first)| (row, *first)).collect();
        if components.row_order == RowOrder::Start && !days {
            order.sort_by_key(|(_, first)| *first);
        }
        let places: BTreeMap<&Row, usize> = order
            .iter()
            .enumerate()
            .map(|(place, (row, _))| (*row, first + place))
            .collect();
        for (index, named, timeline) in of_panel() {
            records::check_cancelled()?;
            let range = &mut extents[index].0;
            for spell in &timeline.spells {
                for (day, from, to) in parts(spell.from, spell.to) {
                    *range = (range.0.min(from), range.1.max(to));
                    marks[index].push(Block {
                        row: places[&(named.clone(), spell.row, day)],
                        from,
                        to,
                        whole: spell.whole,
                    });
                }
            }
            extents[index].1 = (first as f64, (first + rows.len()) as f64);
        }
        let rows_of = of_panel()
            .next()
            .map(|(_, _, timeline)| timeline.rows.clone());
        for ((named, row, day), _) in order {
            let values = rows_of
                .iter()
                .flat_map(|rows| plot.general.rows.iter().zip(&rows[*row as usize]));
            let mut parts: Vec<String> = named
                .iter()
                .map(|(field, value)| (field, value))
                .chain(values)
                .map(|(field, value)| match value {
                    Value::Missing => "Missing".to_owned(),
                    value => heatmap_names(Some(field), &[value]).remove(0),
                })
                .collect();
            if days {
                let date = chrono::DateTime::from_timestamp_millis(day * DAY)
                    .map_or_else(String::new, |time| time.format("%Y-%m-%d").to_string());
                parts.push(date);
            }
            names.push(parts.join(" · "));
        }
    }
    anyhow::ensure!(!names.is_empty(), "No data to plot");
    // Rows count from the bottom, their middles at whole numbers.
    let count = names.len();
    for block in marks.iter_mut().flatten() {
        block.row = count - 1 - block.row;
    }
    for (x, y) in &mut extents {
        *y = (count as f64 - y.1 - 0.5, count as f64 - y.0 - 0.5);
        if days {
            *x = (0.0, 24.0);
        }
    }
    names.reverse();
    let heading = crate::table_view::heading;
    let mut titles: Vec<&str> = series
        .first()
        .and_then(|line| line.identity.groups().split_last())
        .map_or(&[][..], |(_, groups)| groups)
        .iter()
        .map(|(field, _)| field)
        .filter(|field| !panel_variables.contains(field) && !plot.general.rows.contains(field))
        .chain(&plot.general.rows)
        .map(|field| heading(field))
        .collect();
    if days {
        titles.push("Day");
    }
    Ok(Geometry {
        rows: names,
        row_title: titles.join(" · "),
        ..Geometry::plain(
            if days { XAxis::Hours } else { XAxis::Time },
            marks.into_iter().map(Marks::Blocks).collect(),
            extents,
            false,
        )
    })
}

/// Stack each panel's bars: positive values upwards from zero, and negative
/// ones downwards.
fn stack(bars: &mut [Vec<Bar>], panels: &[Panel], categories: usize) {
    for panel in panels {
        let mut above = vec![0.0; categories];
        let mut below = vec![0.0; categories];
        for &index in &panel.series {
            for bar in &mut bars[index] {
                let base = if bar.top >= 0.0 {
                    &mut above[bar.category]
                } else {
                    &mut below[bar.category]
                };
                bar.bottom = *base;
                bar.top += *base;
                *base = bar.top;
            }
        }
    }
}

/// How many different ones there are over several lists of numbers below
/// `total`, each without repeats.
struct Union {
    /// The list of lists each number was last met in.
    met: Vec<u32>,
    round: u32,
}

impl Union {
    fn new(total: u32) -> Self {
        Self {
            met: vec![0; total as usize],
            round: 0,
        }
    }

    fn count<'a>(&mut self, lists: impl IntoIterator<Item = &'a Vec<u32>>) -> usize {
        self.round += 1;
        let mut count = 0;
        for &number in lists.into_iter().flatten() {
            let met = &mut self.met[number as usize];
            count += usize::from(*met != self.round);
            *met = self.round;
        }
        count
    }
}

/// How many rows, or households or the like, each category and group has, or
/// their share of a whole: those of the category, of the group, or all in
/// the panel, each counted once and hidden categories included.
fn counted_rows(
    plot: &PreparedPlot,
    components: &PlotComponents,
    panels: &[Panel],
) -> Result<Geometry> {
    let series = &plot.series;
    let categories = Categories::new(plot, components);
    let places = categories.names.len();
    let total = series.iter().find_map(|line| match &line.data {
        SeriesData::Counted(counted) => Some(counted.total),
        _ => None,
    });
    let mut union_of = Union::new(total.unwrap_or(0));
    let share = components.row_share;

    // What each drawn category of each series has.
    let drawn: Vec<Vec<Option<&Vec<u32>>>> = series
        .iter()
        .map(|line| {
            let mut drawn = vec![None; places];
            for (category, of) in counted(line) {
                if let Some(place) = categories.index(category) {
                    drawn[place] = Some(of);
                }
            }
            drawn
        })
        .collect();
    let mut bars: Vec<Vec<Bar>> = series.iter().map(|_| Vec::new()).collect();
    let mut counts: Vec<Vec<String>> = vec![Vec::new(); series.len()];
    // Whether some stand in two bars of one category, whose stack would be
    // higher than their number.
    let mut repeated = false;
    for panel in panels {
        let of_category: Vec<usize> = (0..places)
            .map(|place| {
                let lists = || panel.series.iter().filter_map(|&index| drawn[index][place]);
                let count = union_of.count(lists());
                repeated |= count < lists().map(Vec::len).sum();
                count
            })
            .collect();
        let of_panel = union_of.count(
            panel
                .series
                .iter()
                .flat_map(|&index| counted(&series[index]))
                .map(|(_, of)| of),
        );
        for &index in &panel.series {
            let of_group = union_of.count(counted(&series[index]).iter().map(|(_, of)| of));
            // How many of the whole of which its shares are.
            if share == RowShare::Group {
                counts[index] = drawn[index]
                    .iter()
                    .map(|of| format!("{}/{of_group}", of.map_or(0, Vec::len)))
                    .collect();
            }
            for place in 0..places {
                let count = drawn[index][place].map_or(0, Vec::len);
                let whole = match share {
                    // No bar for none.
                    RowShare::Count => count,
                    RowShare::Category => of_category[place],
                    RowShare::Group => of_group,
                    RowShare::All => of_panel,
                };
                if whole == 0 {
                    continue;
                }
                let top = match share {
                    RowShare::Count => count as f64,
                    _ => 100.0 * count as f64 / whole as f64,
                };
                let error = components.shows_share_intervals().then(|| {
                    let (low, high) = wilson_interval(count, whole);
                    (top - 100.0 * low, 100.0 * high - top)
                });
                bars[index].push(Bar {
                    category: place,
                    bottom: 0.0,
                    top,
                    error,
                    place: None,
                    points: Vec::new(),
                    text: None,
                });
            }
        }
        // One number for each category, whatever its groups.
        if let (true, Some(&first)) = (share != RowShare::Group, panel.series.first()) {
            counts[first] = of_category.iter().map(usize::to_string).collect();
        }
    }

    let extent = categories.extent();
    let mut names = categories.names;
    if let Some(order) = by_value(&mut bars, places, components.bar_order) {
        names = order.iter().map(|&old| names[old].clone()).collect();
        for count in counts.iter_mut().filter(|count| !count.is_empty()) {
            *count = order.iter().map(|&old| count[old].clone()).collect();
        }
    }
    // Several answers in a cell never stack, even where each has only one.
    let several = !plot.general.answers_in.is_empty();
    let beside = match components.stacks_bars() {
        false => None,
        true if !share.stacks() => Some(super::Beside::Groups),
        true if several || repeated => Some(super::Beside::Repeated),
        true => None,
    };
    let stacked = components.stacks_bars() && beside.is_none();
    if stacked {
        stack(&mut bars, panels, places);
    } else {
        let span = match components.bar_style {
            BarStyle::Points => 0.6,
            BarStyle::Bars => 0.8,
        };
        share_categories(&mut bars, panels, places, span);
    }
    let zero = components.bar_style == BarStyle::Bars;
    let extents = bars
        .iter()
        .map(|bars| {
            let ends = bars.iter().map(|bar| {
                let (down, up) = bar.error.unwrap_or((0.0, 0.0));
                (bar.top - down, bar.top + up)
            });
            (
                extent,
                union(zero.then_some((0.0, 0.0)).into_iter().chain(ends)),
            )
        })
        .collect();
    let slots = match stacked {
        true => vec![(0.0, 0.8); series.len()],
        false => category_slots(series.len(), panels),
    };
    let marks = bars.into_iter().map(Marks::Bars).collect();
    Ok(Geometry {
        counts: match components.show_counts {
            true => counts,
            false => Vec::new(),
        },
        beside,
        slots,
        ..Geometry::plain(XAxis::Categories(names), marks, extents, zero)
    })
}

/// Bars or points with error bars: a statistic for each shown category,
/// side by side among a panel's series or stacked, and sorted by value when
/// the settings ask.
fn bars(plot: &PreparedPlot, components: &PlotComponents, panels: &[Panel]) -> Result<Geometry> {
    let series = &plot.series;
    let categories = Categories::new(plot, components);
    let stacked = components.stacks_bars();
    let points = check_points(plot, components, &categories)?;
    let mut nonpositive = Nonpositive::default();
    // The values each bar is of, without those a geometric mean leaves out.
    let mut counts: Vec<Vec<String>> = Vec::new();
    if components.show_counts {
        let positive_only =
            components.statistic == BarStatistic::GeoMean && components.skip_nonpositive;
        for line in series {
            let mut count = vec![0; categories.names.len()];
            for (category, readings) in values(line) {
                if let Some(category) = categories.index(category) {
                    count[category] = readings
                        .iter()
                        .filter(|value| !positive_only || **value > 0.0)
                        .count();
                }
            }
            counts.push(count.iter().map(usize::to_string).collect());
        }
    }
    let mut marks = Vec::with_capacity(series.len());
    let mut extents = Vec::with_capacity(series.len());
    let mut bars: Vec<Vec<Bar>> = series
        .iter()
        .map(|line| {
            values(line)
                .iter()
                .filter_map(|(category, readings)| {
                    let category = categories.index(category)?;
                    let value = nonpositive.value(readings, components.shown())?;
                    let error = components
                        .shows_error_bars()
                        .then(|| error_reach(readings, components.shown(), components.error_bars))
                        .flatten();
                    Some(Bar {
                        category,
                        bottom: 0.0,
                        top: value,
                        error,
                        place: None,
                        points: match points {
                            true => spread_points(readings),
                            false => Vec::new(),
                        },
                        text: None,
                    })
                })
                .collect()
        })
        .collect();
    // Categories by their mean value across the groups, when sorted;
    // categories without values go last.
    let extent = categories.extent();
    let mut category_names = categories.names.clone();
    if let Some(order) = by_value(&mut bars, category_names.len(), components.bar_order) {
        category_names = order
            .iter()
            .map(|&old| category_names[old].clone())
            .collect();
        for count in &mut counts {
            *count = order.iter().map(|&old| count[old].clone()).collect();
        }
    }
    if !stacked {
        let span = if components.bar_style == BarStyle::Points {
            0.6
        } else {
            0.8
        };
        share_categories(&mut bars, panels, category_names.len(), span);
    }
    if stacked {
        stack(&mut bars, panels, category_names.len());
    }
    let zero = components.bar_style == BarStyle::Bars;
    for bars in bars {
        let y = union(
            zero.then_some((0.0, 0.0))
                .into_iter()
                .chain(bars.iter().flat_map(|bar| {
                    let (down, up) = bar.error.unwrap_or((0.0, 0.0));
                    let points = bar.points.iter().map(|point| (point.0, point.0));
                    std::iter::once((bar.top - down, bar.top + up)).chain(points)
                })),
        );
        extents.push((extent, y));
        marks.push(Marks::Bars(bars));
    }
    // Points float at their values, so their axis need not reach zero.
    let any_shown = |marks: &Marks| matches!(marks, Marks::Bars(bars) if !bars.is_empty());
    nonpositive.check(marks.iter().any(any_shown))?;
    let geometry = Geometry {
        nonpositive,
        counts,
        ..Geometry::plain(XAxis::Categories(category_names), marks, extents, zero)
    };
    if stacked {
        return Ok(geometry);
    }
    Ok(Geometry {
        slots: category_slots(series.len(), panels),
        ..geometry
    })
}
