//! Plans of a whole project: views of any of its datasets, that bring in
//! columns of the others by the project's links. They are made as a
//! dataset's plan is, and kept in the project.
use super::{
    analysis::{
        ask_with, check_against, instructions, layouts_section, make_from, project_plan_format,
        view_section, MadeView, Plan, PlanLayout, PlannedView, Sources,
    },
    connection::{Attempt, Connection},
    dataset_facts,
    links::AssistantLinks,
    sharing::in_use,
    PromptParts, PromptStyle,
};
use crate::{
    model::Revision,
    table_view::{OwnedFilter, TableHistory},
};
use anyhow::Result;
use std::sync::Arc;

/// What an assistant plans the views of a project from.
#[derive(Default)]
pub struct PlanProject {
    pub datasets: Vec<PlanDataset>,
    /// The project's links, a sentence each.
    pub links: Vec<String>,
    /// The shared filters in use, each with its dataset; none if links are
    /// off.
    pub filters: Vec<(String, OwnedFilter)>,
    pub views: Vec<PlanView>,
    /// The datasets that can't be read, and why.
    pub unread: Vec<(String, String)>,
}

pub struct PlanDataset {
    pub name: String,
    /// What the user says of it.
    pub info: String,
    pub revision: Arc<Revision>,
    /// The links that a view of it can use.
    pub links: AssistantLinks,
}

/// A view that the project has already.
pub struct PlanView {
    pub name: String,
    pub dataset: String,
    pub history: TableHistory,
}

/// How plans are made, beyond what the format's descriptions say.
const GUIDE: &str = "\
- Base the plan on the datasets' descriptions, their columns, the links \
between them and the request. Use only datasets, columns, groups and values \
that are listed below. If a description and the columns disagree, trust the \
columns and say so in the notes.
- Each view starts from the rows of one dataset, which it names in \
`dataset`. It can bring in columns of the others only by the links listed \
under that dataset: its request says which link to use, by its exact name, \
and which columns to bring in, before what to do with them.
- Start from the dataset with a row for each thing measured, and bring in \
what those rows belong to. To compare readings by a property of the place \
they were taken in, start from the readings, bring in the property, then \
aggregate; do not start from the places.
- A link stops at a row that matches several rows, unless it says what to \
do then: that is for the user to decide. So use a link from the side where \
each row matches one at most, such as from readings to the place they were \
taken in, and leave out summaries of several matches.
- Cover the datasets that the request is about, not only the largest. For \
an overview, say what each holds and how complete it is, and which rows of \
one have no match in another, before views that compare.
- Make each view answer one question. Propose as many views as the request \
needs: usually 3 to 10, and one when it asks for one thing.
- Each view is one table with at most one plot. To show the same thing two \
ways, such as a table of means and a plot of them, propose two views, the \
second starting from the first.
- Write each request so it can be done without this plan: name columns \
exactly as listed, and say which filters, new columns, groups, time windows \
and statistics to use, and which plot, with what on each axis and what \
colours or panels separate. Ask only for what the steps below can do.
- A view can start from another with `start_from`, taking its dataset, steps \
and columns: a view of the project, or an earlier view of the plan.
- If the request cannot be answered with these datasets, reply with no views \
and say why in the explanation.
";

