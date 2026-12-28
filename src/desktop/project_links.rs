//! A project's links: which of its datasets match, and by which columns,
//! made and checked once for their views to use.
use super::link_rule::{show_counts, LinkOffers, RuleForm, Sides, Task};
use super::project_map::{self, same_two, Main, MapAct, Node, Pair, ProjectMap};
use super::shared_filters::{hops, show_hindrance, Hindrance, SharedFilters, Standing};
use super::*;
use crate::{
    assistant::{
        links::{Further, Offers},
        sharing::{Here, SharedChange, SharingOffer},
    },
    linked::{self, LinkCounts, Linkable, Several},
    projects::{Project, ProjectLink, ProjectStep},
};

/// A project's link being made or changed.
#[derive(Default)]
pub(super) struct LinkEditor {
    /// The link changed; none for a new one.
    was: Option<String>,
    /// Whether it opened just now, and is to be scrolled to.
    opened: bool,
    name: String,
    from: String,
    to: String,
    /// The link to fill the form with, once its datasets are read.
    fill: Option<ProjectLink>,
    rule: RuleForm,
    /// What each dataset has to match by, read in the background.
    from_columns: Option<Task<PathBuf, Linkable>>,
    to_columns: Option<Task<(PathBuf, String), Linkable>>,
    check: Option<Check>,
}

type Check = Task<ProjectLink, LinkCounts>;

/// The links section of a project's screen.
#[derive(Default)]
pub(super) struct ProjectLinks {
    pub(super) map: ProjectMap,
    editor: Option<LinkEditor>,
    /// The links checked, by name.
    checks: BTreeMap<String, Check>,
}

/// What was done to the links, or on their map.
pub(super) enum LinkAct {
    Step(ProjectStep),
    Map(MapAct),
}

impl Desktop {
    /// What **Link dataset** offers in the dataset shown: the other datasets
    /// open, if saved, and the project's links of this one.
    pub(super) fn link_offers(&self) -> LinkOffers {
        let open = self
            .others
            .iter()
            .filter_map(|dataset| Some((self.dataset_title(dataset), dataset.file()?)))
            .collect();
        let own = self.project_name_of(&self.open);
        let links = self.projects.project.as_ref().zip(own);
        let links = links.map(|(project, own)| links_of(project, &own));
        LinkOffers {
            open,
            links: links.unwrap_or_default(),
        }
    }

    /// What an assistant can use in the dataset shown: the project's links
    /// of it, and the datasets linked to it through others, by the ways that
    /// shared filters go. Also returns what is in the way of those.
    pub(super) fn assistant_offers(&self) -> (Offers, Vec<Hindrance>) {
        let own = self.project_name_of(&self.open);
        match (&self.projects.project, own) {
            (Some(project), Some(own)) => self.offers_in(project, &own),
            _ => (Offers::default(), Vec::new()),
        }
    }

    /// As [`Self::assistant_offers`], in the project's dataset `own`.
    pub(super) fn offers_in(&self, project: &Project, own: &str) -> (Offers, Vec<Hindrance>) {
        let own = own.to_owned();
        let pairs = project_map::pairs_of(project);
        let mut offers = Offers {
            links: links_of(project, &own),
            sharing: self.sharing_offer(project, &pairs, &own),
            ..Offers::default()
        };
        let mut hindrances = Vec::new();
        for dataset in project.datasets() {
            let name = &dataset.name;
            let both = [own.clone(), name.clone()];
            if *name == own || pairs.iter().any(|pair| same_two(&pair.between, &both)) {
                continue;
            }
            match hops(project, &self.projects.links.map, &pairs, &own, name) {
                Ok(None) => {}
                Ok(Some(way)) => offers
                    .further
                    .extend(project.path_of(name).map(|file| Further {
                        dataset: name.clone(),
                        file,
                        way,
                    })),
                Err(hindrance) => {
                    offers.unsettled.push((name.clone(), hindrance.to_string()));
                    hindrances.push(hindrance);
                }
            }
        }
        (offers, hindrances)
    }

