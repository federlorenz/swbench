//! The demo project built into the app: a small invented cooking study, as
//! four linked datasets, for trying links between datasets with. Its people,
//! places and readings are made up.
//!
//! It has gaps on purpose: household H07 had no visit in round 2, H12 no
//! monitor, and one monitor was in H25, which is not among the households.

use super::{general, history, plot};
use crate::{
    ingest::{
        table_import::{self, ImportFile, Role},
        ScanCancellation,
    },
    linked::{
        self, pairs::PlacedLink, shared::Hop, through::along, LinkColumn, LinkPair, LinkRule,
        LinkSummary, Several,
    },
    model::Document,
    plot_view::{PlotAxes, PlotEdit, PlotLegend, PlotType},
    project,
    project_versions::Versions,
    projects::{Project, ProjectLink, ProjectStep},
    table_view::{
        Aggregation, ColumnEdit, ColumnKind, Statistic, TableEdit, TableHistory, TimeBasis,
    },
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const VILLAGES: &str = "Villages";
pub const HOUSEHOLDS: &str = "Households";
pub const VISITS: &str = "Visits";
pub const MONITORS: &str = "Monitors";

/// Each household's mean PM2.5 in each round, by its stove.
pub const STOVE_VIEW: &str = "PM2.5 by stove";
/// Each village with its number of households and their mean PM2.5.
pub const VILLAGE_VIEW: &str = "Villages with their PM2.5";

/// The name of the project and its folder.
const NAME: &str = "Cooking study";

/// Its datasets, with where each is on the project's map.
const DATASETS: [(&str, &str, [f32; 2]); 4] = [
    (
        VILLAGES,
        include_str!("../../demo/project/Villages.csv"),
        [0.12, 0.5],
    ),
    (
        HOUSEHOLDS,
        include_str!("../../demo/project/Households.csv"),
        [0.42, 0.5],
    ),
    (
        VISITS,
        include_str!("../../demo/project/Visits.csv"),
        [0.8, 0.2],
    ),
    (
        MONITORS,
        include_str!("../../demo/project/Monitors.csv"),
        [0.8, 0.8],
    ),
];

/// What is said of each dataset, in its info text.
fn about(dataset: &str) -> &'static str {
    match dataset {
        VILLAGES => "The six villages of an invented cooking study, one row each.",
        HOUSEHOLDS => {
            "The 24 households taking part, four in each village, one row each, with the stove \
             they mostly cook on. The study asks whether the stove changes the PM2.5 in the \
             kitchen."
        }
        VISITS => {
            "The nurses' visits to the households, one row each, in two rounds: March and May \
             2026. H07 was not visited in round 2."
        }
        _ => {
            "PM2.5 (µg/m³) and carbon monoxide (ppm) in the kitchens, every 30 minutes for a day \
             in each round. H12 had no monitor in round 2, and one monitor was in H25, which is \
             not among the households."
        }
    }
}

/// Its links: name, from, to and the columns they match by.
const LINKS: [(&str, &str, &str, &[&str]); 4] = [
    ("village of household", HOUSEHOLDS, VILLAGES, &["village"]),
    ("household visited", VISITS, HOUSEHOLDS, &["hhid"]),
    ("household monitored", MONITORS, HOUSEHOLDS, &["hhid"]),
    ("visit of monitor", MONITORS, VISITS, &["hhid", "round"]),
];

/// Make the project in a new folder of its own under the system's temporary
/// folder, and return its folder. Each is new, so that what was done in one
/// opened before stays there.
pub fn create() -> Result<PathBuf> {
    let folder = tempfile::Builder::new()
        .prefix("swbench-demo-")
        .tempdir()
        .context("Could not make a folder for the demo project")?;
    let project = create_in(folder.path())?;
    let _ = folder.keep();
    Ok(project)
}

/// Make the project in `folder`, and return its own folder there.
pub fn create_in(folder: &Path) -> Result<PathBuf> {
    let folder = folder.join(NAME);
    let mut made = Project::create(&folder)?;
    for (name, table, _) in DATASETS {
        let file = folder.join(format!("{name}.swb"));
        import(name, table, &file)?;
        made.push(made.adding(&file)?)?;
    }
    for (name, from, to, columns) in LINKS {
        made.push(ProjectStep::SetLink {
            name: name.into(),
            was: None,
            link: link(from, to, columns),
        })?;
    }
    let places = DATASETS.map(|(name, _, place)| (name.to_owned(), place));
    made.place_on_map(places.into())?;
    made.push(ProjectStep::SetLinksOn { on: true })?;
    for (name, dataset, edits) in [
        (STOVE_VIEW, MONITORS, by_stove as Edits),
        (VILLAGE_VIEW, VILLAGES, by_village as Edits),
    ] {
        let file = made.path_of(dataset).context("The demo has it")?;
        let (document, revision, _workspace) = project::open(&file)?;
        let steps = edits(&made, &document.workspace)?;
        let mut view = made.view_of(dataset, &document.workspace, &steps)?;
        view.used = Versions::default().checked(&made, &view, Some(&revision));
        made.push(ProjectStep::SetView {
            name: name.into(),
            view,
        })?;
    }
    Ok(folder)
}