/// An example plan, with made-up datasets, to show the form a reply takes.
fn example() -> Result<String> {
    let plan = Plan {
        explanation: "Checks how complete the loggers' records are, then compares \
                      temperature between types of building."
            .into(),
        notes: "Whether types of building differ significantly needs a statistical test, \
                which these views do not do."
            .into(),
        views: vec![
            PlannedView {
                name: "Completeness by logger".into(),
                dataset: Some("Loggers".into()),
                layout: Some(PlanLayout::Simplified),
                start_from: None,
                info: "The share of expected readings each logger recorded, day by day. \
                       Days well below 100% have gaps."
                    .into(),
                request: "Aggregate `temperature` by `logger` in 1-day windows with the \
                          completeness statistic, and plot it as a heatmap with \
                          window_start on X and logger on Y."
                    .into(),
            },
            PlannedView {
                name: "Temperature by type of building".into(),
                dataset: Some("Loggers".into()),
                layout: Some(PlanLayout::Simplified),
                start_from: None,
                info: "Mean temperature at each logger, by the type of building it was in, \
                       taken from Buildings. Loggers in no listed building have a blank \
                       type."
                    .into(),
                request: "Use the link \"placed in, to Buildings\" to bring in `type`. Then \
                          aggregate `temperature` by `type` and `logger` with the mean, and \
                          plot temperature_mean as a box plot with type on X."
                    .into(),
            },
        ],
    };
    Ok(format!(
        "Request: Compare temperatures between types of building\nReply: {}\n",
        serde_json::to_string(&plan)?
    ))
}

impl PlanProject {
    pub fn prompt_parts(&self, request: &str) -> Result<PromptParts> {
        Ok(PromptParts {
            fixed: instructions(&project_plan_format(), "project", GUIDE, &example()?)?,
            view: self.context(request)?,
        })
    }

    /// The whole prompt, as copied for a chat assistant.
    pub fn prompt(&self, request: &str) -> Result<String> {
        let parts = self.prompt_parts(request)?;
        Ok(parts.fixed + &parts.view)
    }

    /// What the project holds: its datasets, each with its description,
    /// columns and links, its views and the request.
    fn context(&self, request: &str) -> Result<String> {
        let names: Vec<_> = self.datasets.iter().map(|of| of.name.as_str()).collect();
        let mut text = format!("# Project\n\nIts datasets: {}.\n", names.join(", "));
        for (name, why) in &self.unread {
            text.push_str(&format!(
                "It also has {name}, which can't be used now: {why}\n"
            ));
        }
        if self.links.is_empty() {
            text.push_str("No links between them: each view can only use its own dataset.\n");
        } else {
            text.push_str("Its links between them:\n");
            for link in &self.links {
                text.push_str(&format!("- {link}\n"));
            }
        }
        for dataset in &self.datasets {
            text.push_str(&format!("\n# Dataset: {}\n\n", dataset.name));
            dataset_facts(&mut text, &dataset.revision);
            match dataset.info.trim() {
                "" => text.push_str("The user has not described it.\n"),
                info => text.push_str(&format!("The user says of it:\n{info}\n")),
            }
            let asked = format!("{request} {}", dataset.info);
            layouts_section(&mut text, "##", &dataset.revision, &asked, false)?;
            let links = dataset.links.listed();
            if !links.is_empty() {
                text.push_str(&format!(
                    "\n## Links that a view of {} can use\n\n{links}",
                    dataset.name
                ));
            }
        }
        text.push_str(&in_use(&self.filters));
        text.push_str("\n# Views of the project\n\n");
        if self.views.is_empty() {
            text.push_str("None yet.\n");
        }
        for view in &self.views {
            if let Some(dataset) = self.dataset(&view.dataset) {
                let of = Some(view.dataset.as_str());
                view_section(&mut text, &view.name, of, &view.history, &dataset.revision);
            }
        }
        text.push_str(&format!("\n# Request\n\n{}\n", request.trim()));
        Ok(text)
    }

    fn dataset(&self, name: &str) -> Option<&PlanDataset> {
        self.datasets.iter().find(|dataset| dataset.name == name)
    }

    /// What is wrong with a plan, if anything.
    pub fn check(&self, plan: &Plan) -> Option<String> {
        let datasets = self.datasets.iter().map(|of| of.name.clone());
        let datasets: Vec<_> = datasets.collect();
        let views = self.views.iter();
        let views = views.map(|view| (view.name.clone(), view.dataset.clone()));
        check_project_plan(plan, &datasets, &views.collect::<Vec<_>>())
    }