    /// The project's shared filters for an assistant, with the datasets that
    /// others could go on and reach `own`.
    fn sharing_offer(
        &self,
        project: &Project,
        pairs: &[project_map::Pair<'_>],
        own: &str,
    ) -> Option<SharingOffer> {
        if project.links().is_empty() {
            return None;
        }
        let mut offer = SharingOffer {
            on: project.links_on(),
            datasets: vec![(own.to_owned(), project.path_of(own)?)],
            filters: project.shared_filters().to_vec(),
            here: match self.projects.shared.standing(own) {
                None => Here::Apart,
                Some(Standing::Working | Standing::Hindered(Hindrance::Looking)) => Here::Unknown,
                Some(Standing::Hindered(_) | Standing::Failed(_)) => Here::NotApplied,
                Some(Standing::Done(shared)) => Here::Kept {
                    shown: shared.shown,
                    rows: shared.rows,
                },
            },
            ..SharingOffer::default()
        };
        let others = project.datasets().iter().map(|dataset| &dataset.name);
        for name in others.filter(|name| *name != own) {
            match hops(project, &self.projects.links.map, pairs, name, own) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    let file = project.path_of(name);
                    offer.datasets.extend(file.map(|file| (name.clone(), file)));
                }
                Err(hindrance) => offer.hindered.push((name.clone(), hindrance.to_string())),
            }
        }
        Some(offer)
    }

    /// Make the changes to the shared filters that an assistant proposed and
    /// the user agreed to. One to remove that is gone already is left.
    pub(super) fn share_filters(&mut self, changes: Vec<SharedChange>) {
        let count = changes.len();
        for change in changes {
            let step = match change {
                SharedChange::Add { dataset, filter } => {
                    Some(ProjectStep::AddSharedFilter { dataset, filter })
                }
                SharedChange::Remove { dataset, filter } => {
                    let project = self.projects.project.as_ref();
                    let mut filters = project.into_iter().flat_map(Project::shared_filters);
                    filters
                        .position(|(of, active)| *of == dataset && *active == filter)
                        .map(|index| ProjectStep::RemoveSharedFilter { index })
                }
            };
            if let Some(step) = step {
                self.make_project_step(step);
                if self.error {
                    return;
                }
            }
        }
        self.open.table_controls.shared_proposal_made();
        self.status = match count {
            1 => "Changed the project's shared filters. Undo it on the project's screen.".into(),
            _ => format!(
                "Made {count} changes to the project's shared filters. Undo them on the \
                 project's screen."
            ),
        };
    }

    /// Whether an assistant can be asked for steps now, so that the ways to
    /// further datasets are wanted.
    pub(super) fn asks_assistant(&self) -> bool {
        self.open.analysis.open
            || self.projects.analysis.open
            || self.open.table_controls.shows_assistant()
    }
}

/// The project's links of its dataset `own`: what to call each, the other
/// dataset's file, and the rule from `own`'s side.
fn links_of(project: &Project, own: &str) -> Vec<(String, PathBuf, ProjectLink)> {
    let mut links = Vec::new();
    for (name, link) in project.links() {
        let rule = if link.from == own {
            link.clone()
        } else if link.to == own {
            link.reversed()
        } else {
            continue;
        };
        if let Some(path) = project.path_of(&rule.to) {
            let path = path.canonicalize().unwrap_or(path);
            links.push((format!("{name}, to {}", rule.to), path, rule));
        }
    }
    links
}

