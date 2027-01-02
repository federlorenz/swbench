//! The Calibrations page, and a page for each calibration.
use super::{
    devices, history::Entry, page, page_again, setup::reason, standing as role_of, App, AppError,
    Page,
};
use crate::{
    account::Person,
    store::{day, Certificate, Device, FileOf, Outcome, StoredCalibration},
};
use askama::Template;
use axum::{
    extract::{Form, Multipart, Path, Query, State},
    http::header,
    response::{IntoResponse, Redirect},
    Extension,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;
use workbench_records::{
    calibration::{number, standing},
    Calibration, DeviceKind, FieldError, Lasts, Quantity, Standing,
};

const NOT_A_MANAGER: &str = "Only a lab's managers can calibrate its devices.";
const LARGEST_FILE: usize = 10 * 1024 * 1024;
/// The most that a form may hold: a file somewhat over the limit still gets a
/// clear answer.
pub const LARGEST_FORM: usize = 12 * 1024 * 1024;

/// A calibration next to its device, and how it stands today.
pub struct Row {
    pub device: Device,
    pub one: StoredCalibration,
    pub standing: Standing,
    pub today: NaiveDate,
}

impl Row {
    pub fn valid_from(&self) -> String {
        day(self.one.rule.valid_from)
    }

    /// The day it ends, for a list of those that are in force.
    pub fn until(&self) -> String {
        match self.one.rule.end() {
            Some(end) => day(end),
            None => "The next one".into(),
        }
    }

    /// How it stands, in words.
    pub fn words(&self) -> String {
        match self.standing {
            Standing::InForce { ends: None, .. } => "Until the next one".into(),
            Standing::InForce {
                ends: Some(end),
                soon: false,
            } => format!("Ends {}", day(end)),
            Standing::InForce {
                ends: Some(end),
                soon: true,
            } => {
                let left = (end - self.today).num_days();
                let days = if left == 1 { "day" } else { "days" };
                format!("Ends {}, in {left} {days}", day(end))
            }
            Standing::NotYet => format!("Starts {}", day(self.one.rule.valid_from)),
            Standing::Ended { on, early: true } => {
                let why = self.one.ended_why.trim_end_matches('.');
                format!("Ended {}: {why}", day(on))
            }
            Standing::Ended { on, early: false } => format!("Ended {}", day(on)),
            Standing::Replaced { on } => format!("Replaced {}", day(on)),
            Standing::Mistake => "Entered by mistake, does not count".into(),
        }
    }

    pub fn is_current(&self) -> bool {
        matches!(self.standing, Standing::InForce { .. } | Standing::NotYet)
    }

    /// Whether somebody should do something about it.
    pub fn needs_attention(&self) -> bool {
        matches!(
            self.standing,
            Standing::InForce { soon: true, .. } | Standing::Ended { .. }
        )
    }
}

/// Puts the calibrations of each device next to it, in the devices' order.
pub fn rows(devices: &[Device], all: Vec<StoredCalibration>) -> Vec<Row> {
    let mut by_device: HashMap<String, Vec<StoredCalibration>> = HashMap::new();
    for one in all {
        by_device
            .entry(one.device.to_string())
            .or_default()
            .push(one);
    }
    let mut rows = Vec::new();
    for device in devices {
        let own = by_device.remove(device.code.as_str()).unwrap_or_default();
        let rules: Vec<Calibration> = own.iter().map(|one| one.rule.clone()).collect();
        let today = device.today();
        rows.extend(own.into_iter().map(|one| Row {
            standing: standing(&one.rule, &rules, today),
            device: device.clone(),
            one,
            today,
        }));
    }
    rows
}

/// What the list of devices says of one: a few words, and whether they call
/// for somebody.
pub fn summary(device: &Device, rows: &[Row]) -> (String, bool) {
    let own = || rows.iter().filter(|row| row.device.code == device.code);
    let names = |wanted: &dyn Fn(&Row) -> bool| -> Option<String> {
        let names: Vec<&str> = own()
            .filter(|row| wanted(row))
            .map(|row| row.one.rule.corrects.label())
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let ended = names(&|row| matches!(row.standing, Standing::Ended { .. }));
    let soon = names(&|row| matches!(row.standing, Standing::InForce { soon: true, .. }));
    let good = names(&|row| row.is_current());
    match (ended, soon, good) {
        (Some(ended), _, _) => (format!("{ended} ended"), true),
        (None, Some(soon), _) => (format!("{soon} ends soon"), true),
        (None, None, Some(good)) => (format!("{good} in force"), false),
        (None, None, None) if device.details.kind == DeviceKind::Other => (String::new(), false),
        (None, None, None) => ("None yet".into(), false),
    }
}

/// What the form holds, as it was typed.
struct Typed {
    device: String,
    corrects: String,
    factor: String,
    offset: String,
    valid_from: String,
    /// A number, or nothing for until the next one.
    lasts: String,
    unit: String,
    method: String,
    done_by: String,
    ended_early: String,
    counts: bool,
    version: i32,
    why: String,
}

impl Typed {
    fn new(person: &Person, device: Option<&Device>) -> Self {
        let corrects = match device.map(|device| device.details.kind) {
            Some(DeviceKind::ParticleMonitor) => Some(Quantity::Pm25),
            Some(DeviceKind::CoMonitor) => Some(Quantity::Co),
            Some(DeviceKind::FilterSampler) => Some(Quantity::FlowRate),
            _ => None,
        };
        Self {
            device: device
                .map(|device| device.code.to_string())
                .unwrap_or_default(),
            corrects: corrects
                .map(|corrects| corrects.key().into())
                .unwrap_or_default(),
            factor: String::new(),
            offset: "0".into(),
            valid_from: device
                .map_or_else(|| chrono::Utc::now().date_naive(), Device::today)
                .to_string(),
            lasts: "12".into(),
            unit: "months".into(),
            method: String::new(),
            done_by: person.name.clone(),
            ended_early: String::new(),
            counts: true,
            version: 0,
            why: String::new(),
        }
    }

    fn of(one: &StoredCalibration) -> Self {
        let rule = &one.rule;
        let (lasts, unit) = match rule.lasts {
            Lasts::Days(days) => (days.to_string(), "days"),
            Lasts::Months(months) => (months.to_string(), "months"),
            Lasts::UntilNext => (String::new(), "months"),
        };
        Self {
            device: one.device.to_string(),
            corrects: rule.corrects.key().into(),
            factor: rule.factor.to_string(),
            offset: rule.offset.to_string(),
            valid_from: rule.valid_from.to_string(),
            lasts,
            unit: unit.into(),
            method: rule.method.clone(),
            done_by: rule.done_by.clone(),
            ended_early: rule
                .ended_early
                .map(|on| on.to_string())
                .unwrap_or_default(),
            counts: rule.counts,
            version: one.version,
            why: String::new(),
        }
    }

    fn read(sent: &HashMap<String, String>) -> Self {
        let text = |name: &str| {
            sent.get(name)
                .map(|text| text.trim().to_owned())
                .unwrap_or_default()
        };
        Self {
            device: text("device"),
            corrects: text("corrects"),
            factor: text("factor"),
            offset: text("offset"),
            valid_from: text("valid_from"),
            lasts: text("lasts"),
            unit: text("unit"),
            method: text("method"),
            done_by: text("done_by"),
            ended_early: text("ended_early"),
            counts: sent.contains_key("counts"),
            version: text("version").parse().unwrap_or_default(),
            why: text("why"),
        }
    }

    /// The calibration that the form describes, and what is wrong with it. A
    /// field that cannot be read is named, and holds something harmless.
    fn calibration(&self, today: NaiveDate) -> (Calibration, Vec<FieldError>) {
        let mut problems = Vec::new();
        let mut wrong = |field, message: &str| {
            problems.push(FieldError {
                field,
                message: message.into(),
            });
        };
        let corrects = Quantity::from_key(&self.corrects).unwrap_or_else(|| {
            wrong("corrects", "Choose what it corrects.");
            Quantity::Pm25
        });
        let factor = number(&self.factor).unwrap_or_else(|| {
            wrong("factor", "Enter a number, such as 0.98.");
            Decimal::ONE
        });
        let offset = match self.offset.as_str() {
            "" => Decimal::ZERO,
            typed => number(typed).unwrap_or_else(|| {
                wrong("offset", "Enter a number, or 0 to add nothing.");
                Decimal::ZERO
            }),
        };
        let valid_from = self.valid_from.parse().unwrap_or_else(|_| {
            wrong("valid_from", "Enter a day.");
            today
        });
        let lasts = match (self.lasts.as_str(), self.lasts.parse()) {
            ("", _) => Lasts::UntilNext,
            (_, Ok(count)) if self.unit == "days" => Lasts::Days(count),
            (_, Ok(count)) => Lasts::Months(count),
            _ => {
                wrong("lasts", "Enter a whole number, or leave it empty.");
                Lasts::UntilNext
            }
        };
        let ended_early = match self.ended_early.as_str() {
            "" => None,
            typed => typed
                .parse()
                .map_err(|_| wrong("ended_early", "Enter a day, or leave it empty."))
                .ok(),
        };
        let one = Calibration {
            corrects,
            factor,
            offset,
            valid_from,
            lasts,
            ended_early,
            counts: self.counts,
            method: self.method.clone(),
            done_by: self.done_by.clone(),
        };
        let known: Vec<&str> = problems.iter().map(|problem| problem.field).collect();
        let more: Vec<FieldError> = one
            .problems(today)
            .into_iter()
            .filter(|problem| !known.contains(&problem.field))
            .collect();
        problems.extend(more);
        (one, problems)
    }

    /// What the form would do, in words, as far as it can be told.
    fn effect(&self, today: NaiveDate) -> String {
        let (one, problems) = self.calibration(today);
        let clear = |fields: &[&str]| {
            !problems
                .iter()
                .any(|problem| fields.contains(&problem.field))
        };
        let mut words = Vec::new();
        if clear(&["valid_from", "lasts"]) {
            words.push(match (one.planned_end(), one.warning()) {
                (Some(end), Some(warning)) => {
                    format!(
                        "Ends {}. You get a warning from {}.",
                        day(end),
                        day(warning)
                    )
                }
                _ => "Stays in force until the next one. No warning.".into(),
            });
        }
        if clear(&["factor", "offset"]) {
            if let Some(corrected) = one.correct(Decimal::from(100)) {
                words.push(format!(
                    "A reading of 100 becomes {}.",
                    corrected.normalize()
                ));
            }
        }
        words.join(" ")
    }
}

fn find<'a>(problems: &'a [FieldError], field: &str) -> Option<&'a str> {
    let found = problems.iter().find(|problem| problem.field == field);
    found.map(|problem| problem.message.as_str())
}

