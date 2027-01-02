use super::{page, page_again, standing, App, AppError, Page};
use crate::{
    account::Person,
    store::{Change, Device, Lab, Saved, Store, MOST_ROWS},
};
use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    response::{IntoResponse, Redirect},
    Extension,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;
use workbench_records::{DeviceCode, DeviceDetails, DeviceKind, FieldError};

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
}

#[derive(Template)]
#[template(path = "devices.html")]
struct ListPage {
    person: Person,
    standing: String,
    search: String,
    devices: Vec<Device>,
    count: i64,
    most: i64,
    note: String,
}

pub async fn list(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Query(search): Query<Search>,
) -> Page {
    let search = search.q.trim().to_owned();
    let (devices, count) = app.store.devices(&search).await?;
    page(&ListPage {
        standing: standing(&person),
        note: who_changes(&person),
        person,
        search,
        devices,
        count,
        most: MOST_ROWS,
    })
}

/// What the foot of the list says about whose devices a person can change.
fn who_changes(person: &Person) -> String {
    if person.administrator {
        return "You can see and change every lab's devices.".into();
    }
    let labs: Vec<String> = person
        .labs
        .iter()
        .filter(|lab| lab.role.manages_devices())
        .map(|lab| format!("{}'s", lab.lab))
        .collect();
    if labs.is_empty() {
        "You can see every lab's devices. Only a lab's managers can change them.".into()
    } else {
        format!(
            "You can see every lab's devices. You can change only {}.",
            labs.join(" and ")
        )
    }
}

/// The form for a new device, and for changing one.
#[derive(Template)]
#[template(path = "device_form.html")]
struct FormPage {
    person: Person,
    standing: String,
    /// The device being changed, or none for a new one.
    device: Option<Device>,
    labs: Vec<Lab>,
    typed: DeviceForm,
    problems: Vec<FieldError>,
    outdated: bool,
}

impl FormPage {
    fn kinds(&self) -> [DeviceKind; 5] {
        DeviceKind::ALL
    }

    fn is_chosen(&self, lab: &Lab) -> bool {
        self.typed.lab == Some(lab.id)
    }

    fn problem(&self, field: &str) -> Option<&str> {
        let found = self.problems.iter().find(|problem| problem.field == field);
        found.map(|problem| problem.message.as_str())
    }
}

#[derive(Deserialize, Clone)]
pub struct DeviceForm {
    kind: String,
    name: String,
    maker: String,
    model: String,
    serial: String,
    lab: Option<Uuid>,
    #[serde(default)]
    version: i32,
    #[serde(default)]
    why: String,
    /// What the pressed button asks for after saving.
    #[serde(default)]
    then: String,
}

impl DeviceForm {
    fn empty(lab: Option<Uuid>) -> Self {
        Self {
            kind: DeviceKind::Logger.key().into(),
            name: String::new(),
            maker: String::new(),
            model: String::new(),
            serial: String::new(),
            lab,
            version: 0,
            why: String::new(),
            then: String::new(),
        }
    }

    fn of(device: &Device) -> Self {
        Self {
            kind: device.details.kind.key().into(),
            name: device.details.name.clone(),
            maker: device.details.maker.clone(),
            model: device.details.model.clone(),
            serial: device.details.serial.clone(),
            lab: Some(device.lab_id),
            version: device.version,
            why: String::new(),
            then: String::new(),
        }
    }

    fn details(&self) -> Result<DeviceDetails, AppError> {
        let kind = DeviceKind::from_key(&self.kind)
            .ok_or(AppError::Refused("No device has this type."))?;
        Ok(DeviceDetails {
            kind,
            name: self.name.clone(),
            maker: self.maker.clone(),
            model: self.model.clone(),
            serial: self.serial.clone(),
        }
        .tidy())
    }
}

const NOT_A_MANAGER: &str = "Only a lab's managers can add and change its devices.";

