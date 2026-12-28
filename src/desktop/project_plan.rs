//! The Analysis assistant for a whole project: it plans views of any of the
//! project's datasets, and those the user chooses are kept in the project as
//! they are made.
//!
//! Its window is the one of a dataset, drawn with the state here.
use super::analysis_window::{MadeFor, MakeEvent, Making};
use super::shared_filters::Hindrance;
use super::*;
use crate::{
    assistant::{
        analysis::MadeView,
        links::AssistantLinks,
        project_plan::{PlanDataset, PlanProject, PlanView},
    },
    linked::pairs::LinkShape,
    projects::{Project, ProjectLink},
    view_bundle::unique_name,
};

/// The project as an assistant is told of it, and where each dataset's data
/// is, by name, for as long as it is read.
#[derive(Default)]
pub(super) struct Gathered {
    pub(super) plan: PlanProject,
    workspaces: BTreeMap<String, PathBuf>,
    _keep: Vec<project::ProjectWorkspace>,
}

impl Desktop {
    /// Whether there is anything to plan views of.
    pub(super) fn can_plan(&self) -> bool {
        self.open.document.is_some() || self.can_plan_project()
    }

    fn can_plan_project(&self) -> bool {
        let project = self.projects.project.as_ref();
        project.is_some_and(|project| !project.datasets().is_empty())
    }

    /// Open the Analysis assistant, for the whole project or the dataset
    /// shown.
    pub(super) fn open_analysis(&mut self, of_project: bool) {
        let of_project = (of_project || self.open.document.is_none()) && self.can_plan_project();
        self.projects.analysis.open = of_project;
        self.projects.analysis.of_project = of_project;
        self.open.analysis.open = !of_project;
    }

    /// The choice of what to plan views of, in a dataset of a project.
    pub(super) fn analysis_scope(&mut self, ui: &mut egui::Ui) {
        if !self.can_plan_project() {
            return;
        }
        let shown = self.project_name_of(&self.open);
        ui.horizontal_wrapped(|ui| {
            ui.label("Plan views of");
            let analysis = &mut self.open.analysis;
            let own = shown.unwrap_or_else(|| "the dataset shown".into());
            let has_own = self.open.document.is_some();
            ui.add_enabled_ui(has_own, |ui| {
                ui.selectable_value(&mut analysis.of_project, false, own);
            });
            ui.selectable_value(&mut analysis.of_project, true, "The whole project");
        });
        ui.add_space(4.0);
    }

    /// Show the other window once the choice in one of them says so. A
    /// request typed goes along if the other has none.
    pub(super) fn switch_analysis(&mut self) {
        let (project, own) = (&mut self.projects.analysis, &mut self.open.analysis);
        let to_project = own.open && own.of_project;
        let to_own = project.open && !project.of_project;
        own.of_project = false;
        project.of_project = true;
        if to_project || to_own {
            let (from, to) = if to_project {
                (own, project)
            } else {
                (project, own)
            };
            from.open = false;
            to.open = true;
            if to.request.trim().is_empty() {
                to.request.clone_from(&from.request);
            }
        }
    }