#[derive(Template)]
#[template(path = "calibrations.html")]
struct ListPage {
    person: Person,
    standing: String,
    attention: Vec<Row>,
    good: Vec<Row>,
    /// Devices that usually need a calibration and have none.
    never: Vec<Device>,
    /// The devices this person can calibrate.
    devices: Vec<Device>,
    typed: Typed,
    effect: String,
    problems: Vec<FieldError>,
    added: Option<Row>,
}

impl ListPage {
    fn problem(&self, field: &str) -> Option<&str> {
        find(&self.problems, field)
    }

    fn quantities(&self) -> [Quantity; 9] {
        Quantity::ALL
    }
}

async fn list_page(
    app: &App,
    person: Person,
    typed: Option<Typed>,
    device: Option<&str>,
) -> Result<ListPage, AppError> {
    let devices = app.store.all_devices().await?;
    let all = rows(&devices, app.store.calibrations(None).await?);
    let known = |device: &Device| {
        all.iter()
            .any(|row| row.device.code == device.code && row.one.rule.counts)
    };
    let never = devices
        .iter()
        .filter(|device| device.details.kind != DeviceKind::Other && !known(device))
        .cloned()
        .collect();
    let mut attention: Vec<Row> = Vec::new();
    let mut good: Vec<Row> = Vec::new();
    for row in all {
        if row.needs_attention() {
            attention.push(row);
        } else if row.is_current() {
            good.push(row);
        }
    }
    // What has ended comes before what is going to.
    attention.sort_by_key(|row| (row.is_current(), row.one.rule.end()));
    let devices: Vec<Device> = devices
        .into_iter()
        .filter(|device| person.manages(device.lab_id))
        .collect();
    let chosen = device.and_then(|code| devices.iter().find(|device| device.code.as_str() == code));
    let typed = typed.unwrap_or_else(|| Typed::new(&person, chosen));
    let today = today_of(&typed, &devices);
    Ok(ListPage {
        standing: role_of(&person),
        person,
        attention,
        good,
        never,
        effect: typed.effect(today),
        devices,
        typed,
        problems: vec![],
        added: None,
    })
}

