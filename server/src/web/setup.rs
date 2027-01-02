//! The Setup page: labs, people, and what each person is in each lab.
use super::{history::Entry, page, page_again, standing, App, AppError, AuthSession, Page};
use crate::{
    account::{hash_password, password_problem, LabRole, Person, SHORTEST_PASSWORD},
    store::{Added, Invitation, Lab, Member, Outcome, PersonChange},
};
use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect},
    Extension,
};
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;
use workbench_records::{FieldError, LabDetails, PersonDetails, Role};

const ONLY_ADMINISTRATORS: &str = "Only an administrator can add and change labs.";
const ONLY_MANAGERS: &str = "Only an administrator or a lab manager can add and change people.";

fn find<'a>(problems: &'a [FieldError], field: &str) -> Option<&'a str> {
    let found = problems.iter().find(|problem| problem.field == field);
    found.map(|problem| problem.message.as_str())
}

/// Checks the reason for a change, which the history keeps.
pub fn reason(why: &mut String, problems: &mut Vec<FieldError>) {
    *why = why.trim().to_owned();
    let message = if why.is_empty() {
        "Say why, for the history."
    } else if why.chars().count() > 500 {
        "Use at most 500 characters."
    } else {
        return;
    };
    problems.push(FieldError {
        field: "why",
        message: message.into(),
    });
}

#[derive(Template)]
#[template(path = "setup.html")]
struct SetupPage {
    person: Person,
    standing: String,
    labs: Vec<Lab>,
    members: Vec<Member>,
}

/// What a list says of a person's way in.
fn way_in(member: &Member) -> Option<&'static str> {
    if !member.active {
        Some("Switched off")
    } else if member.joined {
        None
    } else if member.link_until.is_some() {
        Some("Invited")
    } else {
        Some("Needs a new link")
    }
}

pub async fn show(State(app): State<App>, Extension(person): Extension<Person>) -> Page {
    let mut members = app.store.members().await?;
    if !person.manages_any() {
        // A member sees who they work with, and who to ask.
        members.retain(|member| {
            let shares = |lab: &LabRole| person.labs.iter().any(|own| own.lab_id == lab.lab_id);
            member.active && (member.person.administrator || member.person.labs.iter().any(shares))
        });
    }
    page(&SetupPage {
        standing: standing(&person),
        person,
        labs: app.store.labs().await?,
        members,
    })
}

#[derive(Deserialize, Default)]
pub struct LabForm {
    name: String,
    country: String,
    time_zone: String,
    #[serde(default)]
    version: i32,
    #[serde(default)]
    why: String,
}

#[derive(Template)]
#[template(path = "lab_form.html")]
struct LabPage {
    person: Person,
    standing: String,
    /// The lab being changed, or none for a new one.
    lab: Option<Lab>,
    typed: LabForm,
    problems: Vec<FieldError>,
    outdated: bool,
    history: Vec<Entry>,
}

impl LabPage {
    fn problem(&self, field: &str) -> Option<&str> {
        find(&self.problems, field)
    }

    fn zones(&self) -> impl Iterator<Item = &'static str> {
        // Those of places. The others are old names and abbreviations.
        const PLACES: [&str; 9] = [
            "Africa/",
            "America/",
            "Antarctica/",
            "Asia/",
            "Atlantic/",
            "Australia/",
            "Europe/",
            "Indian/",
            "Pacific/",
        ];
        let names = chrono_tz::TZ_VARIANTS.iter().map(|zone| zone.name());
        names.filter(|name| PLACES.iter().any(|place| name.starts_with(place)))
    }
}

async fn lab_page(
    app: &App,
    person: Person,
    lab: Option<Lab>,
    typed: LabForm,
) -> Result<LabPage, AppError> {
    if !person.administrator {
        return Err(AppError::Refused(ONLY_ADMINISTRATORS));
    }
    let history = match &lab {
        Some(lab) => app.store.history("lab", &lab.id.to_string()).await?,
        None => vec![],
    };
    Ok(LabPage {
        standing: standing(&person),
        person,
        lab,
        typed,
        problems: vec![],
        outdated: false,
        history: Entry::all(history, "Added"),
    })
}