/// Says which linked datasets an assistant can't use until the user chooses
/// how they match. Returns what was chosen.
pub(super) fn settle_for_assistant(
    ui: &mut egui::Ui,
    hindrances: &[Hindrance],
) -> Option<linked_columns::Outcome> {
    use linked_columns::Outcome;
    let mut outcome = None;
    // Links that are in the way to several datasets are chosen once.
    let mut said = Vec::new();
    for hindrance in hindrances {
        if said.contains(&hindrance) {
            continue;
        }
        said.push(hindrance);
        match hindrance {
            Hindrance::Looking => {
                ui.weak("Looking at the project's links…");
            }
            Hindrance::NoMatches(_) => {}
            Hindrance::Ways { .. } | Hindrance::MainLink(_) => {
                let step =
                    show_hindrance(ui, "For the assistant to use more datasets: ", hindrance);
                outcome = step.map(Outcome::Step).or(outcome);
                if matches!(hindrance, Hindrance::MainLink(_))
                    && ui.small_button("Show links").clicked()
                {
                    outcome = Some(Outcome::ShowLinks);
                }
            }
        }
    }
    outcome
}

impl ProjectLinks {
    /// The map, the links, and the form of one being made. Returns what was
    /// done.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        nodes: &[Node],
        shared: &SharedFilters,
        saved: bool,
    ) -> Option<LinkAct> {
        // The form closes once its step is made.
        if saved {
            self.editor = None;
        }
        let mut act = None;
        ui.strong("Links");
        if project.links().is_empty() && self.editor.is_none() {
            ui.weak(
                "None yet. A link says by which columns two datasets match. Any view of either \
                 can then use it, under Link dataset, to bring in the other's columns.",
            );
        }
        let pairs = project_map::pairs_of(project);
        if nodes.len() > 1 || !pairs.is_empty() {
            ui.weak("Click two datasets to link them, or a line to see its links.");
            match self.map.show(ui, project, nodes, &pairs) {
                Some(MapAct::Link([from, to])) => {
                    self.editor = Some(LinkEditor {
                        from,
                        to,
                        opened: true,
                        ..LinkEditor::default()
                    });
                }
                done => act = done.map(LinkAct::Map),
            }
        }
        for pair in &pairs {
            if let Main::Changed { was, now } = self.map.main(project, pair) {
                let step = show_change(ui, pair, &was, &now);
                act = step.map(LinkAct::Step).or(act);
            }
        }
        let step = shared_filters::section(ui, project, shared);
        act = step.map(LinkAct::Step).or(act);
        ui.add_space(6.0);
        if let Some(editor) = &mut self.editor {
            let frame = egui::Frame::group(ui.style());
            let shown = frame.show(ui, |ui| editor.show(ui, project));
            if editor.opened {
                // It grows once its datasets are read.
                shown.response.scroll_to_me(None);
                editor.opened = editor.is_reading();
            }
            match shown.inner {
                None => {}
                Some(None) => self.editor = None,
                Some(Some(made)) => act = Some(LinkAct::Step(made)),
            }
            ui.add_space(6.0);
        }

        let line = self.map.line.clone();
        let mut chosen = pairs
            .iter()
            .filter(|pair| (line.iter()).any(|line| same_two(&pair.between, line)));
        if let Some(pair) = chosen.next() {
            ui.horizontal(|ui| {
                ui.strong(pair.title());
                if ui.small_button("Add another link…").clicked() {
                    let [from, to] = pair.between.clone();
                    self.editor = Some(LinkEditor {
                        from,
                        to,
                        opened: true,
                        ..LinkEditor::default()
                    });
                }
                if ui.small_button("Show all links").clicked() {
                    self.map.line = None;
                }
            });
            let step = self.show_main(ui, project, pair);
            act = step.map(LinkAct::Step).or(act);
            ui.add_space(4.0);
        }
        let checks = &mut self.checks;
        checks.retain(|name, check| {
            let mut links = project.links().iter();
            links.any(|(of, link)| of == name && *link == check.made_for)
        });
        for pair in &pairs {
            if (line.iter()).any(|line| !same_two(&pair.between, line)) {
                continue;
            }
            for &(name, link) in &pair.links {
                let step = self.show_link(ui, project, pair, name, link);
                act = step.map(LinkAct::Step).or(act);
            }
        }
        if self.editor.is_none()
            && ui
                .add_enabled(
                    !project.datasets().is_empty(),
                    egui::Button::new("Add link…"),
                )
                .clicked()
        {
            self.editor = Some(LinkEditor {
                opened: true,
                ..LinkEditor::default()
            });
        }
        act
    }

    /// One of the links, with what can be done to it.
    fn show_link(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        pair: &Pair<'_>,
        name: &String,
        link: &ProjectLink,
    ) -> Option<ProjectStep> {
        let mut step = None;
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                ui.strong(name);
                if ui.small_button("Change…").clicked() {
                    self.editor = Some(LinkEditor {
                        was: Some(name.clone()),
                        name: name.clone(),
                        from: link.from.clone(),
                        to: link.to.clone(),
                        fill: Some(link.clone()),
                        opened: true,
                        ..LinkEditor::default()
                    });
                }
                if ui.small_button("Check").clicked() {
                    self.checks
                        .insert(name.clone(), start_check(project, link.clone()));
                }
                if ui.small_button("Remove").clicked() {
                    step = Some(ProjectStep::RemoveLink { name: name.clone() });
                }
                let main = self.map.main(project, pair);
                if pair.links.len() > 1 {
                    if main.name() == Some(name) {
                        ui.label("Main link");
                    } else if ui.small_button("Make main").clicked() {
                        step = Some(ProjectStep::SetMainLink {
                            between: pair.between.clone(),
                            link: Some(name.clone()),
                        });
                    }
                }
                match self.map.shape(pair, name) {
                    None => {
                        ui.weak("Being checked…");
                    }
                    Some(Ok(shape)) => {
                        let shape_of = match shape.label() {
                            label @ "no matches" => label.to_owned(),
                            label => format!("{label}, {} to {}", link.from, link.to),
                        };
                        ui.weak(shape_of);
                    }
                    Some(Err(error)) => {
                        ui.colored_label(ui.visuals().error_fg_color, "Can't be worked out")
                            .on_hover_text(error);
                    }
                }
            });
            ui.label(described(link));
            if let Some(check) = self.checks.get_mut(name) {
                show_check(ui, check);
            }
            ui.add_space(6.0);
        });
        step
    }

    /// Which of a pair's links is the main one, and why.
    fn show_main(
        &self,
        ui: &mut egui::Ui,
        project: &Project,
        pair: &Pair<'_>,
    ) -> Option<ProjectStep> {
        let mut step = None;
        let main = self.map.main(project, pair);
        match &main {
            Main::Unknown | Main::Only(_) | Main::Changed { .. } => {}
            Main::Nothing => {
                ui.weak("None of these links has a match.");
            }
            Main::Told(name) => {
                ui.label(format!(
                    "{name} is the main link: it says the most, as each of its matches is a \
                     match of the others too."
                ));
            }
            Main::Chosen(name) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("You made {name} the main link."));
                    if ui
                        .small_button("Let the matches tell")
                        .on_hover_text(
                            "The main link is then the one whose matches are all matches of the \
                             others too",
                        )
                        .clicked()
                    {
                        step = Some(ProjectStep::SetMainLink {
                            between: pair.between.clone(),
                            link: None,
                        });
                    }
                });
            }
            Main::Ask => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "These links match different rows, or rows of different tables, so none \
                     says all that the others do. Press Make main at the one that counts.",
                );
            }
        }
        if let Some(left_out) = main.name().and_then(|name| self.map.left_out(pair, name)) {
            let rows: Vec<_> = left_out
                .iter()
                .zip(&pair.between)
                .filter(|(rows, _)| **rows > 0)
                .map(|(rows, of)| match rows {
                    1 => format!("1 row of {of}"),
                    rows => format!("{rows} rows of {of}"),
                })
                .collect();
            if !rows.is_empty() {
                ui.weak(format!(
                    "Not matched by it, but by another link: {}.",
                    rows.join(" and ")
                ));
            }
        }
        step
    }
}

