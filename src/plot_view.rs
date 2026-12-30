pub use crate::colormap::Colormap;
use crate::{dataset::FieldKind, table_view::Percentile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PlotType {
    #[default]
    Line,
    Box,
    Scatter,
    Histogram,
    Bar,
    Heatmap,
    /// One line for each pair, such as a household, across the values of a
    /// condition column, such as baseline and follow-up.
    Paired,
    /// Readings around events, such as cooking starting: each event's trace
    /// over time from its start, and their mean.
    Events,
    /// Readings at their longitude (X) and latitude (Y), at true map
    /// proportions: as points, as each source's track, or as a grid.
    Map,
    /// Estimates with their own intervals, one table row each, such as each
    /// arm's mean and 95% confidence interval or a model's coefficients: a
    /// forest plot. `y` holds the estimate, `low` and `high` the ends.
    Estimates,
    /// The states of households, monitors or anything else over time, such as
    /// cooking or idle: a row for each value of `rows` (any columns), with a
    /// block for each spell of `state` along the time in `x`, and gaps in the
    /// readings left blank. A number is made into states first, as in
    /// `if(pm25 > 35, "high", "low")`.
    Timeline,
}

impl PlotType {
    pub const ALL: [Self; 11] = [
        Self::Line,
        Self::Box,
        Self::Scatter,
        Self::Histogram,
        Self::Bar,
        Self::Heatmap,
        Self::Paired,
        Self::Events,
        Self::Map,
        Self::Estimates,
        Self::Timeline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Box => "Box",
            Self::Scatter => "Scatter",
            Self::Histogram => "Histogram",
            Self::Bar => "Bar",
            Self::Heatmap => "Heatmap",
            Self::Paired => "Paired",
            Self::Events => "Events",
            Self::Map => "Map",
            Self::Estimates => "Estimates",
            Self::Timeline => "Timeline",
        }
    }

    pub fn allows_x(self, kind: FieldKind) -> bool {
        match self {
            // Datetimes, or numbers such as calendar parts.
            Self::Line => kind == FieldKind::Timestamp || numerical(kind),
            Self::Scatter | Self::Map => numerical(kind),
            Self::Box | Self::Bar => kind == FieldKind::Text,
            Self::Histogram => false,
            Self::Heatmap | Self::Paired | Self::Estimates => heatmap_axis(kind),
            // Events are found along time.
            Self::Events | Self::Timeline => kind == FieldKind::Timestamp,
        }
    }

    /// Whether each unit, such as a household, can count once in the plot
    /// rather than each of its readings.
    pub fn takes_units(self) -> bool {
        matches!(self, Self::Box | Self::Bar | Self::Histogram)
    }

    /// Whether the plot's marks stand on categories that can be hidden and
    /// put in an order: box, bar and estimates plots.
    pub fn lists_categories(self) -> bool {
        matches!(self, Self::Box | Self::Bar | Self::Estimates)
    }

    /// Whether X takes categories, which show in full without limits.
    pub fn categorical_x(self) -> bool {
        matches!(
            self,
            Self::Box | Self::Bar | Self::Heatmap | Self::Paired | Self::Estimates
        )
    }

    /// Box and bar plots take any number of category columns, with one box
    /// or bar per combination of their values; they may be left out to draw
    /// one box or bar per Y column. An estimates plot names its rows by one
    /// or more. Histograms take none.
    pub fn x_columns(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::Line | Self::Scatter | Self::Estimates => 1..=usize::MAX,
            Self::Box | Self::Bar => 0..=usize::MAX,
            Self::Heatmap | Self::Paired | Self::Events | Self::Map | Self::Timeline => 1..=1,
            Self::Histogram => 0..=0,
        }
    }
}

/// Heatmap rows and columns are the distinct values of a text, number or
/// datetime column, such as a site, an hour of day or a day.
pub fn heatmap_axis(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Text
            | FieldKind::Number
            | FieldKind::Record
            | FieldKind::Timestamp
            | FieldKind::Duration
    )
}

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label),+
                }
            }
        }
    };
}

mod notes;
pub use notes::{AxisWords, NotePlace, NoteSide, PlotNote, PlotNotes};

choice! {
    /// What a bar plot of rows shows of them: how many there are, or their
    /// share, in percent, of the rows in the bar's category, in its group or
    /// in its panel.
    RowShare {
        Count => "Count",
        Category => "Share of each category",
        Group => "Share of each group",
        All => "Share of everything",
    }
}

impl RowShare {
    /// Whether the shares have one whole in each category, so that groups'
    /// bars can stack. Each group's shares have a whole of their own.
    pub fn stacks(self) -> bool {
        self != Self::Group
    }

    /// What its value axis holds, and in what unit.
    pub fn axis(self) -> (String, Option<String>) {
        match self {
            Self::Count => ("Count".to_owned(), None),
            _ => ("Share".to_owned(), Some("%".to_owned())),
        }
    }
}

choice! {
    /// What stands between the answers of one cell: spaces, as in ODK's
    /// select-multiple questions, or semicolons, as where their labels are
    /// written, or commas.
    AnswerSeparator { Spaces => "Spaces", Semicolons => "Semicolons", Commas => "Commas" }
}

impl AnswerSeparator {
    /// The answers in a cell.
    pub fn split(self, cell: &str) -> impl Iterator<Item = &str> {
        cell.split(move |letter: char| match self {
            Self::Spaces => letter.is_whitespace(),
            Self::Semicolons => letter == ';',
            Self::Commas => letter == ',',
        })
        .map(str::trim)
        .filter(|answer| !answer.is_empty())
    }
}

choice! {
    /// The line where an estimate would mean no effect or difference.
    NoEffect { None => "None", Zero => "At 0 (differences)", One => "At 1 (ratios)" }
}

choice! {
    /// How a map shows its readings.
    MapMarks { Points => "Points", Tracks => "Tracks", Grid => "Grid" }
}

choice! {
    /// How several histograms share an axis.
    HistogramLayout { Overlay => "Overlay", Stacked => "Stacked", Step => "Step" }
}

choice! {
    /// What a histogram shows of each group's readings.
    HistogramView {
        Bins => "Histogram",
        Exceedance => "Exceedance curve",
        Ecdf => "Cumulative distribution (ECDF)",
    }
}

impl HistogramView {
    /// Whether this view draws each group as a curve rather than bins.
    pub fn is_curve(self) -> bool {
        matches!(self, Self::Exceedance | Self::Ecdf)
    }
}

choice! {
    /// What starts an event in an events plot.
    EventSource {
        Level => "Rise above a level",
        Marker => "Marker column changes",
    }
}

/// How an events plot finds its events and draws the readings around them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct EventSettings {
    pub source: EventSource,
    /// The level a reading rises above to start an event; empty until set.
    pub level: String,
    /// How long readings stay at or below the level before a rise counts
    /// as a new event, in minutes.
    pub gap_minutes: u32,
    /// The marker value that starts an event; empty for any change to a
    /// value that is set (not missing, empty, zero or false).
    pub marker_value: String,
    /// The window drawn around each event's start, in minutes.
    pub before_minutes: u32,
    pub after_minutes: u32,
    /// Draw each event's own trace, faint, under the summary.
    pub traces: bool,
    /// The line through the events at each moment: mean, median or none.
    pub summary: PairSummary,
    /// The band around a mean line: standard deviation, standard error or
    /// 95% confidence interval; a median line takes the interquartile range.
    pub band: ErrorBand,
}

impl Default for EventSettings {
    fn default() -> Self {
        Self {
            source: EventSource::default(),
            level: String::new(),
            gap_minutes: 60,
            marker_value: String::new(),
            before_minutes: 30,
            after_minutes: 120,
            traces: true,
            summary: PairSummary::default(),
            band: ErrorBand::Ci,
        }
    }
}

impl EventSettings {
    /// The longest window or gap, a week, in minutes.
    pub const MINUTES: std::ops::RangeInclusive<u32> = 0..=10_080;

    /// The typed level, or None while it is empty.
    pub fn level(&self) -> anyhow::Result<Option<f64>> {
        let text = self.level.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let level: f64 = text
            .parse()
            .map_err(|_| anyhow::anyhow!("The event level '{text}' is not a number"))?;
        anyhow::ensure!(level.is_finite(), "The event level must be a finite number");
        Ok(Some(level))
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        for (name, minutes) in [
            ("gap", self.gap_minutes),
            ("window before", self.before_minutes),
            ("window after", self.after_minutes),
        ] {
            anyhow::ensure!(
                Self::MINUTES.contains(&minutes),
                "The event {name} must be at most a week (10080 minutes)"
            );
        }
        anyhow::ensure!(
            self.before_minutes + self.after_minutes > 0,
            "The event window must span some time before or after each start"
        );
        self.level()?;
        Ok(())
    }
}

fn is_default_events(events: &EventSettings) -> bool {
    *events == EventSettings::default()
}

choice! {
    /// What histogram bar heights measure.
    HistogramScale { Count => "Count", Percent => "Percent", Density => "Density" }
}

choice! {
    /// What percentages and densities in a histogram are of.
    HistogramBasis {
        Automatic => "Panel when stacked, else each group",
        Panel => "All readings in the panel",
        Group => "Each group's readings",
    }
}

impl HistogramBasis {
    /// Whether to divide by the panel's readings: Matplotlib normalises
    /// stacked histograms together, and others one by one.
    pub fn whole_panel(self, layout: HistogramLayout) -> bool {
        match self {
            Self::Automatic => layout == HistogramLayout::Stacked,
            Self::Panel => true,
            Self::Group => false,
        }
    }
}

choice! {
    /// The statistic a bar shows for its category.
    BarStatistic {
        Mean => "Mean",
        Median => "Median",
        Sum => "Sum",
        Count => "Count",
        Min => "Minimum",
        Max => "Maximum",
        GeoMean => "Geometric mean",
        Percentile => "Percentile",
    }
}

/// A statistic as a plot works it out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownStatistic {
    pub statistic: BarStatistic,
    /// Which percentile, for one.
    pub percentile: Percentile,
    /// Leave readings at or below zero out of a geometric mean, rather than
    /// show none.
    pub skip_nonpositive: bool,
}

impl ShownStatistic {
    /// `Mean`, `95th percentile`.
    pub fn label(self) -> String {
        match self.statistic {
            BarStatistic::Percentile => self.percentile.label(),
            statistic => statistic.label().to_owned(),
        }
    }
}