/// Today in the lab of the device that the form names.
fn today_of(typed: &Typed, devices: &[Device]) -> NaiveDate {
    devices
        .iter()
        .find(|device| device.code.as_str() == typed.device)
        .map_or_else(|| chrono::Utc::now().date_naive(), Device::today)
}

#[derive(Deserialize)]
pub struct Asked {
    device: Option<String>,
    added: Option<Uuid>,
}

pub async fn list(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Query(asked): Query<Asked>,
) -> Page {
    let mut list = list_page(&app, person, None, asked.device.as_deref()).await?;
    if let Some(id) = asked.added {
        list.added = find_row(&app, id).await.ok().map(|(row, _)| row);
    }
    page(&list)
}

/// What the script asks while somebody types, so that the page and the server
/// never count days differently.
pub async fn effect(Query(sent): Query<HashMap<String, String>>) -> String {
    Typed::read(&sent).effect(chrono::Utc::now().date_naive())
}

/// Takes a form with its file apart.
async fn open_form(
    mut form: Multipart,
) -> Result<(HashMap<String, String>, Option<FileOf>, Vec<FieldError>), AppError> {
    const TOO_LARGE: &str = "The certificate is too large. Use a file of at most 10 MB.";
    let (mut sent, mut file, mut problems) = (HashMap::new(), None, Vec::new());
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|_| AppError::Refused(TOO_LARGE))?
    {
        let name = field.name().unwrap_or_default().to_owned();
        let file_name = field.file_name().map(str::to_owned);
        let bytes = field
            .bytes()
            .await
            .map_err(|_| AppError::Refused(TOO_LARGE))?;
        match file_name {
            None => {
                sent.insert(name, String::from_utf8_lossy(&bytes).into_owned());
            }
            Some(file_name) if !file_name.is_empty() || !bytes.is_empty() => {
                let mut wrong = |message: &str| {
                    problems.push(FieldError {
                        field: "certificate",
                        message: message.into(),
                    });
                };
                if bytes.len() > LARGEST_FILE {
                    wrong("Use a file of at most 10 MB.");
                } else if let Some(media_type) = media_type(&bytes) {
                    file = Some(FileOf {
                        name: plain_name(&file_name),
                        media_type: media_type.into(),
                        bytes: bytes.to_vec(),
                    });
                } else {
                    wrong("Use a PDF, or a JPEG or PNG picture.");
                }
            }
            Some(_) => {}
        }
    }
    Ok((sent, file, problems))
}