async fn find_lab(app: &App, id: Uuid) -> Result<Lab, AppError> {
    let labs = app.store.labs().await?;
    labs.into_iter()
        .find(|lab| lab.id == id)
        .ok_or(AppError::NotFound)
}

pub async fn new_lab(State(app): State<App>, Extension(person): Extension<Person>) -> Page {
    page(&lab_page(&app, person, None, LabForm::default()).await?)
}

pub async fn lab(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
) -> Page {
    let lab = find_lab(&app, id).await?;
    let typed = LabForm {
        name: lab.details.name.clone(),
        country: lab.details.country.clone(),
        time_zone: lab.details.time_zone.clone(),
        version: lab.version,
        why: String::new(),
    };
    page(&lab_page(&app, person, Some(lab), typed).await?)
}

pub async fn add_lab(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Form(typed): Form<LabForm>,
) -> Page {
    save_lab(&app, lab_page(&app, person, None, typed).await?).await
}

pub async fn change_lab(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
    Form(typed): Form<LabForm>,
) -> Page {
    let lab = find_lab(&app, id).await?;
    save_lab(&app, lab_page(&app, person, Some(lab), typed).await?).await
}

async fn save_lab(app: &App, mut form: LabPage) -> Page {
    let details = LabDetails {
        name: form.typed.name.clone(),
        country: form.typed.country.clone(),
        time_zone: form.typed.time_zone.clone(),
    }
    .tidy();
    form.problems = details.problems();
    if !details.time_zone.is_empty() && !form.zones().any(|zone| zone == details.time_zone) {
        form.problems.push(FieldError {
            field: "time_zone",
            message: "Choose a time zone from the list, such as Africa/Nairobi.".into(),
        });
    }
    if form.lab.is_some() {
        reason(&mut form.typed.why, &mut form.problems);
    }
    if form.problems.is_empty() {
        let old = form.lab.as_ref().map(|lab| (lab.id, form.typed.version));
        match app
            .store
            .save_lab(&form.person, old, &details, &form.typed.why)
            .await?
        {
            Outcome::Yes => return Ok(Redirect::to("/setup").into_response()),
            Outcome::Problem(problem) => form.problems.push(problem),
            Outcome::Outdated => form.outdated = true,
            Outcome::Refused(why) => return Err(AppError::Refused(why)),
        }
    }
    page_again(&form)
}

/// The form for a new person, and for changing one. `role_` and a lab's ID
/// name the field for the role in that lab.
#[derive(Template)]
#[template(path = "person_form.html")]
struct PersonPage {
    person: Person,
    standing: String,
    /// The person being changed, or none for a new one.
    member: Option<Member>,
    /// The labs whose roles this form can change, with the role chosen.
    labs: Vec<(Lab, Option<Role>)>,
    /// The roles in the other labs, which it only shows.
    others: Vec<LabRole>,
    typed: PersonForm,
    problems: Vec<FieldError>,
    /// The person who has the typed email already.
    known: Option<Person>,
    outdated: bool,
    saved: bool,
    history: Vec<Entry>,
}

#[derive(Default)]
struct PersonForm {
    name: String,
    email: String,
    administrator: bool,
    active: bool,
    version: i32,
    why: String,
}

impl PersonPage {
    fn problem(&self, field: &str) -> Option<&str> {
        find(&self.problems, field)
    }

    fn roles(&self) -> [Role; 2] {
        [Role::Member, Role::LabManager]
    }

    fn is_role(&self, chosen: &Option<Role>, role: &Role) -> bool {
        *chosen == Some(*role)
    }

    /// Whether the name, the email and the way in can be changed here.
    fn whole_account(&self) -> bool {
        let member = self.member.as_ref();
        member.is_none_or(|member| self.person.manages_account(&member.person))
    }

    fn is_self(&self) -> bool {
        self.member
            .as_ref()
            .is_some_and(|member| member.person.id == self.person.id)
    }
}

