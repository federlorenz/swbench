//! Labs, people, and what each person is in each lab.
use super::{constraint, log, Store};
use crate::account::{random_password, LabRole, Person};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::{postgres::PgRow, PgConnection, Row};
use std::collections::HashMap;
use uuid::Uuid;
use workbench_records::{FieldError, LabDetails, PersonDetails, Role};

#[derive(Debug, Clone)]
pub struct Lab {
    pub id: Uuid,
    pub details: LabDetails,
    pub version: i32,
}

/// A person as the Setup page shows them.
#[derive(Debug, Clone)]
pub struct Member {
    pub person: Person,
    /// Off for a person who has left.
    pub active: bool,
    /// Whether they have ever chosen a password.
    pub joined: bool,
    /// Until when their open link works, if they have one.
    pub link_until: Option<DateTime<Utc>>,
    pub version: i32,
}

/// What a form says of a person.
#[derive(Debug, Clone)]
pub struct PersonChange {
    pub details: PersonDetails,
    pub administrator: bool,
    pub active: bool,
    /// The role in each lab that the form lists, or none.
    pub roles: HashMap<Uuid, Option<Role>>,
}

/// The secret part of a link, which is shown once and stored nowhere.
pub struct Invitation {
    pub person: Person,
    pub secret: String,
}

