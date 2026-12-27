//! The demo project: its links, filters and views give what its help page
//! says.
use sensor_workbench::{
    assistant::{
        self,
        links::{several_in_words, AssistantLinks, Further, Offers},
        sharing::{Here, SharedChange, SharingOffer},
        PromptStyle,
    },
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
    table_view::{OwnedFilter, TableHistory, TableLayout},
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

/// An assistant reaches a dataset linked through others by one step.
#[test]
fn an_assistant_uses_links_through_other_datasets() {
    let temp = tempfile::tempdir().unwrap();
    let project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    let file = |name: &str| project.path_of(name).unwrap();
    let hop = |name: &str, forward: bool| {
        let mut links = project.links().iter();
        let (_, rule) = links.find(|(link, _)| link == name).unwrap();
        Hop {
            link: PlacedLink {
                from: file(&rule.from),
                to: file(&rule.to),
                rule: rule.clone(),
            },
            forward,
        }
    };
    let history = TableHistory::new(TableLayout::Full);
    // Its prompt, and the rows that a reply's steps give.
    let ask = |from: &str, to: &str, way: Vec<Hop>, reply: &str| {
        let (document, revision, _workspace) = project::open(&file(from)).unwrap();
        let offers = Offers {
            further: vec![Further {
                dataset: to.into(),
                file: file(to),
                way,
            }],
            unsettled: vec![("Clinics".into(), "the user is to choose".into())],
            ..Offers::default()
        };
        let links = AssistantLinks::read(&document.workspace, &offers, true);
        let style = PromptStyle::Full;
        let prompt = assistant::prompt_with(&revision, &history, "PM2.5", style, &links).unwrap();
        let read = assistant::parse_reply_with(reply, &links);
        let made = read.map(|reply| {
            let checked = assistant::check(&history, &revision, &reply.steps);
            assert!(checked.fits(), "{:?}", checked.problems());
            let settings = checked.history.clone().unwrap().settings().unwrap();
            let index = ViewIndex::new(&document.workspace, &revision, &settings).unwrap();
            let rows = index.read(&document.workspace, &revision, 0..index.row_count());
            (several_in_words(&reply.steps[0]).unwrap(), rows.unwrap())
        });
        (prompt, made)
    };

    // The district of each reading, and its mean PM2.5.
    let to_villages = vec![
        hop("household monitored", true),
        hop("village of household", true),
    ];
    let reply = r#"[{"operation":"use_link","link":"Villages, through Households",
        "columns":[{"column":"district"}]},
        {"operation":"aggregate","specification":{"group_by":["district"],"values":["pm25"],
        "statistics":["mean"],"time_basis":"source_local"}},
        {"operation":"columns","fields":["district","pm25_mean"]}]"#;
    let (prompt, made) = ask(MONITORS, VILLAGES, to_villages.clone(), reply);
    for expected in [
        "Link \"Villages, through Households\": a row of Households matches where its `hhid` \
         equals this table's `hhid`; from there, a row of Villages matches where its `village` \
         equals the `village` of Households. The matches are the rows of Villages reached at the \
         end, each counted once.",
        "- `district`: text\n",
        "- Clinics: the user is to choose\n",
    ] {
        assert!(prompt.contains(expected), "{expected}\n{prompt}");
    }
    let (words, made) = made.unwrap();
    assert_eq!(words, "It stops if a row matches several.");
    let mean = |district: Value| {
        let row = made.iter().find(|row| row[0] == district).unwrap();
        number(&row[1])
    };
    assert_eq!(made.len(), 3);
    assert!((mean(Value::Text("North".into())) - 61.3876).abs() < 0.001);
    assert!((mean(Value::Text("South".into())) - 65.771).abs() < 0.001);

    // The other way, several match: they are summarised once each.
    let mut back = to_villages;
    back.reverse();
    back.iter_mut().for_each(|hop| hop.forward = false);
    let reply = r#"[{"operation":"use_link","link":"Monitors, through Households",
        "columns":[{"column":"pm25","summary":"mean"}],"several":"summarise"},
        {"operation":"columns","fields":["village","pm25"]}]"#;
    let (_, made) = ask(VILLAGES, MONITORS, back.clone(), reply);
    let (words, made) = made.unwrap();
    assert_eq!(words, "It summarises several matches: pm25 (mean).");
    let hilltop = Value::Text("Hilltop".into());
    let row = made.iter().find(|row| row[0] == hilltop).unwrap();
    assert!((number(&row[1]) - 81.761).abs() < 0.001);

    // A formula can't choose among them, and it is told so.
    let reply = r#"[{"operation":"use_link","link":"Monitors, through Households",
        "columns":[{"column":"pm25"}],"several":{"smallest":{"of":"other.pm25"}}}]"#;
    let error = format!("{:#}", ask(VILLAGES, MONITORS, back, reply).1.unwrap_err());
    assert!(error.contains("can't decide between matches"), "{error}");
}