/// Says that new data tells another main link, and asks which it is to be.
fn show_change(ui: &mut egui::Ui, pair: &Pair<'_>, was: &str, now: &str) -> Option<ProjectStep> {
    let mut step = None;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "The data of {} changed: {now} now says the most, no longer {was}, which is \
                 still the main link.",
                pair.title()
            ),
        );
        for (label, link) in [("Use", now), ("Keep", was)] {
            if ui.small_button(format!("{label} {link}")).clicked() {
                step = Some(ProjectStep::SetMainLink {
                    between: pair.between.clone(),
                    link: Some(link.to_owned()),
                });
            }
        }
    });
    step
}

/// The link in words.
fn described(link: &ProjectLink) -> String {
    let several = match &link.several {
        Several::Stop => String::new(),
        Several::First { by } => format!("; of several, the first by {by}"),
        Several::Last { by } => format!("; of several, the last by {by}"),
        Several::Smallest { of } => format!("; of several, the one with the smallest {of}"),
        Several::Repeat => "; repeated for each of several".into(),
        Several::Summarise => "; several are summarised".into(),
    };
    let to = match &link.view {
        Some(view) => format!("{} ({view})", link.to),
        None => link.to.clone(),
    };
    format!(
        "Rows of {} match {to} where {}{several}{}",
        link.from,
        link.rule(),
        if link.once {
            "; each used only once"
        } else {
            ""
        }
    )
}