/// What a file is, by how it starts and not by what it is called.
fn media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

/// A file's name without folders or anything that does not show.
fn plain_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let plain: String = last.chars().filter(|c| !c.is_control()).take(120).collect();
    if plain.trim().is_empty() {
        "certificate".into()
    } else {
        plain
    }
}

/// A file that was sent cannot be put back into the form, so a page that is
/// shown again asks for it.
fn ask_again(file: Option<&FileOf>, problems: &mut Vec<FieldError>) {
    if file.is_some() {
        problems.push(FieldError {
            field: "certificate",
            message: "Choose the certificate again.".into(),
        });
    }
}

pub async fn add(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    form: Multipart,
) -> Page {
    if !person.manages_any() {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let (sent, file, file_problems) = open_form(form).await?;
    let mut typed = Typed::read(&sent);
    typed.counts = true;
    typed.ended_early.clear();
    let device = match typed.device.as_str() {
        "" => None,
        code => Some(devices::find(&app.store, code).await?),
    };
    if device
        .as_ref()
        .is_some_and(|device| !person.manages(device.lab_id))
    {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let today = device
        .as_ref()
        .map_or_else(|| chrono::Utc::now().date_naive(), Device::today);
    let (one, mut problems) = typed.calibration(today);
    problems.extend(file_problems);
    match &device {
        None => problems.push(FieldError {
            field: "device",
            message: "Choose a device.".into(),
        }),
        Some(device) if problems.is_empty() => {
            match app
                .store
                .add_calibration(&person, device, &one, file.as_ref())
                .await?
            {
                (id, Outcome::Yes) => {
                    return Ok(Redirect::to(&format!("/calibrations?added={id}")).into_response())
                }
                (_, Outcome::Problem(problem)) => problems.push(problem),
                (_, Outcome::Refused(why)) => return Err(AppError::Refused(why)),
                (_, Outcome::Outdated) => {}
            }
        }
        Some(_) => {}
    }
    ask_again(file.as_ref(), &mut problems);
    let mut list = list_page(&app, person, Some(typed), None).await?;
    list.problems = problems;
    page_again(&list)
}

#[derive(Template)]
#[template(path = "calibration.html")]
struct OnePage {
    person: Person,
    standing: String,
    row: Row,
    files: Vec<Certificate>,
    history: Vec<Entry>,
    can_change: bool,
    typed: Typed,
    effect: String,
    problems: Vec<FieldError>,
    outdated: bool,
    /// What was typed to end it early, and what is wrong with it.
    ending: Ending,
    ending_problems: Vec<FieldError>,
}

impl OnePage {
    fn problem(&self, field: &str) -> Option<&str> {
        find(&self.problems, field)
    }

    fn ending_problem(&self, field: &str) -> Option<&str> {
        find(&self.ending_problems, field)
    }

    fn quantities(&self) -> [Quantity; 9] {
        Quantity::ALL
    }

    fn can_end(&self) -> bool {
        self.can_change && self.row.is_current()
    }
}

/// A calibration with its standing, and all of its device's.
async fn find_row(app: &App, id: Uuid) -> Result<(Row, Vec<Row>), AppError> {
    let one = app.store.calibration(id).await?.ok_or(AppError::NotFound)?;
    let device = app
        .store
        .device(&one.device)
        .await?
        .ok_or(AppError::NotFound)?;
    let all = app
        .store
        .calibrations(Some(&[device.code.as_str()]))
        .await?;
    let mut all = rows(&[device], all);
    let at = all
        .iter()
        .position(|row| row.one.id == id)
        .ok_or(AppError::NotFound)?;
    Ok((all.remove(at), all))
}

async fn one_page(
    app: &App,
    person: Person,
    id: Uuid,
    typed: Option<Typed>,
) -> Result<OnePage, AppError> {
    let (row, _) = find_row(app, id).await?;
    let history = app.store.history("calibration", &id.to_string()).await?;
    let typed = typed.unwrap_or_else(|| Typed::of(&row.one));
    Ok(OnePage {
        standing: role_of(&person),
        can_change: person.manages(row.device.lab_id),
        person,
        files: app.store.certificates(id).await?,
        history: Entry::all(history, "Added"),
        effect: typed.effect(row.today),
        typed,
        problems: vec![],
        outdated: false,
        ending: Ending {
            on: row.today.to_string(),
            why: String::new(),
            version: row.one.version,
        },
        ending_problems: vec![],
        row,
    })
}

pub async fn show(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
) -> Page {
    page(&one_page(&app, person, id, None).await?)
}

pub async fn change(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
    form: Multipart,
) -> Page {
    let (row, _) = find_row(&app, id).await?;
    if !person.manages(row.device.lab_id) {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let (sent, file, file_problems) = open_form(form).await?;
    let mut typed = Typed::read(&sent);
    typed.device = row.device.code.to_string();
    let (rule, mut problems) = typed.calibration(row.today);
    problems.extend(file_problems);
    reason(&mut typed.why, &mut problems);
    let mut outdated = false;
    if problems.is_empty() {
        let new = StoredCalibration {
            ended_why: if row.one.ended_why.is_empty() {
                typed.why.clone()
            } else {
                row.one.ended_why.clone()
            },
            rule,
            version: typed.version,
            ..row.one
        };
        match app
            .store
            .change_calibration(&person, &new, file.as_ref(), &typed.why)
            .await?
        {
            Outcome::Yes => return Ok(Redirect::to(&format!("/calibrations/{id}")).into_response()),
            Outcome::Problem(problem) => problems.push(problem),
            Outcome::Refused(why) => return Err(AppError::Refused(why)),
            Outcome::Outdated => outdated = true,
        }
    }
    ask_again(file.as_ref(), &mut problems);
    let mut one = one_page(&app, person, id, Some(typed)).await?;
    one.problems = problems;
    one.outdated = outdated;
    page_again(&one)
}

#[derive(Deserialize)]
pub struct Ending {
    on: String,
    why: String,
    version: i32,
}

/// Ends a calibration before its time, as when a sensor was swapped.
pub async fn end(
    State(app): State<App>,
    Extension(person): Extension<Person>,
    Path(id): Path<Uuid>,
    Form(mut ending): Form<Ending>,
) -> Page {
    let (row, _) = find_row(&app, id).await?;
    if !person.manages(row.device.lab_id) {
        return Err(AppError::Refused(NOT_A_MANAGER));
    }
    let mut problems = Vec::new();
    reason(&mut ending.why, &mut problems);
    let mut new = row.one.clone();
    match ending.on.parse() {
        Ok(on) => {
            new.rule.ended_early = Some(on);
            new.ended_why = ending.why.clone();
            new.version = ending.version;
            let wrong = new.rule.problems(row.today).into_iter();
            problems.extend(wrong.filter(|problem| problem.field == "ended_early"));
        }
        Err(_) => problems.push(FieldError {
            field: "ended_early",
            message: "Enter a day.".into(),
        }),
    }
    let mut outdated = false;
    if problems.is_empty() {
        match app
            .store
            .change_calibration(&person, &new, None, &ending.why)
            .await?
        {
            Outcome::Yes => return Ok(Redirect::to(&format!("/calibrations/{id}")).into_response()),
            Outcome::Problem(problem) => problems.push(problem),
            Outcome::Refused(why) => return Err(AppError::Refused(why)),
            Outcome::Outdated => outdated = true,
        }
    }
    let mut one = one_page(&app, person, id, None).await?;
    one.ending = ending;
    one.ending_problems = problems;
    one.outdated = outdated;
    page_again(&one)
}

pub async fn certificate(State(app): State<App>, Path(id): Path<Uuid>) -> Page {
    let file = app.store.certificate(id).await?.ok_or(AppError::NotFound)?;
    // Always saved and never opened in place, so that nothing in a file acts
    // as one of the server's own pages.
    let name: String = file
        .name
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    let headers = [
        (header::CONTENT_TYPE, file.media_type),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{name}"),
        ),
    ];
    Ok((headers, file.bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_how_it_starts() {
        assert_eq!(media_type(b"%PDF-1.7 ..."), Some("application/pdf"));
        assert_eq!(media_type(b"<html><script>"), None);
        assert_eq!(media_type(b""), None);
    }

    #[test]
    fn a_file_name_loses_its_folders() {
        assert_eq!(
            plain_name("C:\\files\\Zertifikat ä.pdf"),
            "Zertifikat ä.pdf"
        );
        assert_eq!(plain_name("../../etc/passwd"), "passwd");
        assert_eq!(plain_name("a\r\nb.pdf"), "ab.pdf");
        assert_eq!(plain_name("x/"), "certificate");
    }
}