    pub(super) fn about_project(&mut self, ui: &mut egui::Ui) {
        ui.weak(
            "Ask which views would answer a question about the whole project. The assistant \
             reads the datasets' info texts, their columns, the links between them and the \
             project's views, never the readings, and proposes views to make. Those you \
             choose are kept in the project.",
        );
        let Some(project) = &self.projects.project else {
            return;
        };
        if project.links().is_empty() && project.datasets().len() > 1 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The project's datasets are not linked, so no view can use more than one. \
                 Link them on the project's screen first.",
            );
        }
        let undescribed: Vec<_> = self
            .datasets()
            .filter(|dataset| {
                let document = dataset.document.as_ref();
                document.is_some_and(|document| document.info().trim().is_empty())
            })
            .filter_map(|dataset| self.project_name_of(dataset))
            .collect();
        if !undescribed.is_empty() {
            ui.add_space(4.0);
            ui.weak(format!(
                "Without an info text: {}. Saying what a dataset holds and how it was \
                 collected, in its Info tab, helps the assistant plan.",
                undescribed.join(", ")
            ));
        }
    }

    /// The names of the project's datasets, and of its views with the
    /// dataset of each.
    pub(super) fn project_names(&self) -> (Vec<String>, Vec<(String, String)>) {
        let Some(project) = &self.projects.project else {
            return Default::default();
        };
        let datasets = project.datasets().iter();
        let views = project.views().iter();
        (
            datasets.map(|dataset| dataset.name.clone()).collect(),
            views
                .map(|(name, view)| (name.clone(), view.dataset.clone()))
                .collect(),
        )
    }

    /// What keeps the project's datasets from being used in each other's
    /// views, until the user chooses.
    pub(super) fn project_hindrances(&self) -> Vec<Hindrance> {
        let Some(project) = &self.projects.project else {
            return Vec::new();
        };
        let mut hindrances: Vec<Hindrance> = Vec::new();
        for dataset in project.datasets() {
            for hindrance in self.offers_in(project, &dataset.name).1 {
                // From either end it is one choice.
                let same = |other: &Hindrance| match (other, &hindrance) {
                    (Hindrance::Ways { between: a, .. }, Hindrance::Ways { between: b, .. }) => {
                        a.iter().all(|name| b.contains(name))
                    }
                    (other, hindrance) => other == hindrance,
                };
                if !hindrances.iter().any(same) {
                    hindrances.push(hindrance);
                }
            }
        }
        hindrances
    }

    /// The project as it is now: its open datasets as they are open, the
    /// others from their files.
    pub(super) fn gather_project(&self) -> Result<Gathered> {
        let project = self.projects.project.as_ref();
        let project = project.context("No project is open")?;
        let mut gathered = Gathered::default();
        for dataset in project.datasets() {
            let name = &dataset.name;
            match self.gather_dataset(project, name, &mut gathered) {
                Ok(dataset) => gathered.plan.datasets.push(dataset),
                Err(error) => {
                    let why = error.root_cause().to_string();
                    gathered.plan.unread.push((name.clone(), why));
                }
            }
        }
        for pair in project_map::pairs_of(project) {
            for (name, link) in &pair.links {
                let shape = self.projects.links.map.shape(&pair, name);
                let shape = shape.and_then(|shape| shape.as_ref().ok());
                gathered.plan.links.push(format!(
                    "{name}: {} to {}{}",
                    link.from,
                    link.to,
                    shape.map_or(String::new(), |shape| shape_in_words(shape, link))
                ));
            }
        }
        if project.links_on() {
            gathered.plan.filters = project.shared_filters().to_vec();
        }
        for (name, view) in project.views() {
            let mut datasets = gathered.plan.datasets.iter();
            let dataset = datasets.find(|dataset| dataset.name == view.dataset);
            let workspace = gathered.workspaces.get(&view.dataset);
            if let Some((dataset, workspace)) = dataset.zip(workspace) {
                let opened = project.open_view(view, workspace, &dataset.revision);
                gathered.plan.views.push(PlanView {
                    name: name.clone(),
                    dataset: view.dataset.clone(),
                    history: opened.history,
                });
            }
        }
        Ok(gathered)
    }

    fn gather_dataset(
        &self,
        project: &Project,
        name: &str,
        gathered: &mut Gathered,
    ) -> Result<PlanDataset> {
        let path = project.path_of(name).context("It has no file")?;
        let open = self
            .dataset_of(&path)
            .and_then(|at| self.datasets().nth(at))
            .and_then(|open| open.document.as_ref().zip(open.revision.as_ref()));
        let (workspace, info, revision) = match open {
            Some((document, revision)) => (
                document.workspace.clone(),
                document.info().to_owned(),
                Arc::clone(revision),
            ),
            None => {
                anyhow::ensure!(path.is_file(), "its file is missing");
                let (document, revision, keep) = project::open(&path)?;
                gathered._keep.push(keep);
                let info = document.info().to_owned();
                (document.workspace, info, Arc::new(revision))
            }
        };
        let (offers, _) = self.offers_in(project, name);
        let links = AssistantLinks::read(&workspace, &offers, false);
        gathered.workspaces.insert(name.to_owned(), workspace);
        Ok(PlanDataset {
            name: name.to_owned(),
            info,
            revision,
            links,
        })
    }

    /// Keep the ticked views in the project with only their info texts, and
    /// their requests for their Assistant sections.
    pub(super) fn add_project_plan(&mut self) -> Result<()> {
        let edited = self.open.analysis.plan.as_ref();
        let edited = edited.context("There is no plan")?;
        let (chosen, places) = (edited.chosen(), edited.places());
        let gathered = self.gather_project()?;
        let mut added = 0;
        let mut problems = Vec::new();
        for (view, place) in gathered.plan.start_views(&chosen)?.into_iter().zip(places) {
            match self.keep_planned(&gathered, &view) {
                Ok(_) => {
                    added += 1;
                    if let Some(edited) = &mut self.open.analysis.plan {
                        edited.ticked[place] = false;
                    }
                }
                Err(error) => problems.push(format!("{error:#}")),
            }
        }
        self.projects.shown = true;
        self.error = !problems.is_empty();
        self.status = format!(
            "Added {added} views to the project. Open one to ask for its steps. {}",
            problems.join(" ")
        );
        Ok(())
    }

    /// Keep a planned view in the project. Returns its name there.
    fn keep_planned(&mut self, gathered: &Gathered, view: &MadeView) -> Result<String> {
        let problem = || view.summary.clone();
        anyhow::ensure!(view.made, problem());
        let dataset = view.dataset.as_deref().with_context(problem)?;
        let workspace = gathered.workspaces.get(dataset).with_context(problem)?;
        let project = self.projects.project.as_ref();
        let project = project.context("No project is open")?;
        let name = unique_name(&view.name, |name| project.view(name).is_some());
        let kept = project.view_of(dataset, workspace, &view.history)?;
        self.add_view(&name, kept)?;
        if !view.complete {
            let requests = &mut self.projects.planned_requests;
            requests.insert(name.clone(), view.request.clone());
        }
        Ok(name)
    }

    /// Make the ticked views in the background, asking the model for each
    /// one's steps in turn.
    pub(super) fn make_project_plan(&mut self, ctx: &egui::Context) -> Result<()> {
        let edited = self.open.analysis.plan.as_ref();
        let edited = edited.context("There is no plan")?;
        let (plan, indices) = (edited.chosen(), edited.places());
        let gathered = Arc::new(self.gather_project()?);
        let style = self.app_settings.assistant.style();
        let (connection, key) = self.model_to_ask();
        let model = connection.model.trim().to_owned();
        self.status = format!("Making {} views with {model}…", indices.len());
        self.error = false;
        let of = MadeFor::Project(Arc::clone(&gathered));
        let making = Making::start(ctx, model, of, indices, move |stop, made| {
            let key = key.as_deref();
            let asked = Some(&connection);
            gathered
                .plan
                .make_views(asked, key, &plan, style, stop, made)
        });
        self.open.analysis.making = Some(making);
        Ok(())
    }

    /// Keep each view made since the last frame in the project, and finish
    /// when all are.
    pub(super) fn collect_project_views(&mut self) {
        while let Some(making) = &self.projects.analysis.making {
            let MadeFor::Project(gathered) = &making.of else {
                return;
            };
            let gathered = Arc::clone(gathered);
            let Some(event) = making.next() else {
                return;
            };
            match event {
                MakeEvent::Made(view) => {
                    let mut summary = view.summary.clone();
                    let kept = if view.made {
                        self.keep_planned(&gathered, &view)
                    } else {
                        Err(anyhow::anyhow!("{summary}"))
                    };
                    let analysis = &mut self.projects.analysis;
                    let making = analysis.making.as_mut().unwrap();
                    let place = making.indices.get(making.done).copied();
                    making.done += 1;
                    let complete = view.complete && kept.is_ok();
                    match kept {
                        Ok(name) => {
                            making.opened += 1;
                            if name != view.name {
                                summary.push_str(&format!(" Kept as “{name}”."));
                            }
                            let ticked = analysis.plan.as_mut().zip(place);
                            let ticked = ticked.and_then(|(plan, at)| plan.ticked.get_mut(at));
                            if let Some(ticked) = ticked {
                                *ticked = false;
                            }
                        }
                        Err(error) if view.made => {
                            summary = format!("{}: not kept. {error:#}", view.name);
                        }
                        Err(_) => {}
                    }
                    making
                        .report
                        .push(views_file::ImportedView::new(summary, complete));
                    self.status = format!(
                        "Making views with {}: {} of {} done…",
                        making.model,
                        making.done,
                        making.indices.len()
                    );
                }
                MakeEvent::Finished(result) => {
                    let mut making = self.projects.analysis.making.take().unwrap();
                    let (made, total) = (making.opened, making.indices.len());
                    let complete = making.report.iter();
                    let complete = complete.filter(|line| line.is_complete()).count();
                    self.status = match &result {
                        Ok(()) => format!(
                            "Made {made} of {total} views; {complete} in full. They are under \
                             Views on the project's screen. Those not made in full have their \
                             request in their Assistant section."
                        ),
                        Err(error) => format!("{error:#}. Made {made} of {total} views."),
                    };
                    self.error = result.is_err() || complete < total;
                    self.projects.shown |= made > 0;
                    if !making.report.is_empty() {
                        self.views_report = Some(std::mem::take(&mut making.report));
                    }
                }
            }
        }
    }
}