async fn person_page(
    app: &App,
    person: Person,
    member: Option<Member>,
) -> Result<PersonPage, AppError> {
    if !person.manages_any() {
        return Err(AppError::Refused(ONLY_MANAGERS));
    }
    let roles = member
        .as_ref()
        .map(|member| member.person.labs.clone())
        .unwrap_or_default();
    let mut labs = Vec::new();
    for lab in app.store.labs().await? {
        if person.manages(lab.id) {
            let role = roles
                .iter()
                .find(|role| role.lab_id == lab.id)
                .map(|role| role.role);
            labs.push((lab, role));
        }
    }
    // With one lab to choose, a new person is meant for it.
    if let ([(_, role)], None) = (&mut labs[..], &member) {
        *role = Some(Role::Member);
    }
    let history = match &member {
        Some(member) => {
            app.store
                .history("person", &member.person.id.to_string())
                .await?
        }
        None => vec![],
    };
    let typed = match &member {
        Some(member) => PersonForm {
            name: member.person.name.clone(),
            email: member.person.email.clone(),
            administrator: member.person.administrator,
            active: member.active,
            version: member.version,
            why: String::new(),
        },
        None => PersonForm {
            active: true,
            ..Default::default()
        },
    };
    Ok(PersonPage {
        standing: standing(&person),
        others: roles
            .into_iter()
            .filter(|role| !person.manages(role.lab_id))
            .collect(),
        person,
        member,
        labs,
        typed,
        problems: vec![],
        known: None,
        outdated: false,
        saved: false,
        history: Entry::all(history, "Added"),
    })
}

impl PersonPage {
    /// Takes in what the form sent, and says what to save.
    fn read(&mut self, sent: &HashMap<String, String>) -> Result<PersonChange, AppError> {
        let text = |name: &str| sent.get(name).cloned().unwrap_or_default();
        // What the form only shows stays as it is, whatever was sent.
        if self.whole_account() {
            self.typed.name = text("name");
            self.typed.email = text("email");
            if !self.is_self() {
                if self.person.administrator {
                    self.typed.administrator = sent.contains_key("administrator");
                }
                if self.member.is_some() {
                    self.typed.active = sent.contains_key("active");
                }
            }
        }
        self.typed.version = text("version").parse().unwrap_or_default();
        self.typed.why = text("why");
        for (lab, role) in &mut self.labs {
            let key = text(&format!("role_{}", lab.id));
            *role = if key.is_empty() {
                None
            } else {
                Some(Role::from_key(&key).ok_or(AppError::Refused("There is no such role."))?)
            };
        }
        let details = PersonDetails {
            name: self.typed.name.clone(),
            email: self.typed.email.clone(),
        }
        .tidy();
        self.problems = details.problems();
        Ok(PersonChange {
            details,
            administrator: self.typed.administrator,
            active: self.typed.active,
            roles: self
                .labs
                .iter()
                .map(|(lab, role)| (lab.id, *role))
                .collect(),
        })
    }
}

async fn find_member(app: &App, id: Uuid) -> Result<Member, AppError> {
    app.store.member(id).await?.ok_or(AppError::NotFound)
}

pub async fn new_person(State(app): State<App>, Extension(person): Extension<Person>) -> Page {
    page(&person_page(&app, person, None).await?)
}

#[derive(Deserialize)]
pub struct Arrived {
    saved: Option<String>,
}

pub async fn person(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
    Query(arrived): Query<Arrived>,
) -> Page {
    let member = find_member(&app, id).await?;
    let mut form = person_page(&app, person, Some(member)).await?;
    form.saved = arrived.saved.is_some();
    page(&form)
}

pub async fn add_person(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Form(sent): Form<HashMap<String, String>>,
) -> Page {
    let mut form = person_page(&app, person, None).await?;
    let new = form.read(&sent)?;
    if !new.administrator && new.roles.values().all(Option::is_none) {
        form.problems.push(FieldError {
            field: "roles",
            message: "Choose a role in at least one lab.".into(),
        });
    }
    if form.problems.is_empty() {
        match app.store.add_person(&form.person, &new).await? {
            Added::Yes(invitation) => return link_page(&app, form.person, invitation, true),
            Added::Known(known) => form.known = Some(*known),
            Added::Refused(why) => return Err(AppError::Refused(why)),
        }
    }
    page_again(&form)
}