/// How saving a person or a lab ended.
pub enum Outcome {
    Yes,
    Problem(FieldError),
    Outdated,
    Refused(&'static str),
}

/// How adding a person ended.
pub enum Added {
    Yes(Invitation),
    /// The email belongs to this person already.
    Known(Box<Person>),
    Refused(&'static str),
}

const LINK_LASTS: Duration = Duration::days(7);

/// What is stored of a link's secret. The secret is long and random, so it
/// needs none of the care that a password does.
fn fingerprint(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

/// A person, whether or not their account is switched on.
async fn anyone(conn: &mut PgConnection, id: Uuid) -> Result<Option<Member>> {
    let row = sqlx::query(
        "SELECT p.*, l.expires_at FROM person p \
         LEFT JOIN sign_in_link l ON l.person_id = p.id AND l.expires_at > now() WHERE p.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let roles = sqlx::query(
        "SELECT lp.person_id, l.id, l.name, lp.role FROM lab_person lp \
         JOIN lab l ON l.id = lp.lab_id WHERE lp.person_id = $1 ORDER BY lower(l.name)",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    let labs = roles.iter().map(lab_role).collect::<Result<_>>()?;
    Ok(Some(member(&row, labs)?))
}

/// A person whose account is switched on.
pub(super) async fn person(conn: &mut PgConnection, id: Uuid) -> Result<Option<Person>> {
    let found = anyone(conn, id).await?;
    Ok(found
        .filter(|member| member.active)
        .map(|member| member.person))
}

fn lab_role(row: &PgRow) -> Result<LabRole> {
    let role: String = row.try_get("role")?;
    Ok(LabRole {
        lab_id: row.try_get("id")?,
        lab: row.try_get("name")?,
        role: Role::from_key(&role).context("unknown role")?,
    })
}

fn member(row: &PgRow, labs: Vec<LabRole>) -> Result<Member> {
    let password_hash: Option<String> = row.try_get("password_hash")?;
    Ok(Member {
        active: row.try_get("active")?,
        joined: password_hash.is_some(),
        link_until: row.try_get("expires_at")?,
        version: row.try_get("version")?,
        person: Person::new(
            row.try_get("id")?,
            row.try_get("name")?,
            row.try_get("email")?,
            row.try_get("administrator")?,
            labs,
            password_hash,
        ),
    })
}

/// A person's record as the history keeps it, in the words people see.
fn snapshot(details: &PersonDetails, administrator: bool, active: bool, labs: &[LabRole]) -> Value {
    let yes_no = |yes| if yes { "yes" } else { "no" };
    let mut fields = Map::new();
    fields.insert("Name".into(), json!(details.name));
    fields.insert("Email".into(), json!(details.email));
    fields.insert("Administrator".into(), json!(yes_no(administrator)));
    fields.insert("Can sign in".into(), json!(yes_no(active)));
    for lab in labs {
        fields.insert(format!("Role in {}", lab.lab), json!(lab.role.label()));
    }
    Value::Object(fields)
}

fn lab_snapshot(details: &LabDetails) -> Value {
    json!({
        "Name": details.name,
        "Country": details.country,
        "Time zone": details.time_zone,
    })
}

const NO_LONGER: &str = "Your account no longer allows this.";

impl Store {
    pub async fn labs(&self) -> Result<Vec<Lab>> {
        sqlx::query("SELECT id, name, country, time_zone, version FROM lab ORDER BY lower(name)")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| {
                Ok(Lab {
                    id: row.try_get("id")?,
                    details: LabDetails {
                        name: row.try_get("name")?,
                        country: row.try_get("country")?,
                        time_zone: row.try_get("time_zone")?,
                    },
                    version: row.try_get("version")?,
                })
            })
            .collect()
    }

    /// Adds a lab, or changes the one with this ID and version.
    pub async fn save_lab(
        &self,
        by: &Person,
        old: Option<(Uuid, i32)>,
        details: &LabDetails,
        why: &str,
    ) -> Result<Outcome> {
        let mut tx = self.pool.begin().await?;
        let (id, before) = match old {
            None => (Uuid::new_v4(), None),
            Some((id, version)) => {
                let row = sqlx::query(
                    "SELECT name, country, time_zone, version FROM lab WHERE id = $1 FOR UPDATE",
                )
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
                if row.try_get::<i32, _>("version")? != version {
                    return Ok(Outcome::Outdated);
                }
                let before = LabDetails {
                    name: row.try_get("name")?,
                    country: row.try_get("country")?,
                    time_zone: row.try_get("time_zone")?,
                };
                if before == *details {
                    return Ok(Outcome::Yes);
                }
                (id, Some(lab_snapshot(&before)))
            }
        };
        let saved = sqlx::query(
            "INSERT INTO lab (id, name, country, time_zone) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, country = excluded.country, \
             time_zone = excluded.time_zone, version = lab.version + 1",
        )
        .bind(id)
        .bind(&details.name)
        .bind(&details.country)
        .bind(&details.time_zone)
        .execute(&mut *tx)
        .await;
        if let Err(error) = saved {
            constraint(error, "lab_name")?;
            return Ok(Outcome::Problem(FieldError {
                field: "name",
                message: "Another lab has this name.".into(),
            }));
        }
        let after = Some(lab_snapshot(details));
        log(
            &mut tx,
            Some(by.id),
            "lab",
            &id.to_string(),
            why,
            before,
            after,
        )
        .await?;
        tx.commit().await?;
        Ok(Outcome::Yes)
    }

    /// Everybody, by name.
    pub async fn members(&self) -> Result<Vec<Member>> {
        let mut roles: HashMap<Uuid, Vec<LabRole>> = HashMap::new();
        let rows = sqlx::query(
            "SELECT lp.person_id, l.id, l.name, lp.role FROM lab_person lp \
             JOIN lab l ON l.id = lp.lab_id ORDER BY lower(l.name)",
        )
        .fetch_all(&self.pool)
        .await?;
        for row in &rows {
            let person = row.try_get("person_id")?;
            roles.entry(person).or_default().push(lab_role(row)?);
        }
        sqlx::query(
            "SELECT p.*, l.expires_at FROM person p \
             LEFT JOIN sign_in_link l ON l.person_id = p.id AND l.expires_at > now() \
             ORDER BY lower(p.name), p.id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            let id: Uuid = row.try_get("id")?;
            member(row, roles.remove(&id).unwrap_or_default())
        })
        .collect()
    }

    pub async fn member(&self, id: Uuid) -> Result<Option<Member>> {
        anyone(&mut *self.pool.acquire().await?, id).await
    }

    /// Adds a person, with a link for them to choose a password.
    pub async fn add_person(&self, by: &Person, new: &PersonChange) -> Result<Added> {
        let mut tx = self.pool.begin().await?;
        let Some(by) = still_allowed(&mut tx, by).await? else {
            return Ok(Added::Refused(NO_LONGER));
        };
        if let Some(why) = not_theirs(&by, new, false) {
            return Ok(Added::Refused(why));
        }
        let known: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM person WHERE lower(email) = lower($1)")
                .bind(&new.details.email)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(known) = known {
            let known = anyone(&mut tx, known)
                .await?
                .context("the person is gone")?;
            return Ok(Added::Known(Box::new(known.person)));
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO person (id, name, email, administrator) VALUES ($1, $2, $3, $4)")
            .bind(id)
            .bind(&new.details.name)
            .bind(&new.details.email)
            .bind(new.administrator)
            .execute(&mut *tx)
            .await?;
        set_roles(&mut tx, id, &new.roles).await?;
        let added = anyone(&mut tx, id).await?.context("the person is gone")?;
        let after = snapshot(&new.details, new.administrator, true, &added.person.labs);
        log(
            &mut tx,
            Some(by.id),
            "person",
            &id.to_string(),
            "",
            None,
            Some(after),
        )
        .await?;
        let secret = make_link(&mut tx, by.id, id).await?;
        tx.commit().await?;
        Ok(Added::Yes(Invitation {
            person: added.person,
            secret,
        }))
    }

    /// Changes a person, as far as `by` may.
    pub async fn change_person(
        &self,
        by: &Person,
        id: Uuid,
        version: i32,
        new: &PersonChange,
        why: &str,
    ) -> Result<Outcome> {
        let mut tx = self.pool.begin().await?;
        let Some(by) = still_allowed(&mut tx, by).await? else {
            return Ok(Outcome::Refused(NO_LONGER));
        };
        let old = anyone(&mut tx, id).await?.context("no such person")?;
        if old.version != version {
            return Ok(Outcome::Outdated);
        }
        if let Some(why) = not_theirs(&by, new, old.person.administrator) {
            return Ok(Outcome::Refused(why));
        }
        let old_details = PersonDetails {
            name: old.person.name.clone(),
            email: old.person.email.clone(),
        };
        let account = (&new.details, new.administrator, new.active);
        let old_account = (&old_details, old.person.administrator, old.active);
        if account != old_account && !by.manages_account(&old.person) {
            return Ok(Outcome::Refused(NOT_THEIR_ACCOUNT));
        }
        // So that the server always keeps one administrator who can sign in.
        if by.id == id && (new.administrator, new.active) != (old.person.administrator, old.active)
        {
            return Ok(Outcome::Refused(
                "You cannot switch off your own account or stop being an administrator. Another administrator can do it.",
            ));
        }

        let changed = sqlx::query(
            "UPDATE person SET name = $2, email = $3, administrator = $4, active = $5, \
             version = version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(&new.details.name)
        .bind(&new.details.email)
        .bind(new.administrator)
        .bind(new.active)
        .execute(&mut *tx)
        .await;
        if let Err(error) = changed {
            constraint(error, "person_email")?;
            return Ok(Outcome::Problem(FieldError {
                field: "email",
                message: "Another person has this email.".into(),
            }));
        }
        set_roles(&mut tx, id, &new.roles).await?;
        let now = anyone(&mut tx, id).await?.context("the person is gone")?;
        if now.person.labs.is_empty() && !now.person.administrator && now.active {
            return Ok(Outcome::Problem(FieldError {
                field: "roles",
                message: "Choose a role in at least one lab. To stop somebody from signing in, switch off their account.".into(),
            }));
        }
        let before = snapshot(
            &old_details,
            old.person.administrator,
            old.active,
            &old.person.labs,
        );
        let after = snapshot(
            &new.details,
            new.administrator,
            new.active,
            &now.person.labs,
        );
        if before == after {
            return Ok(Outcome::Yes);
        }
        // Whoever made an open link has seen it. If somebody else now gives
        // the account more, that link must not open it.
        sqlx::query("DELETE FROM sign_in_link WHERE person_id = $1 AND (made_by <> $2 OR NOT $3)")
            .bind(id)
            .bind(by.id)
            .bind(new.active)
            .execute(&mut *tx)
            .await?;
        // Nor do the links that this person made outlast what let them.
        let reach = |person: &Person| -> Vec<(Uuid, Role)> {
            person
                .labs
                .iter()
                .map(|lab| (lab.lab_id, lab.role))
                .collect()
        };
        let same_reach = (old.person.administrator, old.active, reach(&old.person))
            == (new.administrator, new.active, reach(&now.person));
        if !same_reach {
            sqlx::query("DELETE FROM sign_in_link WHERE made_by = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        log(
            &mut tx,
            Some(by.id),
            "person",
            &id.to_string(),
            why,
            Some(before),
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok(Outcome::Yes)
    }

    /// Makes a link with which a person can choose a new password. An older
    /// link of theirs stops working. None if `by` may not.
    pub async fn new_link(&self, by: &Person, id: Uuid) -> Result<Option<Invitation>> {
        let mut tx = self.pool.begin().await?;
        let Some(by) = still_allowed(&mut tx, by).await? else {
            return Ok(None);
        };
        let Some(person) = person(&mut tx, id).await? else {
            return Ok(None);
        };
        if !by.manages_account(&person) {
            return Ok(None);
        }
        let secret = make_link(&mut tx, by.id, id).await?;
        log(
            &mut tx,
            Some(by.id),
            "person",
            &id.to_string(),
            "Made a sign-in link",
            None,
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(Some(Invitation { person, secret }))
    }

    /// The person whose open link has this secret.
    pub async fn invited(&self, secret: &str) -> Result<Option<Person>> {
        let id: Option<Uuid> = sqlx::query_scalar(
            "SELECT person_id FROM sign_in_link WHERE fingerprint = $1 AND expires_at > now()",
        )
        .bind(fingerprint(secret))
        .fetch_optional(&self.pool)
        .await?;
        match id {
            Some(id) => self.person(id).await,
            None => Ok(None),
        }
    }

    /// Uses up a link and sets the password that its person chose.
    pub async fn accept(&self, secret: &str, password_hash: &str) -> Result<Option<Person>> {
        let mut tx = self.pool.begin().await?;
        one_at_a_time(&mut tx).await?;
        let id: Option<Uuid> = sqlx::query_scalar(
            "DELETE FROM sign_in_link WHERE fingerprint = $1 AND expires_at > now() RETURNING person_id",
        )
        .bind(fingerprint(secret))
        .fetch_optional(&mut *tx)
        .await?;
        let Some(id) = id else { return Ok(None) };
        sqlx::query("UPDATE person SET password_hash = $2 WHERE id = $1")
            .bind(id)
            .bind(password_hash)
            .execute(&mut *tx)
            .await?;
        let Some(person) = person(&mut tx, id).await? else {
            return Ok(None);
        };
        log(
            &mut tx,
            Some(id),
            "person",
            &id.to_string(),
            "Chose a password",
            None,
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(Some(person))
    }
}

pub(crate) const NOT_THEIR_ACCOUNT: &str =
    "This person is also in a lab you do not manage, so only an administrator can change their account.";

/// Makes changes to people wait for each other, so that what one of them
/// checks still holds when it saves.
async fn one_at_a_time(tx: &mut PgConnection) -> Result<()> {
    sqlx::query("LOCK TABLE person, lab_person IN SHARE ROW EXCLUSIVE MODE")
        .execute(tx)
        .await?;
    Ok(())
}

/// The person making a change as they are now, if they may make any.
async fn still_allowed(tx: &mut PgConnection, by: &Person) -> Result<Option<Person>> {
    one_at_a_time(tx).await?;
    Ok(person(tx, by.id).await?.filter(Person::manages_any))
}

/// Why a person may not save this form, whoever it is about.
fn not_theirs(by: &Person, new: &PersonChange, was_administrator: bool) -> Option<&'static str> {
    if !new.roles.keys().all(|lab| by.manages(*lab)) {
        Some("You can give roles only in the labs you manage.")
    } else if new.administrator != was_administrator && !by.administrator {
        Some("Only an administrator can choose the administrators.")
    } else {
        None
    }
}

async fn set_roles(
    tx: &mut PgConnection,
    id: Uuid,
    roles: &HashMap<Uuid, Option<Role>>,
) -> Result<()> {
    for (lab, role) in roles {
        match role {
            Some(role) => sqlx::query(
                "INSERT INTO lab_person (lab_id, person_id, role) VALUES ($1, $2, $3) \
                 ON CONFLICT (lab_id, person_id) DO UPDATE SET role = excluded.role",
            )
            .bind(lab)
            .bind(id)
            .bind(role.key()),
            None => sqlx::query("DELETE FROM lab_person WHERE lab_id = $1 AND person_id = $2")
                .bind(lab)
                .bind(id),
        }
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn make_link(tx: &mut PgConnection, by: Uuid, id: Uuid) -> Result<String> {
    let secret = random_password()?;
    sqlx::query(
        "INSERT INTO sign_in_link (person_id, fingerprint, made_by, expires_at) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (person_id) DO UPDATE SET fingerprint = excluded.fingerprint, \
         made_by = excluded.made_by, expires_at = excluded.expires_at",
    )
    .bind(id)
    .bind(fingerprint(&secret))
    .bind(by)
    .bind(Utc::now() + LINK_LASTS)
    .execute(tx)
    .await?;
    Ok(secret)
}