/// `, many to one; 2256 of 2304 rows of Monitors and … have a match`.
fn shape_in_words(shape: &LinkShape, link: &ProjectLink) -> String {
    if shape.stopped {
        return format!(", {}", shape.label());
    }
    let [from, to] = shape.matched;
    let [from_rows, to_rows] = shape.rows;
    format!(
        ", {}; {from} of {from_rows} rows of {} and {to} of {to_rows} of {} have a match",
        shape.label(),
        link.from,
        link.to
    )
}

#[cfg(test)]
mod tests {
    use super::super::analysis_window::{tests::serve, EditedPlan};
    use super::*;
    use crate::{
        assistant::{
            analysis::{Plan, PlannedView},
            connection::Connection,
        },
        demo::project::{create_in, HOUSEHOLDS, MONITORS, STOVE_VIEW, VILLAGES},
    };

    fn wait(app: &mut Desktop) {
        let deadline = std::time::Instant::now() + crate::desktop::TEST_LIMIT;
        while app.job.is_some() && std::time::Instant::now() < deadline {
            app.poll();
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.job.is_none() && !app.error, "{}", app.status);
    }

    fn planned(name: &str, dataset: Option<&str>, start_from: Option<&str>) -> PlannedView {
        PlannedView {
            name: name.into(),
            dataset: dataset.map(Into::into),
            layout: None,
            start_from: start_from.map(Into::into),
            info: format!("About {name}."),
            request: format!("Make {name}."),
        }
    }

