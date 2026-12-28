//! Calculated columns, matched readings and links between datasets against
//! values worked out row by row in Python, not by the app: see
//! `tests/reference/linked/make.py`. The readings and keys are awkward on
//! purpose: clock changes, sources that share times, ties, blanks, and keys
//! written with spaces, as text and as numbers. The plots worked out there
//! are checked in `src/render/reference_marks.rs`.
use sensor_workbench::{
    dataset::Value,
    ingest,
    linked::SeveralMatches,
    model::{Config, Document, Revision},
    project,
    query::ViewIndex,
    steps::{self, Steps},
    table_view::{TableEdit, TableHistory, TableLayout},
};
use std::path::{Path, PathBuf};

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    dataset: String,
    steps: Vec<TableEdit>,
    columns: Vec<String>,
    /// Whether the steps must be refused, as nothing decides between
    /// several matches.
    stops: bool,
}

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference/linked")
}

/// The three datasets, saved side by side in `folder`.
fn save_datasets(folder: &Path) {
    for (name, data) in [("trial", "logs"), ("visits", "visits"), ("homes", "homes")] {
        let config = Config::load(&reference().join(format!("{name}.toml"))).unwrap();
        let cache = folder.join(name);
        let revision = ingest::scan(&reference().join(data), &cache, &config).unwrap();
        assert!(revision.issues.is_empty(), "{:?}", revision.issues);
        let document = Document::new(cache.canonicalize().unwrap(), revision.id.clone());
        project::save(&folder.join(format!("{name}.swb")), &document, &revision).unwrap();
    }
}

/// The columns of the table that `case` makes.
fn made(case: &Case, document: &Document, revision: &Revision) -> anyhow::Result<Vec<Vec<Value>>> {
    let file = Steps {
        layout: TableLayout::Full,
        steps: case.steps.clone(),
        ..Steps::from_history(&TableHistory::new(TableLayout::Full))
    };
    let applied = steps::apply(&file, revision);
    assert!(
        applied.is_complete(),
        "{}: {}",
        case.name,
        applied.summary()
    );
    let mut history = applied.history;
    history.push(TableEdit::Columns {
        fields: Some(case.columns.clone()),
    })?;
    let index = ViewIndex::new(&document.workspace, revision, &history.settings()?)?;
    index.read(&document.workspace, revision, 0..index.row_count())
}

/// Whether a value is the one expected, as written in the file: a number, a
/// datetime in milliseconds, a text, or numbers with commas between.
fn agrees(value: &Value, expected: &str) -> bool {
    let near = |found: f64, expected: &str| {
        expected
            .parse::<f64>()
            .is_ok_and(|expected| (found - expected).abs() <= 1e-9 * expected.abs().max(1.0))
    };
    match value {
        Value::Missing => expected.is_empty(),
        Value::Number(number) => near(*number, expected),
        Value::Record(count) => near(*count as f64, expected),
        Value::Timestamp(at) => near(*at as f64, expected),
        Value::Text(text) => text.trim() == expected.trim(),
        _ => false,
    }
}

#[test]
fn calculated_matched_and_linked_columns_match_the_reference() {
    let temp = tempfile::tempdir().unwrap();
    save_datasets(temp.path());
    let text = std::fs::read_to_string(reference().join("cases.json")).unwrap();
    let cases: Vec<Case> = serde_json::from_str(&text).unwrap();
    let mut wrong = Vec::new();
    let (mut checked, mut refused) = (0, 0);
    for case in &cases {
        let path = temp.path().join(format!("{}.swb", case.dataset));
        let (document, revision, _workspace) = project::open(&path).unwrap();
        let rows = made(case, &document, &revision);
        if case.stops {
            let error = rows.err().map(|error| error.is::<SeveralMatches>());
            assert_eq!(error, Some(true), "{} is not refused", case.name);
            refused += 1;
            continue;
        }
        let rows = rows.unwrap_or_else(|error| panic!("{}: {error:#}", case.name));
        let expected = reference().join(format!("expected/{}.csv", case.name));
        let mut expected = csv::Reader::from_path(expected).unwrap();
        let expected: Vec<_> = expected.records().map(Result::unwrap).collect();
        assert_eq!(rows.len(), expected.len(), "rows of {}", case.name);
        for (at, (row, expected)) in rows.iter().zip(&expected).enumerate() {
            for ((column, value), expected) in case.columns.iter().zip(row).zip(expected) {
                checked += 1;
                if !agrees(value, expected) {
                    wrong.push(format!(
                        "{} {column}, row {at}: {value:?} instead of {expected:?}",
                        case.name
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {checked} values differ, such as:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(40)].join("\n")
    );
    assert!(checked > 15_000 && refused == 3, "{checked}, {refused}");
}