    /// Ask the model for a plan; see [`super::analysis::ask_for_plan`].
    pub fn ask(
        &self,
        connection: &Connection,
        key: Option<&str>,
        parts: PromptParts,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Attempt<Plan>> {
        let check = |plan: &Plan| self.check(plan);
        let format = project_plan_format();
        ask_with(connection, key, parts, &format, &check, cancelled)
    }

    /// Make each view of the plan; see [`super::analysis::make_views`]. With
    /// no `connection`, none has more than its info text.
    pub fn make_views(
        &self,
        connection: Option<&Connection>,
        key: Option<&str>,
        plan: &Plan,
        style: PromptStyle,
        cancelled: &dyn Fn() -> bool,
        made: impl FnMut(MadeView),
    ) -> Result<()> {
        let sources = Sources {
            whole: "project",
            existing: &|name| {
                let view = self.views.iter().find(|view| view.name == name)?;
                Some((Some(view.dataset.clone()), view.history.clone()))
            },
            place: &|name| {
                let dataset = self.dataset(name?)?;
                Some((&*dataset.revision, &dataset.links))
            },
        };
        let asked = connection.map(|connection| (connection, key));
        make_from(asked, plan, &sources, style, cancelled, made)
    }

    /// Start each view of the plan with only its info text, after the steps
    /// of the view it starts from.
    pub fn start_views(&self, plan: &Plan) -> Result<Vec<MadeView>> {
        let mut views = Vec::new();
        let style = PromptStyle::Full;
        self.make_views(None, None, plan, style, &|| false, |view| views.push(view))?;
        Ok(views)
    }
}

/// As [`super::analysis::check_plan`], and views of datasets that the project
/// does not have. `views` are the project's, each with its dataset.
pub fn check_project_plan(
    plan: &Plan,
    datasets: &[String],
    views: &[(String, String)],
) -> Option<String> {
    let names: Vec<_> = views.iter().map(|(name, _)| name.clone()).collect();
    let mut problems: Vec<String> = check_against(plan, &names, "project").into_iter().collect();
    for (index, view) in plan.views.iter().enumerate() {
        let (number, name) = (index + 1, view.name.trim());
        let own = given(&view.dataset);
        let Some(base) = given(&view.start_from) else {
            match own {
                None => problems.push(format!(
                    "View {number} (\"{name}\") does not say which dataset it is of; give one \
                     of {datasets:?} in \"dataset\"."
                )),
                Some(own) if !datasets.iter().any(|dataset| dataset == own) => {
                    problems.push(format!(
                        "View {number} (\"{name}\") is of the dataset \"{own}\", which is not \
                         one of {datasets:?}."
                    ));
                }
                Some(_) => {}
            }
            continue;
        };
        let of = dataset_of(&plan.views[..index], views, base);
        if let Some((own, of)) = own.zip(of).filter(|(own, of)| own != of) {
            problems.push(format!(
                "View {number} (\"{name}\") is of \"{own}\" but starts from \"{base}\", which \
                 is of \"{of}\"."
            ));
        }
    }
    (!problems.is_empty()).then(|| problems.join("\n"))
}

fn given(text: &Option<String>) -> Option<&str> {
    let text = text.as_deref()?.trim();
    (!text.is_empty()).then_some(text)
}

/// The dataset of the view called `name`: one of the `earlier` ones of a
/// plan, or of the project's `views`.
pub fn dataset_of<'a>(
    earlier: &'a [PlannedView],
    views: &'a [(String, String)],
    name: &str,
) -> Option<&'a str> {
    let place = earlier.iter().position(|view| view.name.trim() == name);
    let Some(place) = place else {
        let mut views = views.iter();
        return views
            .find(|(view, _)| view == name)
            .map(|(_, dataset)| dataset.as_str());
    };
    let view = &earlier[place];
    match given(&view.start_from) {
        Some(base) => dataset_of(&earlier[..place], views, base),
        None => given(&view.dataset),
    }
}