pub async fn change_person(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
    Form(sent): Form<HashMap<String, String>>,
) -> Page {
    let member = find_member(&app, id).await?;
    let mut form = person_page(&app, person, Some(member)).await?;
    let new = form.read(&sent)?;
    reason(&mut form.typed.why, &mut form.problems);
    if form.problems.is_empty() {
        let (by, version, why) = (&form.person, form.typed.version, &form.typed.why);
        match app.store.change_person(by, id, version, &new, why).await? {
            Outcome::Yes => {
                return Ok(Redirect::to(&format!("/people/{id}?saved=1")).into_response())
            }
            Outcome::Problem(problem) => form.problems.push(problem),
            Outcome::Outdated => form.outdated = true,
            Outcome::Refused(why) => return Err(AppError::Refused(why)),
        }
    }
    page_again(&form)
}

#[derive(Template)]
#[template(path = "link.html")]
struct LinkPage {
    person: Person,
    standing: String,
    invited: Person,
    link: String,
    new: bool,
    /// Whether the server's address works only on the server itself.
    only_here: bool,
}

/// Shows a link. It is the answer to the form itself, as the server cannot
/// show it a second time.
fn link_page(app: &App, person: Person, invitation: Invitation, new: bool) -> Page {
    let address = app.address.trim_end_matches('/');
    let host = address.split_once("://").map_or(address, |(_, host)| host);
    page(&LinkPage {
        standing: standing(&person),
        person,
        link: format!("{address}/welcome/{}", invitation.secret),
        invited: invitation.person,
        new,
        only_here: ["localhost", "127.0.0.1", "[::1]"].iter().any(|name| {
            host.strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        }),
    })
}

pub async fn new_link(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
) -> Page {
    match app.store.new_link(&person, id).await? {
        Some(invitation) => link_page(&app, person, invitation, false),
        None => Err(AppError::Refused("You cannot make a link for this person.")),
    }
}

/// What the owner of a link sees. It needs no account, as they have no
/// password yet.
#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomePage {
    secret: String,
    invited: Option<Person>,
    problem: Option<String>,
    shortest: usize,
}

fn welcome_page(secret: String, invited: Option<Person>, problem: Option<String>) -> Page {
    let status = match (&invited, &problem) {
        (None, _) => StatusCode::NOT_FOUND,
        (_, Some(_)) => StatusCode::UNPROCESSABLE_ENTITY,
        _ => StatusCode::OK,
    };
    let html = WelcomePage {
        secret,
        invited,
        problem,
        shortest: SHORTEST_PASSWORD,
    }
    .render()?;
    Ok((status, Html(html)).into_response())
}

pub async fn welcome(State(app): State<App>, Path(secret): Path<String>) -> Page {
    let invited = app.store.invited(&secret).await?;
    welcome_page(secret, invited, None)
}

#[derive(Deserialize)]
pub struct Chosen {
    password: String,
}

pub async fn choose_password(
    State(app): State<App>,
    session: AuthSession,
    Path(secret): Path<String>,
    Form(chosen): Form<Chosen>,
) -> Page {
    // Looked up first, so that only the owner of a link can make the server
    // work on a password.
    let invited = app.store.invited(&secret).await?;
    if invited.is_none() {
        return welcome_page(secret, None, None);
    }
    if let Some(problem) = password_problem(&chosen.password) {
        return welcome_page(secret, invited, Some(problem));
    }
    let hash = hash_password(chosen.password).await?;
    match app.store.accept(&secret, &hash).await? {
        Some(person) => {
            // Somebody else may be signed in on this browser.
            session.logout().await?;
            session.login(&person).await?;
            Ok(Redirect::to("/devices").into_response())
        }
        None => welcome_page(secret, None, None),
    }
}