/// What a link between two datasets is called if no name is typed.
fn own_name(project: &Project, from: &str, to: &str, was: Option<&str>) -> Option<String> {
    if from.is_empty() || to.is_empty() {
        return None;
    }
    let taken = |name: &str| {
        let mut links = project.links().iter();
        links.any(|(link, _)| link == name && Some(name) != was)
    };
    let first = format!("{from} – {to}");
    let numbered = (2..).map(|number| format!("{first} {number}"));
    std::iter::once(first.clone())
        .chain(numbered)
        .find(|name| !taken(name))
}

fn start_check(project: &Project, link: ProjectLink) -> Check {
    let (Some(from), Some(to)) = (project.path_of(&link.from), project.path_of(&link.to)) else {
        return Task::failed_with(link, "One of its datasets is not in the project".into());
    };
    let rule = link.clone();
    Task::start(link, move || {
        let mut counts = linked::rule_matches(&from, &to, &rule)?;
        counts.source.clone_from(&rule.to);
        Ok(counts)
    })
}

fn show_check(ui: &mut egui::Ui, check: &mut Check) {
    let from = check.made_for.from.clone();
    match check.show(ui, "Checking…") {
        None => {}
        Some(Err(error)) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        Some(Ok(counts)) => show_counts(ui, counts, Some(&from)),
    }
}

impl LinkEditor {
    fn is_reading(&self) -> bool {
        let here = self
            .from_columns
            .as_ref()
            .map(|read| read.result().is_none());
        let there = self.to_columns.as_ref().map(|read| read.result().is_none());
        here.unwrap_or(false) || there.unwrap_or(false)
    }

