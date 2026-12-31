//! Where a plot's parts go on its canvas: the legend beside the charts, and
//! the range a heatmap's colours span.
use super::{
    plot_marks::{log_ticks, log_value},
    time_ticks::TimeAxis,
    ColorScale,
};
use crate::plot_view::{LegendPosition, PlotComponents};
use anyhow::{anyhow, Result};
use plotters::coord::{ranged1d::Ranged, types::RangedCoordf64};

/// How a legend beside the charts shares the canvas with them, in pixels.
pub struct LegendSpace {
    /// Where the charts start, and the room they keep.
    pub chart_offset: (i32, i32),
    pub chart_size: (i32, i32),
    /// The legend's rectangle: left, top, width and height.
    pub legend: (i32, i32, i32, i32),
}

/// The room a legend of size `(w, h)` at `position` takes from a canvas of
/// `width` by `height`. A legend sits `edge` in from the canvas edge. The
/// charts keep a wider margin at the top and right, for the tick labels
/// that overhang there, so a legend on the left or below adds its own gap.
pub fn beside_legend(
    (w, h): (i32, i32),
    position: LegendPosition,
    (width, height): (i32, i32),
    gap: i32,
    edge: i32,
) -> LegendSpace {
    use LegendPosition::*;
    let mut chart_offset = (0, 0);
    let mut chart_size = (width, height);
    let reserved = match position {
        Left | Right => {
            let x = if position == Left {
                chart_offset.0 = edge + w + edge;
                chart_size.0 -= edge + w + edge;
                edge
            } else {
                chart_size.0 -= w + edge;
                chart_size.0
            };
            (x, gap, w, height - 2 * gap)
        }
        position => {
            let y = if matches!(position, Top | TopLeft | TopRight) {
                chart_offset.1 = edge + h;
                chart_size.1 -= edge + h;
                edge
            } else {
                chart_size.1 -= h + 2 * edge;
                chart_size.1 + edge
            };
            (gap, y, width - 2 * gap, h)
        }
    };
    LegendSpace {
        chart_offset,
        chart_size,
        legend: reserved,
    }
}

/// The values a heatmap's colours span: its cells' range, within the
/// colour limits the settings give. `None` for a plot without cells.
pub fn color_range(
    cell_range: Option<(f64, f64)>,
    scale: ColorScale,
    components: &PlotComponents,
) -> Result<Option<(f64, f64)>> {
    let Some((low, high)) = cell_range else {
        return Ok(None);
    };
    let (typed_low, typed_high) = components
        .color_limits(scale == ColorScale::Time)
        .map_err(|error| anyhow!("{error}. Change it under Plot options."))?;
    // Counts are typed as they are, also on a log scale.
    let typed = |limit: Option<f64>| match (limit, scale) {
        (Some(limit), ColorScale::Log) => {
            anyhow::ensure!(
                limit > 0.0,
                "Colour limits on a log scale must be above zero. Change them under Plot options."
            );
            Ok(Some(limit.log10()))
        }
        (limit, _) => Ok(limit),
    };
    let (typed_low, typed_high) = (typed(typed_low)?, typed(typed_high)?);
    let (low, high) = (typed_low.unwrap_or(low), typed_high.unwrap_or(high));
    anyhow::ensure!(
        low < high || (typed_low.is_none() && typed_high.is_none()),
        "The colour limits leave no range: set the other limit too. Change it under \
         Components."
    );
    // Cells of one value take the middle of the scale.
    Ok(Some(match (low == high, scale) {
        (false, _) => (low, high),
        (true, ColorScale::Time) => (low - 1000.0, high + 1000.0),
        (true, _) => (low - 0.5, high + 0.5),
    }))
}

/// The colour bar's ticks and their labels, numbers as `format` writes them.
pub fn color_ticks(
    (low, high): (f64, f64),
    scale: ColorScale,
    format: impl Fn(f64) -> String,
) -> (Vec<f64>, Vec<String>) {
    match scale {
        ColorScale::Linear => {
            let ticks = RangedCoordf64::from(low..high).key_points(6);
            let labels = ticks.iter().map(|&tick| format(tick)).collect();
            (ticks, labels)
        }
        ColorScale::Log => {
            let (ticks, _) = log_ticks(low, high, |ticks| ticks.len() <= 7);
            let labels = ticks.iter().map(|&tick| format(log_value(tick))).collect();
            (ticks, labels)
        }
        ColorScale::Time => {
            let axis = TimeAxis::full(low.ceil() as i64, high.floor() as i64, |ticks, _| {
                ticks.len() <= 7
            });
            let ticks = axis.ticks.iter().map(|&tick| tick as f64).collect();
            (ticks, axis.labels)
        }
    }
}