choice! {
    /// How a bar plot shows each category's statistic.
    BarStyle {
        Bars => "Bars",
        Points => "Points",
    }
}

choice! {
    /// The order of a timeline's rows, from the top.
    RowOrder {
        Name => "By name",
        Start => "By first reading",
    }
}

choice! {
    /// The order of a bar plot's categories.
    BarOrder {
        Categories => "Category order",
        Rising => "By value, rising",
        Falling => "By value, falling",
    }
}

choice! {
    /// The bold line over a paired plot's pairs, through their mean, median
    /// or geometric mean at each condition.
    PairSummary {
        Mean => "Mean",
        Median => "Median",
        GeoMean => "Geometric mean",
        None => "None",
    }
}

choice! {
    /// Error bars on bars that show means. Around a geometric mean they are
    /// those of the mean of the logarithms, turned back: it divided and
    /// multiplied by the geometric standard deviation, and so on.
    ErrorBars {
        None => "None",
        Sd => "Standard deviation",
        Se => "Standard error",
        Ci95 => "95% confidence interval",
    }
}

choice! {
    /// A shaded band around each line, from columns an aggregation adds next
    /// to the line's statistic: around a mean, `_std`, `_se`, or `_ci95_low`
    /// and `_ci95_high`; around a median, `_q1` and `_q3`; around a geometric
    /// mean, `_geosd`, or `_geoci95_low` and `_geoci95_high`.
    ErrorBand {
        None => "None",
        Sd => "± standard deviation",
        Se => "± standard error",
        Ci => "Confidence interval",
        Iqr => "Interquartile range",
    }
}

choice! {
    /// A straight line fitted to each group's scatter points. Deming's
    /// allows for errors in both X and Y, and needs `error_ratio`.
    ScatterFit {
        None => "None",
        Linear => "Least squares",
        Origin => "Least squares through zero",
        Deming => "Deming: errors in both X and Y",
    }
}

choice! {
    /// What a scatter plot's axes show.
    ScatterView {
        Values => "Y against X",
        Agreement => "Bland–Altman: Y − X against their mean",
    }
}

choice! {
    /// How a scatter plot shows its points.
    ScatterMarks {
        Points => "Each point",
        Density => "Density: points in each cell",
    }
}

/// The share of points, in percent, that a trend goes by until set: two
/// thirds, as in R.
const TREND_SPAN: u32 = 67;

fn is_default_span(span: &u32) -> bool {
    *span == TREND_SPAN
}

fn is_default_cells(cells: &u32) -> bool {
    *cells == DENSITY_CELLS
}

/// How many density cells span the points each way, until set.
const DENSITY_CELLS: u32 = 50;

fn is_default_choice<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_bins(view: &HistogramView) -> bool {
    *view == HistogramView::Bins
}

/// Settings for the marks of each plot type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotComponents {
    /// Scatter marker radius in reference pixels.
    pub marker_size: u32,
    /// Scatter marker opacity, in percent.
    pub marker_opacity: u32,
    /// How many bins a histogram has.
    pub bins: u32,
    /// Bins, or for each group the share of readings above each value.
    #[serde(skip_serializing_if = "is_bins")]
    pub histogram_view: HistogramView,
    pub histogram: HistogramLayout,
    pub scale: HistogramScale,
    pub basis: HistogramBasis,
    pub statistic: BarStatistic,
    /// Which percentile the bars, pairs or cells show, where they show one.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub percentile: Percentile,
    /// Leave readings at or below zero out of geometric means, which are
    /// otherwise not shown where there are any. Leaving them out raises
    /// the mean.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_nonpositive: bool,
    pub error_bars: ErrorBars,
    /// Stack a bar plot's groups rather than set them side by side.
    pub stacked_bars: bool,
    /// Bars, or a point with its error bar for each category.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub bar_style: BarStyle,
    /// Categories down the Y axis, with values along X: the bar plot on its
    /// side. Value limits, the value axis's log scale and reference lines
    /// at values turn with it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub horizontal: bool,
    /// The order of a bar plot's categories, or an estimates plot's rows,
    /// whose own order is the table's.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub bar_order: BarOrder,
    /// A paired plot's summary line across its pairs.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub pair_summary: PairSummary,
    /// How an events plot finds its events and draws them.
    #[serde(skip_serializing_if = "is_default_events")]
    pub events: EventSettings,
    /// Draw readings beyond the whiskers, which reach 1.5 times the
    /// interquartile range past the box.
    pub outliers: bool,
    /// Mark each box's mean.
    pub means: bool,
    /// Draw each box as a violin: the shape of its readings' distribution,
    /// a kernel density estimate, around a slim box.
    pub violin: bool,
    /// Draw each value over its box or bar, spread sideways where there are
    /// many alike.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub show_points: bool,
    /// Write how many values each box or bar is of, under its category.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub show_counts: bool,
    /// What a bar plot of rows shows of them.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub row_share: RowShare,
    /// Put an estimates plot's rows along X, with values up Y, rather than
    /// down the plot.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub upright_estimates: bool,
    /// Draw a dashed line where an estimate would mean no effect.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub no_effect: NoEffect,
    /// Write each estimate and its interval beside its row, such as
    /// `1.23 (0.98, 1.54)`.
    #[serde(skip_serializing_if = "is_true")]
    pub write_estimates: bool,
    /// Decimals of the written estimates; None to suit their intervals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_decimals: Option<u32>,
    /// Shaded band around each line.
    pub band: ErrorBand,
    /// Band opacity, in percent.
    pub band_opacity: u32,
    /// Leave out line values with no neighbour within the expected interval,
    /// as Matplotlib's plain line style does, rather than marking each with a
    /// dot.
    pub hide_isolated: bool,
    /// Scatter points as they are, or as a Bland–Altman plot of agreement.
    pub scatter_view: ScatterView,
    /// The order of a timeline's rows.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub row_order: RowOrder,
    /// Give each day of a timeline a row of its own, over the hours 0 to 24.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub day_rows: bool,
    /// Each scatter point, or how many fall in each cell of a grid, for
    /// plots with too many to tell apart.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub scatter_marks: ScatterMarks,
    /// How many density cells span the points, across and up.
    #[serde(skip_serializing_if = "is_default_cells")]
    pub density_cells: u32,
    /// Colour density cells by the logarithm of their counts, which tells
    /// sparse cells apart where a few hold most points.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub log_density: bool,
    /// The line where Y equals X, or where the difference is zero in a
    /// Bland–Altman plot.
    pub identity_line: bool,
    pub fit: ScatterFit,
    /// For a Deming fit, the variance of Y's measurement errors divided by
    /// that of X's: 1 where both are equally noisy. Only the user knows it:
    /// ask, never assume one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_ratio: String,
    /// Shade the 95% confidence band of each fitted line, and write its
    /// slope's and intercept's intervals with the equation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fit_band: bool,
    /// Draw a smooth trend (LOWESS) through each group's points.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trend: bool,
    /// What percentage of the points each part of the trend goes by: more
    /// for a smoother one.
    #[serde(skip_serializing_if = "is_default_span")]
    pub trend_span: u32,
    /// Write each fit's equation, R² and count in the plot.
    pub fit_summary: bool,
    /// Write each group's bias, mean absolute error and root mean square
    /// error of Y − X in the plot, such as a sensor against a reference.
    pub error_metrics: bool,
    /// What each heatmap cell's colour shows of the readings in it.
    pub cell_statistic: BarStatistic,
    pub colormap: Colormap,
    /// Colour scale limits; empty for the cells' own range.
    pub color_min: String,
    pub color_max: String,
    /// Write each cell's value in it, where it fits.
    pub cell_values: bool,
    /// Outline the heatmap cells whose value is below this; empty for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cell_below: String,
    /// How a map shows its readings.
    pub map_marks: MapMarks,
    /// A map grid's cell size in metres; empty for about 40 cells across.
    pub map_cell: String,
    /// Draw a scale bar and a north arrow on maps.
    pub map_scale_bar: bool,
    /// Boundaries, roads and sites drawn beneath a map's readings. Loaded
    /// from files in the app, so not offered to assistants.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub map_overlays: Vec<crate::map_overlay::MapOverlay>,
    /// An image beneath a map's gridlines, overlays and readings. Loaded
    /// or fetched in the app, so not offered to assistants.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub map_background: Option<crate::map_background::MapBackground>,
    /// Box and bar categories, by the name the axis shows, in the order
    /// they are drawn; categories not listed follow in their own order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub category_order: Vec<String>,
    /// Box and bar categories left out of the plot, by the name the axis
    /// shows.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_categories: BTreeSet<String>,
}

impl Default for PlotComponents {
    fn default() -> Self {
        Self {
            marker_size: 3,
            marker_opacity: 80,
            bins: 20,
            histogram_view: HistogramView::default(),
            histogram: HistogramLayout::default(),
            scale: HistogramScale::default(),
            basis: HistogramBasis::default(),
            statistic: BarStatistic::default(),
            percentile: Percentile::default(),
            skip_nonpositive: false,
            error_bars: ErrorBars::default(),
            stacked_bars: false,
            bar_style: BarStyle::default(),
            horizontal: false,
            bar_order: BarOrder::default(),
            pair_summary: PairSummary::default(),
            events: EventSettings::default(),
            outliers: true,
            means: false,
            violin: false,
            show_points: false,
            show_counts: false,
            row_share: RowShare::default(),
            upright_estimates: false,
            no_effect: NoEffect::default(),
            write_estimates: true,
            estimate_decimals: None,
            band: ErrorBand::default(),
            band_opacity: 20,
            hide_isolated: false,
            scatter_view: ScatterView::default(),
            row_order: RowOrder::default(),
            day_rows: false,
            scatter_marks: ScatterMarks::default(),
            density_cells: DENSITY_CELLS,
            log_density: false,
            identity_line: false,
            fit: ScatterFit::default(),
            error_ratio: String::new(),
            fit_band: false,
            trend: false,
            trend_span: TREND_SPAN,
            fit_summary: true,
            error_metrics: false,
            cell_statistic: BarStatistic::default(),
            colormap: Colormap::default(),
            color_min: String::new(),
            color_max: String::new(),
            cell_below: String::new(),
            map_marks: MapMarks::default(),
            map_cell: String::new(),
            map_scale_bar: true,
            map_overlays: Vec::new(),
            map_background: None,
            cell_values: false,
            category_order: Vec::new(),
            hidden_categories: BTreeSet::new(),
        }
    }
}