/// The labs a person can register a device for.
async fn labs_of(store: &Store, person: &Person) -> Result<Vec<Lab>, AppError> {
    if !person.manages_any() {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let mut labs = store.labs().await?;
    labs.retain(|lab| person.manages(lab.id));
    Ok(labs)
}

pub async fn new(State(app): State<App>, Extension(person): Extension<Person>) -> Page {
    let labs = labs_of(&app.store, &person).await?;
    page(&FormPage {
        standing: standing(&person),
        typed: DeviceForm::empty(labs.first().map(|lab| lab.id)),
        person,
        device: None,
        labs,
        problems: vec![],
        outdated: false,
    })
}

pub async fn register(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Form(typed): Form<DeviceForm>,
) -> Page {
    let labs = labs_of(&app.store, &person).await?;
    let lab = typed
        .lab
        .filter(|id| labs.iter().any(|lab| lab.id == *id))
        .ok_or(AppError::Refused(NOT_A_MANAGER))?;
    let details = typed.details()?;
    let mut problems = details.problems();
    if problems.is_empty() {
        match app.store.register(&person, lab, &details).await? {
            Saved::Yes(code) => {
                let to = if typed.then == "print" {
                    format!("/devices/{code}/label?print=1")
                } else {
                    format!("/devices/{code}?new=1")
                };
                return Ok(Redirect::to(&to).into_response());
            }
            Saved::Clash(problem) => problems.push(problem),
            Saved::Outdated => {}
        }
    }
    page_again(&FormPage {
        standing: standing(&person),
        person,
        device: None,
        labs,
        typed,
        problems,
        outdated: false,
    })
}

/// The device an address names. An ID with a typing mistake names none.
pub async fn find(store: &Store, code: &str) -> Result<Device, AppError> {
    let code: DeviceCode = code.parse().map_err(|_| AppError::NotFound)?;
    store.device(&code).await?.ok_or(AppError::NotFound)
}

#[derive(Deserialize)]
pub struct Arrived {
    new: Option<String>,
}

#[derive(Template)]
#[template(path = "device.html")]
struct DevicePage {
    person: Person,
    standing: String,
    device: Device,
    history: Vec<Entry>,
    can_change: bool,
    just_registered: bool,
}

/// One entry of the history, in words.
struct Entry {
    at: DateTime<Utc>,
    who: String,
    what: Vec<String>,
    why: String,
}

impl Entry {
    fn of(change: Change) -> Self {
        let text = |value: Option<&serde_json::Value>| {
            let text = value.and_then(|value| value.as_str()).unwrap_or_default();
            if text.is_empty() {
                "nothing".to_owned()
            } else {
                text.to_owned()
            }
        };
        let what = match (&change.before, &change.after) {
            (None, _) => vec!["Registered".to_owned()],
            (Some(before), after) => {
                // In the order of the form, not the order of the database.
                ["Name", "Type", "Maker", "Model", "Serial number"]
                    .into_iter()
                    .map(|field| {
                        let after = after.as_ref().and_then(|after| after.get(field));
                        (field, text(before.get(field)), text(after))
                    })
                    .filter(|(_, before, after)| before != after)
                    .map(|(field, before, after)| {
                        format!("{field} changed from {before} to {after}")
                    })
                    .collect()
            }
        };
        Self {
            at: change.at,
            who: change
                .person
                .unwrap_or_else(|| "The server's keeper".into()),
            what,
            why: change.why,
        }
    }
}

pub async fn show(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(code): Path<String>,
    Query(arrived): Query<Arrived>,
) -> Page {
    let device = find(&app.store, &code).await?;
    let history = app.store.history(&device.code).await?;
    page(&DevicePage {
        standing: standing(&person),
        can_change: person.manages(device.lab_id),
        person,
        device,
        history: history.into_iter().map(Entry::of).collect(),
        just_registered: arrived.new.is_some(),
    })
}

pub async fn edit_form(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(code): Path<String>,
) -> Page {
    let device = find(&app.store, &code).await?;
    if !person.manages(device.lab_id) {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    page(&FormPage {
        standing: standing(&person),
        person,
        typed: DeviceForm::of(&device),
        device: Some(device),
        labs: vec![],
        problems: vec![],
        outdated: false,
    })
}

pub async fn edit(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(code): Path<String>,
    Form(mut typed): Form<DeviceForm>,
) -> Page {
    let device = find(&app.store, &code).await?;
    if !person.manages(device.lab_id) {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let details = typed.details()?;
    typed.why = typed.why.trim().to_owned();
    let mut problems = details.problems();
    if typed.why.is_empty() {
        problems.push(FieldError {
            field: "why",
            message: "Say why, for the device's history.".into(),
        });
    } else if typed.why.chars().count() > 500 {
        problems.push(FieldError {
            field: "why",
            message: "Use at most 500 characters.".into(),
        });
    }
    let mut outdated = false;
    if problems.is_empty() {
        match app
            .store
            .edit(&person, &device.code, typed.version, &details, &typed.why)
            .await?
        {
            Saved::Yes(code) => {
                return Ok(Redirect::to(&format!("/devices/{code}")).into_response())
            }
            Saved::Clash(problem) => problems.push(problem),
            Saved::Outdated => outdated = true,
        }
    }
    page_again(&FormPage {
        standing: standing(&person),
        person,
        device: Some(device),
        labs: vec![],
        typed,
        problems,
        outdated,
    })
}