    fn frame(app: &mut Desktop) {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.analysis_window(ctx));
    }

    #[test]
    fn a_whole_project_is_planned_and_its_views_kept_in_it() -> Result<()> {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir()?;
        let mut app = Desktop::default();
        app.open_project(&ctx, &create_in(temp.path())?);
        wait(&mut app);
        app.follow_shared_filters(&ctx);

        // The window for a dataset turns to the project, with the request.
        app.open_analysis(false);
        assert!(app.open.analysis.open && !app.projects.analysis.open);
        app.open.analysis.request = "Compare the stoves".into();
        frame(&mut app);
        app.open.analysis.of_project = true;
        app.switch_analysis();
        assert!(!app.open.analysis.open && app.projects.analysis.open);
        assert_eq!(app.projects.analysis.request, "Compare the stoves");
        frame(&mut app);
        assert!(app.projects.analysis.open && app.projects.analysis.of_project);

        let prompt = app.gather_project()?.plan.prompt("Compare the stoves")?;
        for expected in [
            "about their whole project",
            "Its datasets: Villages, Households, Visits, Monitors.\n",
            "- household monitored: Monitors to Households",
            "\n# Dataset: Monitors\n\n1 sources",
            "2304 readings",
            "- `stove`: text\n",
            "## Links that a view of Monitors can use\n\n- \"household monitored, to Households\": \
             a row of Households matches where",
            "- \"Villages, through Households\": ",
            &format!("- \"{STOVE_VIEW}\" (of Monitors, full layout; steps: "),
            "# Request\n\nCompare the stoves\n",
        ] {
            assert!(prompt.contains(expected), "{expected} missing from:\n{prompt}");
        }
        assert!(!prompt.contains("Views of the dataset"));
        assert!(!prompt.contains(temp.path().to_str().unwrap()));

        // A plan is checked across the datasets.
        let plan = |views| {
            EditedPlan::new(Plan {
                views,
                ..Plan::default()
            })
        };
        let (datasets, views) = app.project_names();
        let wrong = Plan {
            views: vec![
                planned("Nowhere", None, None),
                planned("Unknown", Some("Clinics"), None),
                planned(STOVE_VIEW, Some(MONITORS), None),
                planned("Other rows", Some(VILLAGES), Some(STOVE_VIEW)),
                planned("Same rows", None, Some("Other rows")),
            ],
            ..Plan::default()
        };
        let check = crate::assistant::project_plan::check_project_plan;
        let problems = check(&wrong, &datasets, &views).unwrap();
        for expected in [
            "View 3 is named \"PM2.5 by stove\", as a view of the project is",
            "View 1 (\"Nowhere\") does not say which dataset it is of",
            "View 2 (\"Unknown\") is of the dataset \"Clinics\", which is not one of",
            "View 4 (\"Other rows\") is of \"Villages\" but starts from \"PM2.5 by stove\", \
             which is of \"Monitors\".",
        ] {
            assert!(problems.contains(expected), "{expected}\n{problems}");
        }
        assert_eq!(problems.lines().count(), 4, "{problems}");

        // Without a model, views are added with their requests waiting.
        app.projects.analysis.plan = Some(plan(vec![
            planned("Homes", Some(HOUSEHOLDS), None),
            planned("Left out", Some(HOUSEHOLDS), None),
            planned("Stoves again", None, Some(STOVE_VIEW)),
        ]));
        app.projects.analysis.plan.as_mut().unwrap().ticked[1] = false;
        frame(&mut app);
        let analysis = std::mem::take(&mut app.projects.analysis);
        let own = std::mem::replace(&mut app.open.analysis, analysis);
        app.add_project_plan()?;
        app.projects.analysis = std::mem::replace(&mut app.open.analysis, own);
        assert!(!app.error, "{}", app.status);
        assert!(app.status.starts_with("Added 2 views"), "{}", app.status);
        let project = app.projects.project.as_ref().unwrap();
        assert!(project.view("Left out").is_none());
        let homes = project.view("Homes").unwrap();
        assert_eq!((homes.dataset.as_str(), homes.steps.len()), (HOUSEHOLDS, 1));
        assert!(!homes.used.is_empty());
        let again = project.view("Stoves again").unwrap();
        let from = project.view(STOVE_VIEW).unwrap();
        assert_eq!(again.dataset, MONITORS);
        assert_eq!(again.steps[..from.steps.len()], from.steps[..]);
        assert_eq!(
            app.projects.analysis.plan.as_ref().unwrap().ticked,
            [false; 3]
        );
        app.act_on_view(&ctx, project_views::ViewAct::Open("Homes".into()))?;
        let (id, _) = app.open.project_views.iter().next().unwrap();
        assert_eq!(app.open.planned_requests[id], "Make Homes.");

        // With one, each is kept as made, by its own dataset's links.
        const REPLY: &str = r#"{"steps":[{"operation":"use_link",
            "link":"household monitored, to Households","columns":[{"column":"stove"}]},
            {"operation":"aggregate","specification":{"group_by":["stove"],"values":["pm25"],
            "statistics":["mean"],"time_basis":"source_local"}}],"explanation":"By stove."}"#;
        app.app_settings.assistant.connection = Connection {
            url: serve(REPLY),
            model: "fake".into(),
            constrain: false,
            corrections: 0,
            ..Connection::default()
        };
        app.projects.shown = false;
        app.projects.analysis.plan = Some(plan(vec![
            planned("By stove", Some(MONITORS), None),
            // Villages has no link of that name.
            planned("Of villages", Some(VILLAGES), None),
        ]));
        let analysis = std::mem::take(&mut app.projects.analysis);
        let own = std::mem::replace(&mut app.open.analysis, analysis);
        app.make_project_plan(&ctx)?;
        app.projects.analysis = std::mem::replace(&mut app.open.analysis, own);
        let deadline = std::time::Instant::now() + crate::desktop::TEST_LIMIT;
        while app.projects.analysis.making.is_some() && std::time::Instant::now() < deadline {
            app.collect_project_views();
            thread::sleep(std::time::Duration::from_millis(5));
        }
        let expected = "Made 2 of 2 views; 1 in full. They are under Views";
        assert!(app.status.starts_with(expected), "{}", app.status);
        assert!(app.projects.shown);
        assert_eq!(app.views_report.as_ref().unwrap().len(), 2);
        let project = app.projects.project.as_ref().unwrap();
        let made = project.view("By stove").unwrap();
        assert_eq!((made.dataset.as_str(), made.steps.len()), (MONITORS, 3));
        assert!(made.linked().contains(HOUSEHOLDS));
        assert_eq!(project.view("Of villages").unwrap().steps.len(), 1);
        assert_eq!(
            app.projects.planned_requests.keys().collect::<Vec<_>>(),
            ["Of villages", "Stoves again"]
        );
        // They open as any view of the project, and undo as its other steps.
        app.act_on_view(&ctx, project_views::ViewAct::Open("By stove".into()))?;
        assert!(!app.error, "{}", app.status);
        let project = app.projects.project.as_mut().unwrap();
        project.undo()?;
        assert!(project.view("Of villages").is_none());

        // Closing the project forgets its plan.
        app.projects.planned_requests.clear();
        app.close_project(&ctx);
        assert!(!app.projects.analysis.open && app.projects.analysis.plan.is_none());
        Ok(())
    }
}