impl PlotComponents {
    pub const MARKER_SIZE: std::ops::RangeInclusive<u32> = 1..=20;
    pub const OPACITY: std::ops::RangeInclusive<u32> = 5..=100;
    pub const BINS: std::ops::RangeInclusive<u32> = 1..=500;
    pub const DENSITY_CELLS: std::ops::RangeInclusive<u32> = 5..=200;
    pub const TREND_SPANS: std::ops::RangeInclusive<u32> = 5..=100;
    pub const DECIMALS: std::ops::RangeInclusive<u32> = 0..=6;

    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            Self::MARKER_SIZE.contains(&self.marker_size),
            "Marker size must be between 1 and 20"
        );
        anyhow::ensure!(
            Self::OPACITY.contains(&self.marker_opacity),
            "Marker opacity must be between 5 and 100 percent"
        );
        anyhow::ensure!(
            Self::BINS.contains(&self.bins),
            "Histograms take between 1 and 500 bins"
        );
        anyhow::ensure!(
            Self::OPACITY.contains(&self.band_opacity),
            "Band opacity must be between 5 and 100 percent"
        );
        anyhow::ensure!(
            self.estimate_decimals
                .is_none_or(|decimals| Self::DECIMALS.contains(&decimals)),
            "Estimates are written with 0 to 6 decimals"
        );
        anyhow::ensure!(
            Self::DENSITY_CELLS.contains(&self.density_cells),
            "Density cells must be between 5 and 200 across"
        );
        anyhow::ensure!(
            Self::TREND_SPANS.contains(&self.trend_span),
            "The trend's span must be between 5 and 100% of the points"
        );
        if self.fit == ScatterFit::Deming {
            self.error_ratio()?;
            anyhow::ensure!(
                self.scatter_view != ScatterView::Agreement,
                "A Deming fit is of Y against X. For the Bland–Altman view, choose least \
                 squares or no line."
            );
        }
        // Only the plot knows whether its colours are times.
        self.color_limits(false)
            .or_else(|error| self.color_limits(true).map_err(|_| error))?;
        self.cell_below()?;
        self.events.validate()?;
        Ok(())
    }

    /// The typed ends of the colour scale, as dates where it shows times.
    pub fn color_limits(&self, time: bool) -> anyhow::Result<Limits> {
        PlotAxes::limits("Colour", &self.color_min, &self.color_max, time)
    }

    /// Whether a scatter plot coloured by value also draws lines in its
    /// groups' colours, for which it keeps its legend. `series` is how many
    /// each panel has.
    pub fn draws_group_lines(
        &self,
        plot_type: PlotType,
        mut series: impl Iterator<Item = usize>,
    ) -> bool {
        plot_type == PlotType::Scatter
            && (self.fit != ScatterFit::None
                || self.trend
                || self.scatter_view == ScatterView::Agreement)
            && series.any(|series| series > 1)
    }

    /// Whether a plot of this type shows how dense its points are.
    pub fn shows_density(&self, plot_type: PlotType) -> bool {
        plot_type == PlotType::Scatter && self.scatter_marks == ScatterMarks::Density
    }

    /// The value below which heatmap cells are outlined, if any.
    pub fn cell_below(&self) -> anyhow::Result<Option<f64>> {
        let text = self.cell_below.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let value: f64 = text
            .parse()
            .map_err(|_| anyhow::anyhow!("'{text}' is not a number to mark cells below"))?;
        anyhow::ensure!(value.is_finite(), "Mark cells below a finite number");
        Ok(Some(value))
    }

    /// The typed ratio of the variances of Y's and X's errors, which a
    /// Deming fit cannot do without.
    pub fn error_ratio(&self) -> anyhow::Result<f64> {
        let text = self.error_ratio.trim();
        anyhow::ensure!(
            !text.is_empty(),
            "A Deming fit needs the ratio of the error variances, Y ÷ X: 1 if both are \
             equally noisy"
        );
        text.parse()
            .ok()
            .filter(|ratio: &f64| ratio.is_finite() && *ratio > 0.0)
            .ok_or_else(|| {
                anyhow::anyhow!("The error variance ratio '{text}' is not a number above zero")
            })
    }

    /// Error bars apply to unstacked bars of means.
    pub fn shows_error_bars(&self) -> bool {
        self.error_bars != ErrorBars::None && self.takes_error_bars()
    }

    /// Whether bars of this statistic, as they are set out, can have error
    /// bars.
    pub fn takes_error_bars(&self) -> bool {
        matches!(self.statistic, BarStatistic::Mean | BarStatistic::GeoMean) && !self.stacks_bars()
    }

    /// Whether values can be drawn over the marks: on boxes, and on bars
    /// side by side that show something among their values, not a sum or
    /// count.
    pub fn takes_points(&self, plot_type: PlotType) -> bool {
        match plot_type {
            PlotType::Box => true,
            PlotType::Bar => {
                !self.stacks_bars()
                    && !matches!(self.statistic, BarStatistic::Sum | BarStatistic::Count)
            }
            _ => false,
        }
    }

    /// Whether each value is drawn over its box or bar.
    pub fn draws_points(&self, plot_type: PlotType) -> bool {
        self.show_points && self.takes_points(plot_type)
    }

    /// `statistic` as this plot works it out.
    fn shown_as(&self, statistic: BarStatistic) -> ShownStatistic {
        ShownStatistic {
            statistic,
            percentile: self.percentile,
            skip_nonpositive: self.skip_nonpositive,
        }
    }

    /// What each bar shows, or each pair at a condition.
    pub fn shown(&self) -> ShownStatistic {
        self.shown_as(self.statistic)
    }

    /// What each cell of a heatmap or a map's grid shows.
    pub fn cell_shown(&self) -> ShownStatistic {
        self.shown_as(self.cell_statistic)
    }

    /// What a paired plot's summary line runs through, if it has one.
    pub fn pair_shown(&self) -> Option<ShownStatistic> {
        Some(self.shown_as(match self.pair_summary {
            PairSummary::Mean => BarStatistic::Mean,
            PairSummary::Median => BarStatistic::Median,
            PairSummary::GeoMean => BarStatistic::GeoMean,
            PairSummary::None => return None,
        }))
    }

    /// Whether a plot of `plot_type` shows a geometric mean, which readings
    /// at or below zero have no part in.
    pub fn shows_geometric_mean(&self, plot_type: PlotType) -> bool {
        match plot_type {
            PlotType::Bar => self.statistic == BarStatistic::GeoMean,
            PlotType::Paired => {
                self.statistic == BarStatistic::GeoMean || self.pair_summary == PairSummary::GeoMean
            }
            PlotType::Heatmap => self.cell_statistic == BarStatistic::GeoMean,
            PlotType::Map => {
                self.map_marks == MapMarks::Grid && self.cell_statistic == BarStatistic::GeoMean
            }
            PlotType::Events => self.events.summary == PairSummary::GeoMean,
            PlotType::Line
            | PlotType::Box
            | PlotType::Scatter
            | PlotType::Histogram
            | PlotType::Estimates
            | PlotType::Timeline => false,
        }
    }

    /// Whether groups' bars stack: points never do.
    pub fn stacks_bars(&self) -> bool {
        self.stacked_bars && self.bar_style == BarStyle::Bars
    }

    /// Whether a bar plot of rows shows 95% intervals: of shares, in bars
    /// side by side. They are Wilson's.
    pub fn shows_share_intervals(&self) -> bool {
        self.error_bars == ErrorBars::Ci95 && self.takes_share_intervals()
    }

    /// Whether a bar plot of rows can show them as it is set out.
    pub fn takes_share_intervals(&self) -> bool {
        self.row_share != RowShare::Count && !self.stacks_rows()
    }

    /// Whether a bar plot of rows is set to stack its groups.
    pub fn stacks_rows(&self) -> bool {
        self.stacks_bars() && self.row_share.stacks()
    }

    /// Whether a plot type lies on its side: bar plots set horizontal, and
    /// estimates unless set upright.
    pub fn lies_horizontal(&self, plot_type: PlotType) -> bool {
        match plot_type {
            PlotType::Bar => self.horizontal,
            PlotType::Estimates => !self.upright_estimates,
            _ => false,
        }
    }

    /// Whether a plot type draws a point with its interval in each category:
    /// bar plots set to points, and estimates.
    pub fn draws_estimates(&self, plot_type: PlotType) -> bool {
        match plot_type {
            PlotType::Bar => self.bar_style == BarStyle::Points,
            PlotType::Estimates => true,
            _ => false,
        }
    }
}

