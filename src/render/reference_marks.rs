//! What line, paired, events and map plots draw against values worked out in
//! Python, not by the app: see `tests/reference/linked/make.py`.
use super::{geometry::geometry, Marks, PreparedSeries, ViewPlot};
use crate::{
    ingest,
    model::Config,
    steps::{self, Steps},
    table_view::{TableEdit, TableHistory, TableLayout},
};
use serde_json::{json, Value};
use std::path::Path;

#[derive(serde::Deserialize)]
struct Plot {
    name: String,
    steps: Vec<TableEdit>,
    series: Vec<Value>,
}

/// A line's points with the ends of the band around each.
fn line(series: &PreparedSeries, name: &str) -> Value {
    let bands = match name {
        "line_sd" | "line_sd_geometric" => &series.bands.sd,
        "line_se" => &series.bands.se,
        "line_ci" | "line_ci_geometric" => &series.bands.ci,
        _ => &series.bands.iqr,
    };
    let points = series.paths().iter().flatten();
    points
        .zip(bands.iter().flatten())
        .filter(|((_, value), _)| value.is_some())
        .map(|((time, value), band)| json!([time, value, band]))
        .collect()
}

/// The values of the points over a box or bar, which must lie on it.
fn values(points: &[(f64, f64)]) -> Vec<f64> {
    assert!(points.iter().all(|point| point.1.abs() <= 1.0));
    points.iter().map(|point| point.0).collect()
}

/// What is drawn of a series, laid out as in `plots.json`; `counts` is how
/// many values each of its categories has, where that is written.
fn drawn(marks: &Marks, series: &PreparedSeries, name: &str, counts: Option<&[usize]>) -> Value {
    match marks {
        Marks::Boxes(boxes) => {
            let boxes = boxes.iter().map(|(category, stats)| {
                let shape = [
                    stats.low_whisker,
                    stats.q1,
                    stats.median,
                    stats.q3,
                    stats.high_whisker,
                    stats.mean,
                ];
                json!([category, shape, stats.outliers, values(&stats.points)])
            });
            json!({"boxes": boxes.collect::<Vec<_>>(), "counts": counts})
        }
        Marks::Bars(bars) if counts.is_some() => {
            let mut bars: Vec<_> = bars.iter().collect();
            bars.sort_by_key(|bar| bar.category);
            let bars = bars
                .iter()
                .map(|bar| json!([bar.category, bar.top, bar.error, values(&bar.points)]));
            json!({"bars": bars.collect::<Vec<_>>(), "counts": counts})
        }
        Marks::Bins { bottoms, tops } => bottoms
            .iter()
            .zip(tops)
            .map(|(bottom, top)| json!([bottom, top]))
            .collect(),
        Marks::Lines => line(series, name),
        Marks::Bars(bars) if name.starts_with("estimates") => {
            let mut bars: Vec<_> = bars.iter().collect();
            bars.sort_by_key(|bar| bar.category);
            bars.iter()
                .map(|bar| json!([bar.category, bar.top, bar.error, bar.text]))
                .collect()
        }
        Marks::Bars(bars) => bars
            .iter()
            .map(|bar| json!([bar.category, bar.top, bar.error]))
            .collect(),
        Marks::Pairs { lines, summary, .. } => {
            // Without panels, each block starts at 0.
            let at = |points: &[(f64, f64)]| -> Vec<Option<f64>> {
                (0..2)
                    .map(|condition| {
                        let x = f64::from(condition);
                        points
                            .iter()
                            .find(|point| point.0 == x)
                            .map(|point| point.1)
                    })
                    .collect()
            };
            let pairs: Vec<_> = lines.iter().map(|points| at(points)).collect();
            json!({"pairs": pairs, "summary": at(summary)})
        }
        Marks::Events {
            traces,
            summary,
            band,
        } => {
            let mut traces: Vec<_> = traces.iter().map(|trace| trace.concat()).collect();
            // Which source comes first says nothing.
            traces.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let summary: Vec<_> = summary
                .iter()
                .zip(band)
                .map(|((minute, value), band)| json!([minute, value, band]))
                .collect();
            json!({"traces": traces, "summary": summary})
        }
        Marks::Map(map) => {
            let value = |value: f64| (!value.is_nan()).then_some(value);
            let points = map.points.iter().map(|&(x, y, v)| json!([x, y, value(v)]));
            let segments = map
                .segments
                .iter()
                .map(|&(a, b, v)| json!([a.0, a.1, b.0, b.1, value(v)]));
            let cells = map
                .cells
                .iter()
                .map(|&([west, south, east, north], v)| json!([west, south, east, north, v]));
            points.chain(segments).chain(cells).collect()
        }
        _ => panic!("{name} draws other marks"),
    }
}