/// An assistant proposes shared filters apart from the view's steps, and
/// those that keep nothing are found out.
#[test]
fn an_assistant_proposes_shared_filters() {
    let temp = tempfile::tempdir().unwrap();
    let project = Project::open(&create_in(temp.path()).unwrap()).unwrap();
    let file = |name: &str| project.path_of(name).unwrap();
    let (document, revision, _workspace) = project::open(&file(MONITORS)).unwrap();
    let history = TableHistory::new(TableLayout::Full);
    let filter = |value: &str| OwnedFilter {
        field: "district".into(),
        condition: Condition::Eq(Value::Text(value.into())),
    };
    let offer = SharingOffer {
        on: true,
        datasets: [MONITORS, HOUSEHOLDS, VILLAGES]
            .map(|name| (name.to_owned(), file(name)))
            .into(),
        hindered: vec![(VISITS.into(), "the user is to choose".into())],
        filters: vec![(VILLAGES.into(), filter("South"))],
        here: Here::Kept {
            shown: 1152,
            rows: 2304,
        },
    };
    let read = |offer: &SharingOffer, sees: bool| {
        let offers = Offers {
            sharing: Some(offer.clone()),
            ..Offers::default()
        };
        AssistantLinks::read(&document.workspace, &offers, sees)
    };
    let prompt = |links: &AssistantLinks| {
        assistant::prompt_with(&revision, &history, "North", PromptStyle::Full, links).unwrap()
    };
    let links = read(&offer, true);
    let text = prompt(&links);
    for expected in [
        "1. Villages: district is South\nThey keep 1152 of the 2304 rows",
        "- Monitors, this view's dataset: ",
        "- Villages: ",
        "`district` (text)",
        "- Visits: not yet, as the user is to choose.\n",
        "\"const\":\"filter_all\"",
        "\"const\":\"remove_shared_filter\"",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }

    let step = |dataset: &str, field: &str, value: &str| {
        format!(
            r#"{{"operation":"filter_all","dataset":"{dataset}","filter":{{"field":"{field}",
            "condition":{{"Eq":{{"Text":"{value}"}}}}}}}}"#
        )
    };
    let parse = |links: &AssistantLinks, steps: &[String]| {
        assistant::parse_reply_with(&format!("[{}]", steps.join(",")), links)
    };
    let remove =
        |number: usize| format!(r#"{{"operation":"remove_shared_filter","number":{number}}}"#);
    let info = r#"{"operation":"info","text":"North"}"#.to_owned();
    let steps = [step(VILLAGES, "district", "North"), info, remove(1)];
    let reply = parse(&links, &steps).unwrap();
    // The view's own steps stay beside what they were given as.
    assert_eq!((reply.steps.len(), reply.given.len()), (1, 1));
    assert_eq!(reply.given[0]["operation"], "info");
    let changes = [
        SharedChange::Add {
            dataset: VILLAGES.into(),
            filter: filter("North"),
        },
        SharedChange::Remove {
            dataset: VILLAGES.into(),
            filter: filter("South"),
        },
    ];
    assert_eq!(reply.shared, changes);
    let counted = links.count_shared(&reply.shared).unwrap();
    let kept = counted[0].as_ref().unwrap();
    assert!(
        kept.starts_with("It keeps 3 of the 6 rows of Villages"),
        "{kept}"
    );
    assert_eq!(counted[1], None);

    // A value written another way keeps nothing; one of another type does
    // not fit. Neither says what is in the data, or where it is.
    let number = step(VILLAGES, "people", "many");
    for (step, says) in [
        (step(VILLAGES, "district", "north"), "keeps no rows"),
        (number, "does not fit"),
    ] {
        let reply = parse(&links, &[step]).unwrap();
        let error = links.count_shared(&reply.shared).unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(says), "{error}");
        let place = temp.path().to_str().unwrap();
        assert!(
            !error.contains(place) && !error.contains("North"),
            "{error}"
        );
    }
    for (step, says) in [
        (step(VISITS, "hhid", "H01"), "no shared filter can go on"),
        (step(VILLAGES, "stove", "wood"), "has no column"),
        (step(VILLAGES, "district", "South"), "in use already"),
        (remove(2), "there is no shared filter 2"),
        (remove(0), "there is no shared filter 0"),
    ] {
        let error = format!("{:#}", parse(&links, &[step]).unwrap_err());
        assert!(error.contains(says), "{error}");
    }

    // Where its steps are not seen first, or links are off, it can only know.
    let unseen = read(&offer, false);
    let text = prompt(&unseen);
    assert!(text.contains("They keep 1152 of the 2304 rows"));
    assert!(!text.contains("filter_all"));
    assert!(parse(&unseen, &[remove(1)]).is_err());
    let off = SharingOffer { on: false, ..offer };
    let off = read(&off, true);
    let text = prompt(&off);
    assert!(!text.contains("filter_all") && text.contains("links are off"));
    let error = parse(&off, &[remove(1)]).unwrap_err().to_string();
    assert!(error.contains("links are off"), "{error}");
}