/// Numbers, whole numbers, and durations (drawn in hours).
pub fn numerical(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Number | FieldKind::Record | FieldKind::Duration
    )
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LegendPosition {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl LegendPosition {
    pub const ALL: [Self; 8] = [
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Bottom,
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::TopLeft => "Top-left",
            Self::TopRight => "Top-right",
            Self::BottomLeft => "Bottom-left",
            Self::BottomRight => "Bottom-right",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlotLegend {
    /// Whether the legend shows.
    pub show: bool,
    pub position: LegendPosition,
    /// Inside the plot area rather than beside it.
    pub inside: bool,
    /// How many columns of entries.
    pub columns: u32,
}

impl Default for PlotLegend {
    fn default() -> Self {
        Self {
            show: true,
            position: LegendPosition::default(),
            inside: false,
            columns: 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlotGeneral {
    pub plot_type: PlotType,
    /// The X axis: time or a number for line, scatter and events plots; the
    /// category columns of box and bar plots; the columns that name an
    /// estimates plot's rows, which stand down its side; a heatmap's columns; a paired
    /// plot's conditions; a map's longitude. Histograms leave it unused.
    #[serde(default, deserialize_with = "axis_columns")]
    pub x: Vec<String>,
    /// The numeric columns plotted: each gets its own line, box, bar or
    /// histogram. A heatmap's coloured values; a map's latitude; an
    /// estimates plot's one column of estimates.
    #[serde(default, deserialize_with = "axis_columns")]
    pub y: Vec<String>,
    /// A heatmap's row column (its Y axis), or a paired plot's pairs (one
    /// line each); `y` holds the values. Or a timeline's rows, named by any
    /// number of columns.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub rows: Vec<String>,
    /// An events plot's marker column, whose changes start events.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub marker: Vec<String>,
    /// Bar plots only: show how many table rows there are in each category
    /// and group, or their share as `row_share` sets, such as the share of
    /// households using each fuel. Needs no `y`; `x` and the groups can be
    /// of any kind.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub count_rows: bool,
    /// Where rows are counted: a category or grouping column whose cells can
    /// hold several answers, such as `firewood lpg`, which count under each.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub answers_in: Vec<String>,
    /// What stands between them.
    #[serde(default, skip_serializing_if = "is_default_choice")]
    pub answer_separator: AnswerSeparator,
    /// Where rows are counted: show blank categories and groups as `No
    /// answer` rather than leave their rows out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_answer: bool,
    /// What a box, bar or histogram plot takes one value of, such as a
    /// household: the mean of its readings in each category and group. Empty
    /// to plot every reading. Where rows are counted, what counts once in
    /// each category and group, however many rows it has.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub unit: Vec<String>,
    /// The columns of an estimates plot's interval ends, such as
    /// `pm_ci95_low` and `pm_ci95_high`. Both, or neither for points alone.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub low: Vec<String>,
    /// See `low`.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub high: Vec<String>,
    /// A map's colour column: its values colour points, tracks and grid
    /// cells. Empty to colour by group.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub color: Vec<String>,
    /// A scatter plot's colour column: its numbers or times colour the
    /// points. Empty to colour by group.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub point_color: Vec<String>,
    /// A timeline's column of states: text, yes or no, or a few codes.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub state: Vec<String>,
    /// In a timeline, the column that names what each reading is from, such as
    /// a monitor, where one file holds several. Empty to go by identifier, or
    /// by file.
    #[serde(
        default,
        deserialize_with = "axis_columns",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub monitor: Vec<String>,
    /// In a timeline, how many minutes a source can be silent before the
    /// time is left blank. None for twice its usual time between readings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_minutes: Option<u32>,
}

impl PlotGeneral {
    /// How long a timeline's silence can be set to, up to 30 days.
    pub const GAP_MINUTES: std::ops::RangeInclusive<u32> = 1..=43_200;

    /// The column whose values colour a scatter plot's points.
    pub fn point_color(&self) -> Option<&String> {
        (self.plot_type == PlotType::Scatter)
            .then(|| self.point_color.first())
            .flatten()
    }

    /// The column whose values each count once, where this type of plot
    /// takes one.
    pub fn unit(&self) -> Option<&String> {
        self.plot_type
            .takes_units()
            .then(|| self.unit.first())
            .flatten()
    }

    /// Whether the plot counts rows rather than show values of `y`.
    pub fn counts_rows(&self) -> bool {
        self.count_rows && self.plot_type == PlotType::Bar
    }

    /// Whether there is anything to plot: a plot not yet set up has no `y`.
    pub fn is_set(&self) -> bool {
        match self.plot_type {
            PlotType::Timeline => !self.state.is_empty(),
            _ => !self.y.is_empty() || self.counts_rows(),
        }
    }

    /// Whether X takes a column of this kind.
    pub fn allows_x(&self, kind: FieldKind) -> bool {
        self.counts_rows() || self.plot_type.allows_x(kind)
    }

    /// An estimates plot's columns of interval ends, low then high.
    pub fn interval(&self) -> impl Iterator<Item = &String> {
        let estimates = self.plot_type == PlotType::Estimates;
        self.low.iter().chain(&self.high).filter(move |_| estimates)
    }
}

/// The usual names R's and Python's tables give the low and high ends of an
/// interval, in lower case.
const INTERVAL_NAMES: [(&str, &str); 15] = [
    ("ci_low", "ci_high"),
    ("ci_lower", "ci_upper"),
    ("ci.lower", "ci.upper"),
    ("ci.lb", "ci.ub"),
    ("conf.low", "conf.high"),
    ("conf_low", "conf_high"),
    ("lower.cl", "upper.cl"),
    ("asymp.lcl", "asymp.ucl"),
    ("lower_ci", "upper_ci"),
    ("lci", "uci"),
    ("lcl", "ucl"),
    ("2.5 %", "97.5 %"),
    ("[0.025", "0.975]"),
    ("lower", "upper"),
    ("low", "high"),
];

/// The columns that hold the ends of `estimate`'s interval, by their names:
/// those Aggregate makes beside a mean or geometric mean, or a pair such as
/// `conf.low` and `conf.high`, alone or beginning as the estimate does.
pub fn interval_of(estimate: &str, columns: &[String]) -> Option<(String, String)> {
    let estimate = estimate.to_lowercase();
    let lower: Vec<String> = columns.iter().map(|name| name.to_lowercase()).collect();
    let own = |low: usize, high: usize| Some((columns[low].clone(), columns[high].clone()));
    // Aggregate's, which say their level: `pm_ci95_low` is of `pm_mean`, and
    // `pm_geoci95_low` of `pm_geomean`.
    for (statistic, interval) in [("_geomean", "_geoci"), ("_mean", "_ci")] {
        let Some(field) = estimate.strip_suffix(statistic) else {
            continue;
        };
        let start = format!("{field}{interval}");
        for (low, name) in lower.iter().enumerate() {
            let level = name
                .strip_prefix(start.as_str())
                .and_then(|rest| rest.strip_suffix("_low"))
                .filter(|level| level.parse::<f64>().is_ok());
            let high = level.and_then(|level| {
                let high = format!("{start}{level}_high");
                lower.iter().position(|other| *other == high)
            });
            if let Some(high) = high {
                return own(low, high);
            }
        }
    }
    let mut best: Option<(usize, usize, usize)> = None;
    for (low_name, high_name) in INTERVAL_NAMES {
        for (low, name) in lower.iter().enumerate() {
            let Some(before) = name.strip_suffix(low_name) else {
                continue;
            };
            let Some(high) = lower
                .iter()
                .position(|other| other.strip_suffix(high_name) == Some(before))
            else {
                continue;
            };
            // What comes before must be a part of its own, so that "flow" is
            // not the low end of anything, and the estimate's beginning.
            let stem = before.trim_end_matches(|letter: char| !letter.is_alphanumeric());
            let whole = before.is_empty() || stem.len() < before.len();
            let longer = best.is_none_or(|(length, _, _)| before.len() > length);
            if whole && longer && estimate.starts_with(stem) {
                best = Some((before.len(), low, high));
            }
        }
    }
    best.and_then(|(_, low, high)| own(low, high))
}

fn axis_columns<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SavedAxis {
        Single(String),
        Multiple(Vec<String>),
    }

    let columns = match Option::<SavedAxis>::deserialize(deserializer)? {
        Some(SavedAxis::Single(column)) => vec![column],
        Some(SavedAxis::Multiple(columns)) => columns,
        None => Vec::new(),
    };
    let mut seen = BTreeSet::new();
    Ok(columns
        .into_iter()
        .filter(|name| !name.is_empty() && seen.insert(name.clone()))
        .collect())
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PlotFont {
    #[default]
    DejaVuSans,
    Ubuntu,
    Hack,
    Helvetica,
    Arial,
}

impl PlotFont {
    pub const ALL: [Self; 5] = [
        Self::DejaVuSans,
        Self::Ubuntu,
        Self::Hack,
        Self::Helvetica,
        Self::Arial,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DejaVuSans => "DejaVu Sans",
            Self::Ubuntu => "Ubuntu Light",
            Self::Hack => "Hack Regular",
            Self::Helvetica => "Helvetica",
            Self::Arial => "Arial",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotVisual {
    /// The canvas's size in reference pixels, of which an inch has 96: 340
    /// is 90 mm.
    pub width: u32,
    pub height: u32,
    /// The unit the form shows the size in; the size itself is in pixels.
    #[serde(skip_serializing_if = "is_default_choice")]
    pub size_unit: SizeUnit,
    /// The resolution of a PNG export.
    pub dpi: u32,
    pub resize_preview: bool,
    /// Short date labels with the shared date under the end of the axis, as
    /// Matplotlib's concise date formatter draws them. Off, each label names
    /// the whole date and time.
    pub concise_dates: bool,
    /// With concise labels, draw the shared date under the right end of the
    /// axis, as `ConciseDateFormatter`'s `show_offset` does. Ticks and labels
    /// are the same either way.
    pub date_offset: bool,
    pub font: PlotFont,
    pub axis_label_size: u32,
    pub tick_label_size: u32,
    pub legend_size: u32,
}

impl Default for PlotVisual {
    fn default() -> Self {
        Self {
            width: 614,
            height: 461,
            size_unit: SizeUnit::default(),
            dpi: 100,
            resize_preview: true,
            concise_dates: true,
            date_offset: true,
            font: PlotFont::default(),
            axis_label_size: 13,
            tick_label_size: 13,
            legend_size: 13,
        }
    }
}

choice! {
    /// The unit a canvas size is given in.
    SizeUnit { Pixels => "pixels", Millimetres => "mm", Inches => "inches" }
}

impl SizeUnit {
    /// How many of these a reference pixel is.
    pub fn per_pixel(self) -> f64 {
        let inch = f64::from(PlotVisual::REFERENCE_DPI);
        match self {
            Self::Pixels => 1.0,
            Self::Millimetres => 25.4 / inch,
            Self::Inches => 1.0 / inch,
        }
    }
}

impl PlotVisual {
    pub const WIDTH: std::ops::RangeInclusive<u32> = 200..=2400;
    pub const HEIGHT: std::ops::RangeInclusive<u32> = 160..=1600;
    pub const DPI: std::ops::RangeInclusive<u32> = 72..=600;
    pub const TEXT_SIZE: std::ops::RangeInclusive<u32> = 8..=40;
    pub const REFERENCE_DPI: u32 = 96;
    /// A PNG's longest side, in pixels: 180 mm at 600 DPI is 4252.
    pub const MAX_BITMAP_SIDE: u32 = 8192;

    pub fn scaled(&self, pixels: u32) -> u32 {
        ((u64::from(pixels) * u64::from(self.dpi) + 48) / u64::from(Self::REFERENCE_DPI)) as u32
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            Self::WIDTH.contains(&self.width)
                && Self::HEIGHT.contains(&self.height)
                && Self::DPI.contains(&self.dpi),
            "Canvas width, height, or DPI is out of range"
        );
        anyhow::ensure!(
            self.scaled(self.width).max(self.scaled(self.height)) <= Self::MAX_BITMAP_SIDE,
            "Reduce the canvas size or DPI to fit within {} pixels per side",
            Self::MAX_BITMAP_SIDE
        );
        anyhow::ensure!(
            [self.axis_label_size, self.tick_label_size, self.legend_size]
                .iter()
                .all(|size| Self::TEXT_SIZE.contains(size)),
            "Text sizes must be between 8 and 40"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotCanvas {
    pub background: [u8; 3],
    pub major_grid: bool,
    pub minor_grid: bool,
}

impl Default for PlotCanvas {
    fn default() -> Self {
        Self {
            background: [255; 3],
            major_grid: true,
            minor_grid: false,
        }
    }
}

/// Axis titles and limits. Empty text keeps the automatic title or limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotAxes {
    /// The axis titles; empty for the column names (with units).
    pub x_title: String,
    pub y_title: String,
    /// Axis limits, written as the axis shows them, such as `0`, `2.5` or
    /// `2026-01-05 12:00`; empty to fit the data.
    pub x_min: String,
    pub x_max: String,
    pub y_min: String,
    pub y_max: String,
    /// Panels share the X (or Y) range of all their data, or each fits its own.
    pub share_x: bool,
    pub share_y: bool,
    /// A logarithmic scale on a numeric axis: values at or below zero are
    /// left out, as Matplotlib masks them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub x_log: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub y_log: bool,
}

impl Default for PlotAxes {
    fn default() -> Self {
        Self {
            x_title: String::new(),
            y_title: String::new(),
            x_min: String::new(),
            x_max: String::new(),
            y_min: String::new(),
            y_max: String::new(),
            share_x: true,
            share_y: true,
            x_log: false,
            y_log: false,
        }
    }
}

/// Parse a typed axis limit: a number, or for time axes a date and time on
/// the table's clock, such as `2026-03-01 06:30`. Times become milliseconds.
fn parse_limit(text: &str, time: bool) -> anyhow::Result<Option<f64>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if !time {
        return text
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("'{text}' is not a number"));
    }
    for format in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(time) = chrono::NaiveDateTime::parse_from_str(text, format) {
            return Ok(Some(time.and_utc().timestamp_millis() as f64));
        }
    }
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map(|date| {
            Some(
                date.and_time(chrono::NaiveTime::MIN)
                    .and_utc()
                    .timestamp_millis() as f64,
            )
        })
        .map_err(|_| anyhow::anyhow!("'{text}' is not a date and time such as 2026-03-01 06:30"))
}

/// Typed limits for one axis, each None where it is automatic.
pub type Limits = (Option<f64>, Option<f64>);

impl PlotAxes {
    /// Whether a plot type's X axis can take a log scale: numbers, not times
    /// or categories.
    pub fn x_log_applies(plot_type: PlotType, time_x: bool) -> bool {
        match plot_type {
            PlotType::Line => !time_x,
            PlotType::Scatter | PlotType::Histogram => true,
            PlotType::Box
            | PlotType::Bar
            | PlotType::Heatmap
            | PlotType::Paired
            | PlotType::Events
            | PlotType::Estimates
            | PlotType::Timeline
            // Maps keep degrees on both axes.
            | PlotType::Map => false,
        }
    }

    /// Whether a plot type's Y axis can take a log scale: all but a
    /// heatmap's rows.
    pub fn y_log_applies(plot_type: PlotType) -> bool {
        !matches!(
            plot_type,
            PlotType::Heatmap | PlotType::Map | PlotType::Timeline
        )
    }

    /// The X limits for a plot type: times for line plots over datetimes
    /// and timelines over datetimes (`time_x`); numbers for other line plots, scatter plots, histograms,
    /// event plots (minutes from each start) and maps (longitude); none for
    /// categories. On a log scale, log10 of the typed values.
    pub fn x_limits(&self, plot_type: PlotType, time_x: bool) -> anyhow::Result<Limits> {
        let time = match plot_type {
            // A timeline of days runs over the hours of the day.
            PlotType::Line | PlotType::Timeline => time_x,
            // Events run over minutes from their start.
            PlotType::Scatter | PlotType::Histogram | PlotType::Events | PlotType::Map => false,
            PlotType::Box
            | PlotType::Bar
            | PlotType::Heatmap
            | PlotType::Paired
            | PlotType::Estimates => return Ok((None, None)),
        };
        let log = self.x_log && Self::x_log_applies(plot_type, time_x);
        Self::logged("X", Self::limits("X", &self.x_min, &self.x_max, time)?, log)
    }

    pub fn y_limits(&self) -> anyhow::Result<Limits> {
        Self::limits("Y", &self.y_min, &self.y_max, false)
    }

    /// The Y limits for a plot type: none for named rows, which show
    /// in full; log10 of the typed values on a log scale.
    pub fn y_limits_for(&self, plot_type: PlotType) -> anyhow::Result<Limits> {
        if matches!(plot_type, PlotType::Heatmap | PlotType::Timeline) {
            return Ok((None, None));
        }
        let log = self.y_log && Self::y_log_applies(plot_type);
        Self::logged("Y", self.y_limits()?, log)
    }

    fn logged(axis: &str, limits: Limits, log: bool) -> anyhow::Result<Limits> {
        if !log {
            return Ok(limits);
        }
        let log10 = |limit: Option<f64>| {
            limit
                .map(|value| {
                    anyhow::ensure!(
                        value > 0.0,
                        "{axis} limits on a log scale must be above zero"
                    );
                    Ok(value.log10())
                })
                .transpose()
        };
        Ok((log10(limits.0)?, log10(limits.1)?))
    }

    fn limits(axis: &str, min: &str, max: &str, time: bool) -> anyhow::Result<Limits> {
        let parse = |text, bound| {
            parse_limit(text, time).map_err(|error| anyhow::anyhow!("{axis} {bound}: {error}"))
        };
        let limits = (parse(min, "minimum")?, parse(max, "maximum")?);
        if let (Some(low), Some(high)) = limits {
            anyhow::ensure!(low < high, "The {axis} minimum must be below the maximum");
        }
        Ok(limits)
    }
}

choice! {
    /// Which way a reference line runs.
    ReferenceAxis {
        Y => "Horizontal, at a Y value",
        X => "Vertical, at an X value",
    }
}

choice! {
    LineStyle { Dashed => "Dashed", Solid => "Solid", Dotted => "Dotted" }
}

/// A line at a fixed value, such as a guideline level, or with a second
/// value a shaded range between the two. Values are typed as axis limits are:
/// numbers, or dates and times on a time X axis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ReferenceLine {
    /// `y` for a horizontal line at a Y value, `x` for a vertical one.
    pub axis: ReferenceAxis,
    /// Where the line is, written as the axis shows it, such as `15`.
    pub value: String,
    /// Empty for a line; a second value for a shaded range.
    pub to: String,
    /// Written beside the line or range in the plot.
    pub label: String,
    /// The colour, as red, green and blue from 0 to 255.
    pub color: [u8; 3],
    pub style: LineStyle,
}

impl Default for ReferenceLine {
    fn default() -> Self {
        Self {
            axis: ReferenceAxis::default(),
            value: String::new(),
            to: String::new(),
            label: String::new(),
            color: [214, 39, 40],
            style: LineStyle::default(),
        }
    }
}

/// Where a reference line or range sits, in plot units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reference {
    Line(f64),
    Range(f64, f64),
}

impl Reference {
    /// The values it covers, low then high.
    pub fn span(self) -> (f64, f64) {
        match self {
            Self::Line(value) => (value, value),
            Self::Range(low, high) => (low, high),
        }
    }
}

impl ReferenceLine {
    /// Where the line sits for a plot type, or None where it does not apply:
    /// vertical lines need a numeric or time X axis, which box and bar plots
    /// lack.
    pub fn resolve(&self, plot_type: PlotType, time_x: bool) -> anyhow::Result<Option<Reference>> {
        if plot_type == PlotType::Heatmap {
            // Heatmap axes hold categories.
            return Ok(None);
        }
        let (axis, time) = match self.axis {
            // Named rows have no values to draw a line at.
            ReferenceAxis::Y if plot_type == PlotType::Timeline => return Ok(None),
            ReferenceAxis::Y => ("Y", false),
            ReferenceAxis::X => match plot_type {
                PlotType::Box
                | PlotType::Bar
                | PlotType::Heatmap
                | PlotType::Paired
                | PlotType::Estimates => return Ok(None),
                PlotType::Line | PlotType::Timeline => ("X", time_x),
                PlotType::Scatter | PlotType::Histogram | PlotType::Events | PlotType::Map => {
                    ("X", false)
                }
            },
        };
        let parse = |text: &str| {
            parse_limit(text, time).map_err(|error| anyhow::anyhow!("{axis} reference: {error}"))
        };
        let value = parse(&self.value)?
            .ok_or_else(|| anyhow::anyhow!("Enter a value for each reference line"))?;
        Ok(Some(match parse(&self.to)? {
            None => Reference::Line(value),
            Some(to) => {
                anyhow::ensure!(to != value, "A reference range needs two different values");
                Reference::Range(value.min(to), value.max(to))
            }
        }))
    }
}

/// Lines and ranges drawn at fixed values on every panel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotReferences {
    /// Every reference line and range of the plot.
    pub lines: Vec<ReferenceLine>,
}

impl PlotReferences {
    /// These lines, with the one where an estimate would mean no effect in
    /// front where the plot shows it.
    pub fn with_no_effect(&self, plot_type: PlotType, no_effect: NoEffect) -> Self {
        let value = match no_effect {
            _ if plot_type != PlotType::Estimates => None,
            NoEffect::None => None,
            NoEffect::Zero => Some("0"),
            NoEffect::One => Some("1"),
        };
        let line = value.map(|value| ReferenceLine {
            value: value.to_owned(),
            color: [128, 128, 128],
            ..ReferenceLine::default()
        });
        Self {
            lines: line.into_iter().chain(self.lines.iter().cloned()).collect(),
        }
    }

    /// Each line's position, for a plot type. Vertical lines are checked
    /// when drawn, as X limits are, because their values depend on the X
    /// axis.
    pub fn resolve(
        &self,
        plot_type: PlotType,
        time_x: bool,
    ) -> anyhow::Result<Vec<(&ReferenceLine, Reference)>> {
        let mut resolved = Vec::new();
        for line in &self.lines {
            if let Some(reference) = line.resolve(plot_type, time_x)? {
                resolved.push((line, reference));
            }
        }
        Ok(resolved)
    }

    fn validate(&self) -> anyhow::Result<()> {
        for line in &self.lines {
            match line.axis {
                // Scatter X values are numbers too, but a time X axis would
                // read dates, so only Y values are checked here.
                ReferenceAxis::Y => {
                    line.resolve(PlotType::Scatter, false)?;
                }
                ReferenceAxis::X => anyhow::ensure!(
                    !line.value.trim().is_empty(),
                    "Enter a value for each reference line"
                ),
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotPanel {
    /// Whether the plot is split into panels.
    pub enabled: bool,
    /// The columns whose values each get a panel, such as `site`.
    #[serde(alias = "variable", deserialize_with = "axis_columns", default)]
    pub variables: Vec<String>,
    /// Panels per row, or None to choose the columns that fit the canvas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// Panels in the order they fill the grid, left to right and then down,
    /// with None for a blank cell. Empty for sorted order and own titles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<Option<PanelRef>>,
    /// Lay the panels out in rows and columns by their variables, or None to
    /// place them one after another. With a grid, `columns` and `order` are
    /// not used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<PanelGrid>,
}

/// Panels in rows and columns: some panel variables run down, the others
/// across. Each combination has its place, empty when it has no data.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PanelGrid {
    /// The panel variables whose values each get a row, such as `arm`. The
    /// other panel variables' values each get a column.
    pub down: Vec<String>,
    /// The columns from left to right, by the values of the variables that
    /// run across. Empty for sorted order and own titles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub column_order: Vec<Option<PanelRef>>,
    /// The rows from top to bottom, by the values of the variables that run
    /// down. Empty for sorted order and own titles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub row_order: Vec<Option<PanelRef>>,
}

/// A panel in a designed order: by its grouping values, with a title of
/// its own if one was typed. Orders saved before panels had values name
/// them by title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum PanelRef {
    Values {
        /// Each panel variable's value, as the table holds it, so a missing
        /// value and the text "Missing" are told apart.
        values: Vec<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Title(String),
}

/// A panel as drawn, for arranging: its grouping values and its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelKey {
    pub values: Vec<serde_json::Value>,
    pub title: String,
}

impl PlotPanel {
    /// The most columns a panel grid can be given.
    pub const MAX_COLUMNS: u32 = 50;

    /// The title typed for a panel, if any.
    pub fn title_for(&self, panel: &PanelKey) -> Option<&str> {
        typed_title(&self.order, panel)
    }
}

/// The title typed for a panel in a designed order, if any: by its values,
/// or by its group in a heatmap design saved before panels were known by
/// their measurement.
pub fn typed_title<'a>(order: &'a [Option<PanelRef>], panel: &PanelKey) -> Option<&'a str> {
    let title = |by_group: bool| {
        order
            .iter()
            .flatten()
            .find_map(|reference| match reference {
                PanelRef::Values { values, title }
                    if if by_group {
                        reference.names_group_of(panel)
                    } else {
                        *values == panel.values
                    } =>
                {
                    title.as_deref()
                }
                _ => None,
            })
    };
    title(false).or_else(|| title(true))
}

impl PanelRef {
    /// Whether this names the panel: by its values, or by an older title.
    pub fn names(&self, panel: &PanelKey) -> bool {
        match self {
            Self::Values { values, .. } => *values == panel.values,
            Self::Title(title) => *title == panel.title,
        }
    }

    /// Whether this names the panel's group in a heatmap design saved before
    /// heatmap panels were known by their measurement as well: the panel's
    /// values are this entry's, then the measurement.
    pub fn names_group_of(&self, panel: &PanelKey) -> bool {
        match (self, panel.values.split_last()) {
            (Self::Values { values, .. }, Some((last, group))) => {
                values.as_slice() == group
                    && last
                        .as_object()
                        .is_some_and(|last| last.len() == 1 && last.contains_key("measurement"))
            }
            _ => false,
        }
    }

    /// Whether this names the panel, as [`Self::names`] or by its group.
    pub fn names_any(&self, panel: &PanelKey) -> bool {
        self.names(panel) || self.names_group_of(panel)
    }
}

/// The grid cells of `panels` (in their sorted order), in `order`: each cell
/// holds a panel's index, or None when blank. Panels are found by their
/// values, or by title in older orders. Panels the order names but the plot
/// lacks are skipped, those it does not name follow in sorted order, and
/// blank cells at the end are dropped. An entry of a heatmap design saved
/// before panels were known by their measurement places its group's
/// panels together, in sorted order.
pub fn arrange_panels(panels: &[PanelKey], order: &[Option<PanelRef>]) -> Vec<Option<usize>> {
    let mut placed = vec![false; panels.len()];
    let mut cells = Vec::with_capacity(panels.len());
    for entry in order {
        match entry {
            None => cells.push(None),
            Some(reference) => {
                if let Some(index) = (0..panels.len())
                    .find(|&index| !placed[index] && reference.names(&panels[index]))
                {
                    placed[index] = true;
                    cells.push(Some(index));
                } else {
                    for index in 0..panels.len() {
                        if !placed[index] && reference.names_group_of(&panels[index]) {
                            placed[index] = true;
                            cells.push(Some(index));
                        }
                    }
                }
            }
        }
    }
    cells.extend((0..panels.len()).filter(|&index| !placed[index]).map(Some));
    while cells.last() == Some(&None) {
        cells.pop();
    }
    cells
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct PlotSettings {
    pub general: PlotGeneral,
    pub groups: BTreeSet<String>,
    pub legend: PlotLegend,
    pub visual: PlotVisual,
    pub canvas: PlotCanvas,
    pub panel: PlotPanel,
    pub components: PlotComponents,
    pub axes: PlotAxes,
    pub references: PlotReferences,
    pub notes: PlotNotes,
    pub style: crate::plot_style::PlotStyle,
}

impl PlotSettings {
    pub fn panel_variables(&self) -> impl Iterator<Item = &String> {
        self.panel
            .variables
            .iter()
            .filter(|field| self.panel.enabled && self.groups.contains(*field))
    }

    /// The panels' rows and columns, where some panel variable runs down.
    pub fn panel_grid(&self) -> Option<&PanelGrid> {
        self.panel.grid.as_ref().filter(|grid| {
            self.panel_variables()
                .any(|field| grid.down.contains(field))
        })
    }
}

/// A plot's look, kept under a name to give other plots and figures the
/// same look: its style, without the words that belong to one plot, its
/// canvas, and its size, resolution and text sizes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StylePreset {
    pub style: crate::plot_style::PlotStyle,
    pub visual: PlotVisual,
    pub canvas: PlotCanvas,
}

impl StylePreset {
    /// The look of a plot or figure with this style, visual and canvas.
    pub fn new(
        style: &crate::plot_style::PlotStyle,
        visual: &PlotVisual,
        canvas: &PlotCanvas,
    ) -> Self {
        Self {
            style: style.without_words(),
            visual: visual.clone(),
            canvas: canvas.clone(),
        }
    }

    /// `style` with this look, keeping its own words: titles, tick label
    /// wording, and each series' own settings and order.
    pub fn style_over(&self, style: &crate::plot_style::PlotStyle) -> crate::plot_style::PlotStyle {
        self.style.with_words_of(style)
    }

    /// `visual` with this look's fonts, text sizes and date labelling, and
    /// with its size and resolution when `size` is set. Whether the
    /// preview resizes stays the plot's own.
    pub fn visual_over(&self, visual: &PlotVisual, size: bool) -> PlotVisual {
        let mut look = PlotVisual {
            resize_preview: visual.resize_preview,
            ..self.visual.clone()
        };
        if !size {
            look.width = visual.width;
            look.height = visual.height;
            look.size_unit = visual.size_unit;
            look.dpi = visual.dpi;
        }
        look
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        self.visual.validate()?;
        self.style.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "section", rename_all = "snake_case")]
pub enum PlotEdit {
    /// The plot type and the columns on its axes.
    General { settings: PlotGeneral },
    /// The columns whose values split the readings into groups, each with
    /// its own line, box, bar or colour, such as `site`.
    Grouping { columns: BTreeSet<String> },
    /// Whether and where the legend shows.
    Legend { settings: PlotLegend },
    /// Line, marker and fill details.
    Visual { settings: PlotVisual },
    /// The figure's size, resolution, title and grid.
    Canvas { settings: PlotCanvas },
    /// Small multiples: one panel for each value of the panel columns.
    Panel { settings: PlotPanel },
    /// What each plot type shows: statistics, error bars, bins, fits, map
    /// marks and the like. Settings left out take their defaults.
    Components { settings: Box<PlotComponents> },
    /// Axis titles, limits, log scales and shared axes.
    Axes { settings: PlotAxes },
    /// Reference lines, such as a guideline level.
    References { settings: PlotReferences },
    /// Text written on the plot, with arrows to positions in the data.
    /// `settings` holds every note, those there already included.
    Notes { settings: PlotNotes },
    /// Fonts, colours and line styles of each part of the plot.
    Style {
        style: Box<crate::plot_style::PlotStyle>,
    },
    /// A style preset's look, laid over the plot's style, canvas and
    /// visual settings, and over its size and resolution when `size` is set.
    Look {
        preset: Box<StylePreset>,
        size: bool,
    },
}

impl PlotEdit {
    pub fn label(&self) -> &'static str {
        match self {
            Self::General { .. } => "Set plot type and axes",
            Self::Grouping { .. } => "Set plot grouping",
            Self::Legend { .. } => "Set plot legend",
            Self::Visual { .. } => "Set plot appearance",
            Self::Canvas { .. } => "Set plot canvas",
            Self::Panel { .. } => "Set plot panels",
            Self::Components { .. } => "Set plot components",
            Self::Axes { .. } => "Set plot axes",
            Self::References { .. } => "Set reference lines",
            Self::Notes { .. } => "Set notes",
            Self::Style { .. } => "Set plot style",
            Self::Look { .. } => "Apply a style preset",
        }
    }

    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        if let Self::Legend { settings } = self {
            anyhow::ensure!(settings.columns > 0, "Enter at least one legend column");
        }
        if let Self::Visual { settings } = self {
            settings.validate()?;
        }
        if let Self::Components { settings } = self {
            settings.validate()?;
        }
        if let Self::Axes { settings } = self {
            // X limits depend on the plot type and are checked when drawn.
            settings.y_limits()?;
        }
        if let Self::References { settings } = self {
            settings.validate()?;
        }
        if let Self::Notes { settings } = self {
            settings.validate()?;
        }
        if let Self::Style { style } = self {
            style.validate()?;
        }
        if let Self::Look { preset, .. } = self {
            preset.validate()?;
        }
        if let Self::Panel { settings } = self {
            anyhow::ensure!(
                !settings.enabled || settings.variables.iter().any(|field| !field.is_empty()),
                "Select at least one panel variable"
            );
            anyhow::ensure!(
                settings
                    .columns
                    .is_none_or(|columns| (1..=PlotPanel::MAX_COLUMNS).contains(&columns)),
                "Enter between 1 and {} panel columns",
                PlotPanel::MAX_COLUMNS
            );
        }
        Ok(())
    }

    /// Set the section of `plot` this edit applies to.
    pub fn apply(&self, plot: &mut PlotSettings) {
        match self {
            Self::General { settings } => plot.general.clone_from(settings),
            Self::Grouping { columns } => plot.groups.clone_from(columns),
            Self::Legend { settings } => plot.legend.clone_from(settings),
            Self::Visual { settings } => plot.visual.clone_from(settings),
            Self::Canvas { settings } => plot.canvas.clone_from(settings),
            Self::Panel { settings } => plot.panel.clone_from(settings),
            Self::Components { settings } => plot.components.clone_from(settings),
            Self::Axes { settings } => plot.axes.clone_from(settings),
            Self::References { settings } => plot.references.clone_from(settings),
            Self::Notes { settings } => plot.notes.clone_from(settings),
            Self::Style { style } => plot.style.clone_from(style),
            Self::Look { preset, size } => {
                plot.style = preset.style_over(&plot.style);
                plot.visual = preset.visual_over(&plot.visual, *size);
                plot.canvas.clone_from(&preset.canvas);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_columns_are_found_by_name() {
        let find = |estimate: &str, columns: &[&str]| {
            let columns: Vec<String> = columns.iter().map(|name| name.to_string()).collect();
            interval_of(estimate, &columns)
        };
        let pair = |low: &str, high: &str| Some((low.to_owned(), high.to_owned()));
        // Aggregate's own, each beside the mean it is of, and no other.
        let made = [
            "pm_mean",
            "pm_median",
            "pm_ci95_low",
            "pm_ci95_high",
            "pm_geomean",
            "pm_geoci95_low",
            "pm_geoci95_high",
            "co_mean",
        ];
        assert_eq!(find("pm_mean", &made), pair("pm_ci95_low", "pm_ci95_high"));
        assert_eq!(
            find("pm_geomean", &made),
            pair("pm_geoci95_low", "pm_geoci95_high")
        );
        assert_eq!(find("pm_median", &made), None);
        assert_eq!(find("co_mean", &made), None);
        assert_eq!(
            find("co_mean", &["co_ci90_low", "co_ci90_high"]),
            pair("co_ci90_low", "co_ci90_high")
        );
        // R's broom, emmeans and metafor, and Python's statsmodels.
        for (low, high) in [
            ("conf.low", "conf.high"),
            ("lower.CL", "upper.CL"),
            ("ci.lb", "ci.ub"),
            ("2.5 %", "97.5 %"),
            ("[0.025", "0.975]"),
        ] {
            assert_eq!(find("estimate", &["estimate", high, low]), pair(low, high));
            // As a dataset names them, after their table.
            let own = [low, high].map(|name| format!("model_{name}"));
            assert_eq!(
                find("model_estimate", &[&own[0], &own[1]]),
                pair(&own[0], &own[1])
            );
            assert_eq!(find("other_estimate", &[&own[0], &own[1]]), None);
        }
        // The estimate's own rather than a general pair; whole words only.
        let several = ["low", "high", "or_low", "or_high", "flow", "fhigh"];
        assert_eq!(find("or", &several), pair("or_low", "or_high"));
        assert_eq!(find("rr", &several), pair("low", "high"));
        assert_eq!(find("f", &["flow", "fhigh"]), None);
        assert_eq!(find("estimate", &["conf.low"]), None);
    }

    #[test]
    fn a_deming_fit_asks_for_the_ratio_of_the_errors() {
        let mut components = PlotComponents {
            fit: ScatterFit::Deming,
            ..PlotComponents::default()
        };
        let error = |components: &PlotComponents| components.validate().unwrap_err().to_string();
        assert!(error(&components).contains("needs the ratio of the error variances"));
        for wrong in ["0", "-1", "two", "inf", "NaN"] {
            components.error_ratio = wrong.into();
            assert!(
                error(&components).contains("not a number above zero"),
                "{wrong}"
            );
        }
        components.error_ratio = " 0.5 ".into();
        components.validate().unwrap();
        assert_eq!(components.error_ratio().unwrap(), 0.5);
        components.scatter_view = ScatterView::Agreement;
        assert!(error(&components).contains("Y against X"));
        // Other fits need none.
        components.fit = ScatterFit::Linear;
        components.error_ratio.clear();
        components.validate().unwrap();
        components.trend_span = 4;
        assert!(components.validate().is_err());
    }

    #[test]
    fn a_timeline_saves_only_what_it_sets() {
        let components = serde_json::to_value(PlotComponents::default()).unwrap();
        let general = serde_json::to_value(PlotGeneral::default()).unwrap();
        for (saved, name) in [
            (&components, "day_rows"),
            (&components, "row_order"),
            (&general, "state"),
            (&general, "monitor"),
            (&general, "gap_minutes"),
        ] {
            assert!(saved.get(name).is_none(), "{name}");
        }
        let timeline: PlotGeneral = serde_json::from_value(serde_json::json!({
            "plot_type": "timeline", "x": "timestamp", "y": [],
            "rows": ["household", "stove"], "state": "use", "gap_minutes": 30,
        }))
        .unwrap();
        assert!(timeline.is_set());
        assert_eq!(timeline.state, ["use"]);
        assert_eq!(timeline.gap_minutes, Some(30));
        // Over the day its limits are hours, and over time they are dates.
        let axes = PlotAxes {
            x_min: "6.5".into(),
            ..PlotAxes::default()
        };
        let limits = |time| axes.x_limits(PlotType::Timeline, time);
        assert_eq!(limits(false).unwrap(), (Some(6.5), None));
        assert!(limits(true).is_err());
    }

    #[test]
    fn a_scatter_plot_saves_only_what_it_sets() {
        // Views saved before coloured points and density are written as
        // they were.
        let components = serde_json::to_value(PlotComponents::default()).unwrap();
        for name in [
            "scatter_marks",
            "density_cells",
            "log_density",
            "error_ratio",
            "fit_band",
            "trend",
            "trend_span",
        ] {
            assert!(components.get(name).is_none(), "{name}");
        }
        let general = serde_json::to_value(PlotGeneral::default()).unwrap();
        assert!(general.get("point_color").is_none());
        let bad = PlotComponents {
            density_cells: 4,
            ..PlotComponents::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn an_estimates_plot_saves_only_what_it_sets() {
        // Views saved before estimates plots are written as they were.
        let components = serde_json::to_value(PlotComponents::default()).unwrap();
        let general = serde_json::to_value(PlotGeneral::default()).unwrap();
        for name in [
            "row_share",
            "upright_estimates",
            "no_effect",
            "write_estimates",
            "estimate_decimals",
        ] {
            assert!(components.get(name).is_none(), "{name}");
        }
        for name in [
            "low",
            "high",
            "count_rows",
            "answers_in",
            "answer_separator",
            "no_answer",
        ] {
            assert!(general.get(name).is_none(), "{name}");
        }
        let set = PlotComponents {
            write_estimates: false,
            no_effect: NoEffect::One,
            ..PlotComponents::default()
        };
        let read: PlotComponents =
            serde_json::from_value(serde_json::to_value(&set).unwrap()).unwrap();
        assert_eq!(read, set);
    }

    #[test]
    fn panels_fill_the_designed_order_with_blanks() -> anyhow::Result<()> {
        // Four rooms; the last is missing, and the third is the text "Missing",
        // which shares its title with the missing one.
        let text = |name: &str| serde_json::json!({ "Text": name });
        let panels: Vec<PanelKey> = [
            (text("a"), "Room = a"),
            (text("b"), "Room = b"),
            (text("Missing"), "Room = Missing"),
            (serde_json::json!("Missing"), "Room = Missing"),
        ]
        .into_iter()
        .map(|(value, title)| PanelKey {
            values: vec![value],
            title: title.into(),
        })
        .collect();
        let by_value = |index: usize| {
            Some(PanelRef::Values {
                values: panels[index].values.clone(),
                title: None,
            })
        };
        // Sorted order without a design.
        assert_eq!(
            arrange_panels(&panels, &[]),
            [Some(0), Some(1), Some(2), Some(3)]
        );
        // Designed panels first, with their blanks; a panel the plot no
        // longer has is skipped, and new ones follow in sorted order. The
        // missing room and the room called "Missing" are told apart.
        let gone = Some(PanelRef::Values {
            values: vec![text("gone")],
            title: None,
        });
        let order = [by_value(3), None, gone, by_value(0), None, None];
        assert_eq!(
            arrange_panels(&panels, &order),
            [Some(3), None, Some(0), None, None, Some(1), Some(2)]
        );
        // Older orders name panels by title. A blank stays where panels the
        // order does not name follow it.
        assert_eq!(
            arrange_panels(
                &panels,
                &[Some(PanelRef::Title("Room = b".into())), by_value(0), None]
            ),
            [Some(1), Some(0), None, Some(2), Some(3)]
        );
        assert_eq!(
            arrange_panels(
                &panels,
                &[by_value(3), by_value(2), by_value(1), by_value(0), None]
            ),
            [Some(3), Some(2), Some(1), Some(0)]
        );

        // The design round-trips with a typed title; older title orders read
        // too, and older panel settings read as automatic and sorted.
        let titled = Some(PanelRef::Values {
            values: panels[0].values.clone(),
            title: Some("Kitchen".into()),
        });
        let panel = PlotPanel {
            enabled: true,
            variables: vec!["room".into()],
            columns: Some(3),
            order: vec![by_value(3), None, titled],
            grid: None,
        };
        assert_eq!(panel.title_for(&panels[0]), Some("Kitchen"));
        assert_eq!(panel.title_for(&panels[1]), None);
        let text = serde_json::to_string(&panel)?;
        assert!(
            text.contains(r#""order":[{"values":["Missing"]},null,{"values":[{"Text":"a"}],"title":"Kitchen"}]"#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<PlotPanel>(&text)?, panel);
        let older_order: PlotPanel = serde_json::from_str(
            r#"{"enabled":true,"variables":["room"],"order":["Room = b",null]}"#,
        )?;
        assert_eq!(
            older_order.order,
            [Some(PanelRef::Title("Room = b".into())), None]
        );

        // A heatmap design saved when its panels were known by their group
        // alone: the group's panels, now known by their measurement too, get
        // its title and place, together.
        let text = |name: &str| serde_json::json!({ "Text": name });
        let heatmap = |room: &str, measurement: &str| PanelKey {
            values: vec![
                text(room),
                serde_json::json!({ "measurement": measurement }),
            ],
            title: format!("{room} · {measurement}"),
        };
        let one = [heatmap("a", "pm25"), heatmap("b", "pm25")];
        let saved = [
            Some(PanelRef::Values {
                values: vec![text("b")],
                title: Some("Bedroom".into()),
            }),
            None,
        ];
        assert_eq!(arrange_panels(&one, &saved), [Some(1), None, Some(0)]);
        assert_eq!(typed_title(&saved, &one[1]), Some("Bedroom"));
        assert_eq!(typed_title(&saved, &one[0]), None);
        let two = [
            heatmap("a", "pm25"),
            heatmap("a", "temperature"),
            heatmap("b", "pm25"),
            heatmap("b", "temperature"),
        ];
        assert_eq!(
            arrange_panels(&two, &saved),
            [Some(2), Some(3), None, Some(0), Some(1)]
        );
        assert!([&two[2], &two[3]]
            .iter()
            .all(|panel| typed_title(&saved, panel) == Some("Bedroom")));
        // A title saved for the panel itself comes first, and other panels'
        // values are not taken for a group.
        let own = [
            Some(PanelRef::Values {
                values: two[3].values.clone(),
                title: Some("Bedroom temperature".into()),
            }),
            saved[0].clone(),
        ];
        assert_eq!(typed_title(&own, &two[3]), Some("Bedroom temperature"));
        assert_eq!(typed_title(&own, &two[2]), Some("Bedroom"));
        assert!(!saved[0].as_ref().unwrap().names_group_of(&panels[1]));
        let older: PlotPanel = serde_json::from_str(r#"{"enabled":true,"variable":"room"}"#)?;
        assert_eq!((older.columns, older.order.len()), (None, 0));
        assert_eq!(
            serde_json::to_string(&older)?,
            r#"{"enabled":true,"variables":["room"]}"#
        );
        for (columns, valid) in [
            (Some(0), false),
            (Some(1), true),
            (Some(51), false),
            (None, true),
        ] {
            let edit = PlotEdit::Panel {
                settings: PlotPanel {
                    columns,
                    ..panel.clone()
                },
            };
            assert_eq!(edit.validate().is_ok(), valid, "{columns:?}");
        }
        Ok(())
    }

    #[test]
    fn reference_lines_check_their_values() -> anyhow::Result<()> {
        let line = |axis, value: &str, to: &str| ReferenceLine {
            axis,
            value: value.into(),
            to: to.into(),
            ..ReferenceLine::default()
        };
        let references = PlotReferences {
            lines: vec![
                line(ReferenceAxis::Y, "15", ""),
                line(ReferenceAxis::Y, "35", "25"),
                line(ReferenceAxis::X, "2026-03-01 06:30", ""),
            ],
        };
        let edit = PlotEdit::References {
            settings: references.clone(),
        };
        edit.validate()?;
        // Times are milliseconds on a time axis; ranges run low to high.
        let resolved = references.resolve(PlotType::Line, true)?;
        assert_eq!(resolved[0].1, Reference::Line(15.0));
        assert_eq!(resolved[1].1, Reference::Range(25.0, 35.0));
        assert_eq!(resolved[2].1, Reference::Line(1_772_346_600_000.0));
        // A date is not a number on a numeric axis, and categories take no
        // vertical lines.
        assert!(references.resolve(PlotType::Scatter, false).is_err());
        assert_eq!(references.resolve(PlotType::Bar, false)?.len(), 2);

        let invalid = |line| {
            PlotEdit::References {
                settings: PlotReferences { lines: vec![line] },
            }
            .validate()
            .unwrap_err()
            .to_string()
        };
        assert!(invalid(line(ReferenceAxis::Y, "", "")).contains("Enter a value"));
        assert!(invalid(line(ReferenceAxis::Y, "ten", "")).contains("not a number"));
        assert!(invalid(line(ReferenceAxis::Y, "5", "5")).contains("two different values"));
        assert!(invalid(line(ReferenceAxis::X, " ", "")).contains("Enter a value"));

        // Saved steps from before these settings read with the defaults.
        let edit: PlotEdit =
            serde_json::from_str(r#"{"section": "components", "settings": {"bins": 30}}"#)?;
        let PlotEdit::Components { settings } = edit else {
            panic!("components")
        };
        assert_eq!(settings.fit, ScatterFit::None);
        assert!(settings.fit_summary && !settings.identity_line);
        assert!(settings.category_order.is_empty() && settings.hidden_categories.is_empty());
        // Categories are saved only once chosen, and read back.
        assert!(!serde_json::to_string(&settings)?.contains("categories"));
        let chosen = PlotComponents {
            category_order: vec!["b · 2".into(), "a · 1".into()],
            hidden_categories: ["c · 3".to_owned()].into(),
            ..*settings
        };
        assert_eq!(
            serde_json::from_str::<PlotComponents>(&serde_json::to_string(&chosen)?)?,
            chosen
        );
        let round_trip: PlotEdit =
            serde_json::from_str(&serde_json::to_string(&PlotEdit::References {
                settings: references.clone(),
            })?)?;
        assert_eq!(
            round_trip,
            PlotEdit::References {
                settings: references
            }
        );
        Ok(())
    }

    /// PNGs export at up to 600 DPI, as journals ask, while the bitmap
    /// stays within 8192 pixels a side.
    #[test]
    fn png_exports_reach_600_dpi() {
        let visual = |width, dpi| PlotVisual {
            width,
            dpi,
            ..PlotVisual::default()
        };
        // A double-column figure, 7 inches wide, and a single column.
        assert!(visual(672, 600).validate().is_ok());
        assert!(visual(672, 601).validate().is_err());
        assert!(visual(672, 71).validate().is_err());
        let column = 90.0 / SizeUnit::Millimetres.per_pixel();
        assert_eq!(column.round(), 340.0);
        assert!(visual(340, 600).validate().is_ok());
        let wide = visual(1400, 600).validate().unwrap_err().to_string();
        assert!(wide.contains("8192 pixels per side"), "{wide}");
        // The unit is written only where it is not pixels.
        let written = |visual: &PlotVisual| serde_json::to_string(visual).unwrap();
        assert!(!written(&visual(672, 300)).contains("size_unit"));
    }

    /// A preset keeps a plot's look without its words, and applying it as a
    /// step gives another plot that look while it keeps its own words.
    #[test]
    fn style_presets_carry_the_look_not_the_words() -> anyhow::Result<()> {
        use crate::plot_style::{Color, Palette, PlotStyle, SeriesLook, TextLook};
        let mut source = PlotStyle::default();
        source.text.font = Some(PlotFont::DejaVuSans);
        source.x_axis.labels = TextLook {
            size: Some(14),
            bold: true,
            ..TextLook::default()
        };
        source.series.palette = Palette::Greyscale;
        source.canvas.plot_area = Some(Color::opaque([250, 250, 240]));
        // Words that belong to the plot they were written for.
        source.title.text = "Kitchen PM2.5".into();
        source.x_axis.title_text = Some("Time".into());
        source.y_axis.tick_labels.insert("10".into(), "ten".into());
        source.series.each.insert(
            "site-a".into(),
            SeriesLook {
                color: Some(Color::opaque([200, 0, 0])),
                ..SeriesLook::default()
            },
        );
        source.series.order = vec!["site-b".into()];
        let visual = PlotVisual {
            width: 672,
            height: 480,
            dpi: 300,
            legend_size: 9,
            resize_preview: false,
            ..PlotVisual::default()
        };
        let canvas = PlotCanvas {
            minor_grid: true,
            ..PlotCanvas::default()
        };
        let preset = StylePreset::new(&source, &visual, &canvas);
        assert!(preset.style.title.text.is_empty());
        assert!(preset.style.x_axis.title_text.is_none());
        assert!(preset.style.y_axis.tick_labels.is_empty());
        assert!(preset.style.series.each.is_empty() && preset.style.series.order.is_empty());
        assert_eq!(preset.style.series.palette, Palette::Greyscale);
        // Saved and read back whole.
        let saved: StylePreset = serde_json::from_str(&serde_json::to_string(&preset)?)?;
        assert_eq!(saved, preset);

        // Another plot, with words of its own.
        let mut plot = PlotSettings::default();
        plot.style.title.text = "Living room".into();
        plot.style.y_axis.title_text = Some("PM2.5".into());
        plot.style.series.order = vec!["room-2".into()];
        plot.style.x_axis.labels.italic = true;
        plot.visual.resize_preview = true;
        let mut applied = plot.clone();
        let edit = PlotEdit::Look {
            preset: Box::new(preset.clone()),
            size: true,
        };
        edit.validate()?;
        edit.apply(&mut applied);
        assert_eq!(edit.label(), "Apply a style preset");
        // The preset's look replaces the plot's, its italic labels included.
        assert_eq!(applied.style.x_axis.labels, source.x_axis.labels);
        assert_eq!(applied.style.series.palette, Palette::Greyscale);
        assert_eq!(applied.style.canvas, source.canvas);
        assert_eq!(applied.canvas, canvas);
        assert_eq!((applied.visual.width, applied.visual.dpi), (672, 300));
        assert_eq!(applied.visual.legend_size, 9);
        // The plot keeps its words, and its own preview setting.
        assert_eq!(applied.style.title.text, "Living room");
        assert_eq!(applied.style.y_axis.title_text.as_deref(), Some("PM2.5"));
        assert_eq!(applied.style.series.order, ["room-2"]);
        assert!(applied.style.x_axis.title_text.is_none());
        assert!(applied.visual.resize_preview);

        // Without the size, the plot keeps its canvas size and DPI.
        let mut kept = plot.clone();
        PlotEdit::Look {
            preset: Box::new(preset.clone()),
            size: false,
        }
        .apply(&mut kept);
        assert_eq!(
            (kept.visual.width, kept.visual.height, kept.visual.dpi),
            (plot.visual.width, plot.visual.height, plot.visual.dpi)
        );
        assert_eq!(kept.visual.legend_size, 9);

        // A preset that could not be drawn is refused.
        let broken = PlotEdit::Look {
            preset: Box::new(StylePreset {
                visual: PlotVisual {
                    dpi: 1000,
                    ..PlotVisual::default()
                },
                ..preset
            }),
            size: true,
        };
        assert!(broken.validate().is_err());
        Ok(())
    }
}