type Edits = fn(&Project, &Path) -> Result<TableHistory>;

/// Import a table as the dataset file `file`.
fn import(name: &str, table: &str, file: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join(format!("{name}.csv"));
    std::fs::write(&path, table)?;
    let cancel = ScanCancellation::default();
    let source = ImportFile { path, sheet: None };
    let (_, mut plan) = table_import::read(&source, None, &cancel)?;
    for column in &mut plan.columns {
        if column.role != Role::Timestamp {
            column.role = Role::Measurement;
        }
    }
    plan.unprefixed = true;
    let cache = temp.path().join("cache");
    let revision = table_import::import(&plan, &cache, &cancel)?;
    let mut document = Document::new(cache.canonicalize()?, revision.id.clone());
    document.set_info(about(name));
    project::save(file, &document, &revision)?;
    Ok(())
}

fn link(from: &str, to: &str, columns: &[&str]) -> ProjectLink {
    ProjectLink {
        from: from.into(),
        to: to.into(),
        view: None,
        pairs: columns
            .iter()
            .map(|column| LinkPair {
                column: (*column).into(),
                other: (*column).into(),
                rule: LinkRule::Equal,
                within: None,
            })
            .collect(),
        condition: None,
        several: Several::Stop,
        once: false,
    }
}

/// The step that brings `column` in by the project's links, each followed
/// forward or back.
fn bring(
    project: &Project,
    workspace: &Path,
    way: &[(&str, bool)],
    column: LinkColumn,
    several: Several,
) -> Result<TableEdit> {
    let hops = way
        .iter()
        .map(|(name, forward)| {
            let mut links = project.links().iter();
            let (_, rule) = links
                .find(|(link, _)| link == name)
                .with_context(|| format!("The demo has no link {name}"))?;
            let file = |name: &str| project.path_of(name).context("The demo has it");
            Ok(Hop {
                link: PlacedLink {
                    from: file(&rule.from)?,
                    to: file(&rule.to)?,
                    rule: rule.clone(),
                },
                forward: *forward,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let link = along(&hops, vec![column], several, |file| {
        linked::reference(workspace, file)
    })?;
    Ok(TableEdit::ColumnValues {
        edit: ColumnEdit::Link {
            link: Box::new(link),
        },
    })
}

fn column(column: &str, name: &str, kind: ColumnKind, summary: Option<LinkSummary>) -> LinkColumn {
    LinkColumn {
        column: column.into(),
        name: name.into(),
        kind,
        summary,
    }
}

fn info(text: &str) -> TableEdit {
    TableEdit::Info { text: text.into() }
}

fn by_stove(project: &Project, workspace: &Path) -> Result<TableHistory> {
    history(vec![
        bring(
            project,
            workspace,
            &[("household monitored", true)],
            column("stove", "stove", ColumnKind::Text, None),
            Several::Stop,
        )?,
        TableEdit::Aggregate {
            specification: Aggregation {
                group_by: vec!["stove".into(), "hhid".into(), "round".into()],
                values: vec!["pm25".into()],
                statistics: vec![Statistic::Mean],
                time: None,
                calendar: None,
                completeness: None,
                events: None,
                threshold: None,
                time_basis: TimeBasis::SourceLocal,
                confidence: Aggregation::DEFAULT_CONFIDENCE,
                empty_windows: false,
                skip_nonpositive: false,
            },
        },
        general(PlotType::Box, "stove", "pm25_mean"),
        plot(PlotEdit::Axes {
            settings: PlotAxes {
                x_title: "Stove".into(),
                y_title: "Mean PM2.5 over a day (µg/m³)".into(),
                y_min: "0".into(),
                ..PlotAxes::default()
            },
        }),
        plot(PlotEdit::Legend {
            settings: PlotLegend {
                show: false,
                ..PlotLegend::default()
            },
        }),
        info(
            "The mean of each household's day of readings, by the stove that Households gives \
             for it. H25 is not among the households, so its stove \
             is blank and the plot leaves it out.",
        ),
    ])
}

fn by_village(project: &Project, workspace: &Path) -> Result<TableHistory> {
    let homes = ("village of household", false);
    let monitors = ("household monitored", false);
    history(vec![
        bring(
            project,
            workspace,
            &[homes],
            column(
                "hhid",
                "households",
                ColumnKind::Number,
                Some(LinkSummary::Count),
            ),
            Several::Summarise,
        )?,
        bring(
            project,
            workspace,
            &[homes, monitors],
            column(
                "pm25",
                "pm25_mean",
                ColumnKind::Number,
                Some(LinkSummary::Mean),
            ),
            Several::Summarise,
        )?,
        TableEdit::Columns {
            fields: Some(
                ["village", "district", "people", "households", "pm25_mean"]
                    .map(String::from)
                    .into(),
            ),
        },
        info(
            "Each village's number of households, and the mean of all the readings of their \
             monitors, found through Households.",
        ),
    ])
}
