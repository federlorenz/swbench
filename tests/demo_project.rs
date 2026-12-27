//! The demo project: its links, filters and views give what its help page
//! says.
use sensor_workbench::{
    dataset::{Condition, Value},
    demo::project::{create_in, HOUSEHOLDS, MONITORS, STOVE_VIEW, VILLAGES, VILLAGE_VIEW, VISITS},
    linked::{
        pairs::PlacedLink,
        shared::{shared, Hop, Restriction},
    },
    project,
    project_versions::Versions,
    projects::Project,
    query::ViewIndex,
    table_view::OwnedFilter,
};

/// The rows of one of its views, with these columns.
fn rows(project: &Project, view: &str, columns: &[&str]) -> Vec<Vec<Value>> {
    let view = project.view(view).unwrap();
    let file = project.path_of(&view.dataset).unwrap();
    let (document, revision, _workspace) = project::open(&file).unwrap();
    let opened = project.open_view(view, &document.workspace, &revision);
    let history = opened.history;
    let mut settings = history.settings().unwrap();
    settings.fields = Some(columns.iter().map(|name| (*name).to_owned()).collect());
    let index = ViewIndex::new(&document.workspace, &revision, &settings).unwrap();
    index
        .read(&document.workspace, &revision, 0..index.row_count())
        .unwrap()
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Number(number) => *number,
        other => panic!("{other:?}"),
    }
}

#[test]
fn its_views_show_what_they_say() {
    let temp = tempfile::tempdir().unwrap();
    let mut project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    assert!(project.links_on() && project.datasets().len() == 4);

    let villages = rows(
        &project,
        VILLAGE_VIEW,
        &["village", "households", "pm25_mean"],
    );
    let expected = [
        ("Riverside", 53.304),
        ("Hilltop", 81.761),
        ("Lakeside", 47.342),
        ("Old Market", 40.308),
        ("Crossroads", 70.506),
        ("Orchard", 86.499),
    ];
    assert_eq!(villages.len(), expected.len());
    for (name, mean) in expected {
        let text = Value::Text(name.into());
        let row = villages.iter().find(|row| row[0] == text).unwrap();
        assert_eq!(number(&row[1]), 4.0);
        assert!((number(&row[2]) - mean).abs() < 0.001, "{row:?}");
    }

    let stoves = rows(&project, STOVE_VIEW, &["stove", "hhid", "pm25_mean"]);
    let of = |stove: Value| stoves.iter().filter(move |row| row[0] == stove).count();
    let text = |stove: &str| Value::Text(stove.into());
    let counts = ["LPG", "charcoal", "wood"].map(|stove| of(text(stove)));
    assert_eq!((counts, of(Value::Missing)), ([15, 12, 20], 1));

    // Opened right away, nothing has changed since its views were made.
    for name in [VILLAGE_VIEW, STOVE_VIEW] {
        let view = project.view(name).unwrap().clone();
        let changes = Versions::default().changes(&project, &view, None);
        assert!(changes.is_empty(), "{changes:?}");
    }
    project.undo().unwrap();
    assert_eq!(project.views().len(), 1);
}

#[test]
fn a_filter_keeps_the_rows_its_help_page_says() {
    let temp = tempfile::tempdir().unwrap();
    let project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    let file = |name: &str| project.path_of(name).unwrap();
    // Its links go towards the villages, and the filter goes back along them.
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
    let kept = |dataset: &str, way: Vec<Hop>| {
        let north = Restriction {
            file: file(VILLAGES),
            filters: vec![OwnedFilter {
                field: "district".into(),
                condition: Condition::Eq(Value::Text("North".into())),
            }],
            way,
        };
        let kept = shared(&file(dataset), &[north], false).unwrap();
        (kept.shown, kept.rows, kept.without_match)
    };
    let village = || back("village of household");
    assert_eq!(kept(HOUSEHOLDS, vec![village()]), (12, 24, 0));
    assert_eq!(
        kept(VISITS, vec![village(), back("household visited")]),
        (23, 47, 0)
    );
    assert_eq!(
        kept(MONITORS, vec![village(), back("household monitored")]),
        (1104, 2304, 48)
    );
}