/// Sort the entries of a list by its numbers in turn, for marks whose order
/// says nothing.
fn sorted(mut value: Value) -> Value {
    if let Value::Array(entries) = &mut value {
        entries.sort_by_key(|entry| {
            let numbers = entry.as_array().into_iter().flatten();
            let key = numbers.map(|number| (number.as_f64().unwrap_or(f64::NAN) * 1e7) as i64);
            key.collect::<Vec<_>>()
        });
    }
    value
}

/// Add where two values differ to `wrong`, and count the numbers compared.
fn compare(found: &Value, expected: &Value, at: &str, wrong: &mut Vec<String>) -> usize {
    match (found, expected) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            let pairs = a.iter().zip(b).enumerate();
            pairs
                .map(|(index, (a, b))| compare(a, b, &format!("{at}[{index}]"), wrong))
                .sum()
        }
        (Value::Array(a), Value::Array(b)) => {
            let place = a.iter().zip(b).position(|(a, b)| {
                let mut differ = Vec::new();
                compare(a, b, at, &mut differ);
                !differ.is_empty()
            });
            let (found, expected) = (a.len(), b.len());
            let of = |values: &[Value]| {
                let at = place.unwrap_or(found.min(expected));
                values
                    .get(at)
                    .map_or("nothing".into(), |value| value.to_string())
            };
            wrong.push(format!(
                "{at}: {found} entries instead of {expected}, the first to differ {} instead of {}",
                of(a),
                of(b)
            ));
            1
        }
        (Value::Object(a), Value::Object(b)) => b
            .iter()
            .map(|(key, b)| compare(&a[key], b, &format!("{at}.{key}"), wrong))
            .sum(),
        _ => {
            let same = match (found.as_f64(), expected.as_f64()) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * b.abs().max(1.0),
                _ => found == expected,
            };
            if !same {
                let short = |value: &Value| value.to_string().chars().take(200).collect::<String>();
                let (found, expected) = (short(found), short(expected));
                wrong.push(format!("{at}: {found} instead of {expected}"));
            }
            1
        }
    }
}

#[test]
fn plots_draw_what_the_reference_works_out() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference/linked");
    let temp = tempfile::tempdir().unwrap();
    let config = Config::load(&folder.join("trial.toml")).unwrap();
    let revision = ingest::scan(&folder.join("logs"), temp.path(), &config).unwrap();
    let text = std::fs::read_to_string(folder.join("plots.json")).unwrap();
    let plots: Vec<Plot> = serde_json::from_str(&text).unwrap();
    let mut wrong = Vec::new();
    let mut checked = 0;
    for plot in &plots {
        let file = Steps {
            steps: plot.steps.clone(),
            ..Steps::from_history(&TableHistory::new(TableLayout::Full))
        };
        let applied = steps::apply(&file, &revision);
        assert!(
            applied.is_complete(),
            "{}: {}",
            plot.name,
            applied.summary()
        );
        let view = ViewPlot::prepare(temp.path(), &revision, &applied.history)
            .unwrap_or_else(|error| panic!("{}: {error:#}", plot.name));
        let shape = geometry(&view.plot, &view.settings.components, &[], &[])
            .unwrap_or_else(|error| panic!("{}: {error:#}", plot.name));
        assert_eq!(shape.marks.len(), plot.series.len(), "{}", plot.name);
        for (index, (marks, expected)) in shape.marks.iter().zip(&plot.series).enumerate() {
            let counts: Option<Vec<usize>> = shape
                .counts
                .get(index)
                .map(|of| of.iter().map(|n| n.parse().unwrap()).collect());
            let counts = counts.as_deref();
            let mut found = drawn(marks, &view.plot.series[index], &plot.name, counts);
            let mut expected = expected.clone();
            if matches!(marks, Marks::Map(_)) {
                (found, expected) = (sorted(found), sorted(expected));
            }
            let at = format!("{} series {index}", plot.name);
            checked += compare(&found, &expected, &at, &mut wrong);
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {checked} values differ, such as:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(40)].join("\n")
    );
    assert!(checked > 5_000, "{checked}");
}