    /// The form. Returns the step to make, or none to close it.
    fn show(&mut self, ui: &mut egui::Ui, project: &Project) -> Option<Option<ProjectStep>> {
        ui.strong(if self.was.is_some() {
            "Change link"
        } else {
            "New link"
        });
        let mut close = None;
        // A name of its own, unless one is typed.
        let own_name = own_name(project, &self.from, &self.to, self.was.as_deref());
        egui::Grid::new("project_link")
            .num_columns(2)
            .show(ui, |ui| {
                for (label, about, chosen) in [
                    (
                        "Rows of",
                        "The dataset whose rows are matched",
                        &mut self.from,
                    ),
                    ("match", "The dataset they are matched with", &mut self.to),
                ] {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(label)
                        .selected_text(match chosen.as_str() {
                            "" => "Choose a dataset",
                            name => name,
                        })
                        .show_ui(ui, |ui| {
                            for dataset in project.datasets() {
                                ui.selectable_value(chosen, dataset.name.clone(), &dataset.name);
                            }
                        })
                        .response
                        .on_hover_text(about);
                    ui.end_row();
                }
                ui.label("Name");
                let hint = own_name.clone().unwrap_or_default();
                ui.add(egui::TextEdit::singleline(&mut self.name).hint_text(hint));
                ui.end_row();
            });
        if let Some(rule) = self.show_rule(ui, project) {
            let ready = self.rule.is_ready();
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Check matches"))
                    .clicked()
                {
                    match &rule {
                        Ok(link) => self.check = Some(start_check(project, link.clone())),
                        Err(error) => {
                            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
                        }
                    }
                }
                if ui
                    .add_enabled(ready && rule.is_ok(), egui::Button::new("Save link"))
                    .clicked()
                {
                    let name = match self.name.trim() {
                        "" => own_name.unwrap_or_default(),
                        name => name.to_owned(),
                    };
                    close = rule.as_ref().ok().map(|link| {
                        Some(ProjectStep::SetLink {
                            name,
                            was: self.was.clone(),
                            link: link.clone(),
                        })
                    });
                }
                if ui.button("Cancel").clicked() {
                    close = Some(None);
                }
            });
            if let Err(error) = &rule {
                if ready {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
                }
            }
            // A check stands while the form does.
            let current = |check: &Check| rule.as_ref().is_ok_and(|link| *link == check.made_for);
            if !self.check.as_ref().is_some_and(current) {
                self.check = None;
            }
            if let Some(check) = &mut self.check {
                show_check(ui, check);
            }
        } else if ui.button("Cancel").clicked() {
            close = Some(None);
        }
        close
    }

    /// The part that needs both datasets read. Returns the link described.
    fn show_rule(&mut self, ui: &mut egui::Ui, project: &Project) -> Option<Result<ProjectLink>> {
        let (from, to) = (project.path_of(&self.from)?, project.path_of(&self.to)?);
        if let Some(fill) = &self.fill {
            // Known before the datasets are read, to read the right table.
            self.rule.view = fill.view.clone().unwrap_or_default();
        }
        if self
            .from_columns
            .as_ref()
            .is_none_or(|read| read.made_for != from)
        {
            let path = from.clone();
            self.from_columns = Some(Task::start(from, move || linked::linkable(&path, None)));
        }
        if self
            .to_columns
            .as_ref()
            .is_none_or(|read| read.made_for.0 != to)
        {
            if self.to_columns.is_some() {
                self.rule.view.clear();
            }
            self.read_to(to.clone());
        }
        let (mut here, mut there) = (self.from_columns.take()?, self.to_columns.take()?);
        let mut link = None;
        let read = (
            here.show(ui, "Reading the datasets…"),
            there.show(ui, "Reading the datasets…"),
        );
        match read {
            (Some(Ok(columns)), Some(Ok(other))) => {
                let columns = &columns.columns;
                if let Some(fill) = self.fill.take() {
                    self.rule = RuleForm::of(&fill, columns);
                }
                if self
                    .rule
                    .choose_view(ui, &format!("Table of {}", self.to), other)
                {
                    self.from_columns = Some(here);
                    self.read_to(to);
                    return None;
                }
                let sides = Sides {
                    here: &format!("the column of {}", self.from),
                    there: &format!("the column of {}", self.to),
                    wide: true,
                };
                self.rule.show(ui, &sides, columns, other);
                link = Some(self.rule.pairs(columns).map(|pairs| ProjectLink {
                    from: self.from.clone(),
                    to: self.to.clone(),
                    view: self.rule.view(),
                    pairs,
                    condition: self.rule.condition(),
                    several: self.rule.several(),
                    once: self.rule.once,
                }));
            }
            (Some(Err(error)), _) | (_, Some(Err(error))) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            _ => {}
        }
        self.from_columns = Some(here);
        self.to_columns = Some(there);
        link
    }

    fn read_to(&mut self, path: PathBuf) {
        let view = self.rule.view();
        self.to_columns = Some(Task::start(
            (path.clone(), self.rule.view.clone()),
            move || linked::linkable(&path, view.as_deref()),
        ));
    }
}
