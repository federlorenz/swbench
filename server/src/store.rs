//! Everything the server asks of its database.
use crate::account::{LabRole, Person};
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgConnection, PgPool, Row};
use std::time::Duration;
use uuid::Uuid;
use workbench_records::{DeviceCode, DeviceDetails, DeviceKind, FieldError, Role};

/// The most devices one list shows.
pub const MOST_ROWS: i64 = 500;

#[derive(Debug, Clone)]
pub struct Store {
    pub pool: PgPool,
}

#[derive(Debug, Clone)]
pub struct Lab {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Device {
    pub code: DeviceCode,
    pub lab_id: Uuid,
    pub lab: String,
    pub details: DeviceDetails,
    pub registered_at: DateTime<Utc>,
    pub registered_by: String,
    pub version: i32,
}

/// One entry of a record's history.
#[derive(Debug, Clone)]
pub struct Change {
    pub at: DateTime<Utc>,
    pub person: Option<String>,
    pub why: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// The first person and the labs, entered once on a new server.
pub struct FirstSetup {
    pub name: String,
    pub email: String,
    pub password_hash: String,
    pub labs: Vec<String>,
}

/// How saving a device ended.
#[derive(Debug)]
pub enum Saved {
    Yes(DeviceCode),
    /// A field clashes with another device.
    Clash(FieldError),
    /// Somebody else changed the device in the meantime.
    Outdated,
}

const DEVICE: &str = "SELECT d.code, d.lab_id, l.name AS lab, d.kind, d.name, d.maker, d.model, \
     d.serial, d.registered_at, p.name AS registered_by, d.version \
     FROM device d JOIN lab l ON l.id = d.lab_id JOIN person p ON p.id = d.registered_by ";

impl Store {
    /// Opens the database and brings its tables up to date. A database that is
    /// still starting, as after `docker compose up`, is given half a minute.
    pub async fn open(url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(30))
            .connect(url)
            .await
            .context("could not open the database")?;
        sqlx::migrate!()
            .run(&pool)
            .await
            .context("could not bring the database up to date")?;
        Ok(Self { pool })
    }

    pub async fn is_new(&self) -> Result<bool> {
        let people: i64 = sqlx::query_scalar("SELECT count(*) FROM person")
            .fetch_one(&self.pool)
            .await?;
        Ok(people == 0)
    }

    /// Makes the first administrator and the labs. Does nothing, and says so,
    /// once there is a person.
    pub async fn set_up(&self, first: FirstSetup) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        // Two people sending the form at once must not both become the first.
        sqlx::query("LOCK TABLE person IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let people: i64 = sqlx::query_scalar("SELECT count(*) FROM person")
            .fetch_one(&mut *tx)
            .await?;
        if people > 0 {
            return Ok(false);
        }
        let person = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO person (id, name, email, password_hash, administrator) \
             VALUES ($1, $2, $3, $4, true)",
        )
        .bind(person)
        .bind(&first.name)
        .bind(&first.email)
        .bind(&first.password_hash)
        .execute(&mut *tx)
        .await?;
        let after = json!({"name": first.name, "email": first.email, "administrator": true});
        log(
            &mut tx,
            Some(person),
            "person",
            &person.to_string(),
            "First setup",
            None,
            Some(after),
        )
        .await?;
        for name in &first.labs {
            let lab = Uuid::new_v4();
            sqlx::query("INSERT INTO lab (id, name) VALUES ($1, $2)")
                .bind(lab)
                .bind(name)
                .execute(&mut *tx)
                .await?;
            let after = json!({"name": name});
            log(
                &mut tx,
                Some(person),
                "lab",
                &lab.to_string(),
                "First setup",
                None,
                Some(after),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn person(&self, id: Uuid) -> Result<Option<Person>> {
        let row = sqlx::query("SELECT * FROM person WHERE id = $1 AND active")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        self.with_labs(row).await
    }

    pub async fn person_by_email(&self, email: &str) -> Result<Option<Person>> {
        let row = sqlx::query("SELECT * FROM person WHERE lower(email) = lower($1) AND active")
            .bind(email)
            .fetch_optional(&self.pool)
            .await?;
        self.with_labs(row).await
    }

    async fn with_labs(&self, row: Option<sqlx::postgres::PgRow>) -> Result<Option<Person>> {
        let Some(row) = row else { return Ok(None) };
        let id: Uuid = row.try_get("id")?;
        let labs = sqlx::query(
            "SELECT l.id, l.name, lp.role FROM lab_person lp JOIN lab l ON l.id = lp.lab_id \
             WHERE lp.person_id = $1 ORDER BY lower(l.name)",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            let role: String = row.try_get("role")?;
            Ok(LabRole {
                lab_id: row.try_get("id")?,
                lab: row.try_get("name")?,
                role: Role::from_key(&role).context("unknown role")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
        Ok(Some(Person::new(
            id,
            row.try_get("name")?,
            row.try_get("email")?,
            row.try_get("administrator")?,
            labs,
            row.try_get("password_hash")?,
        )))
    }

    /// Gives a person a new password, from a command on the server itself.
    pub async fn set_password(&self, email: &str, password_hash: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE person SET password_hash = $2 WHERE lower(email) = lower($1) RETURNING id",
        )
        .bind(email)
        .bind(password_hash)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(id) = id else {
            bail!("no person has the email {email}")
        };
        log(
            &mut tx,
            None,
            "person",
            &id.to_string(),
            "New password set on the server",
            None,
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn labs(&self) -> Result<Vec<Lab>> {
        sqlx::query("SELECT id, name FROM lab ORDER BY lower(name)")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| {
                Ok(Lab {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                })
            })
            .collect()
    }

    /// The devices that fit a search, and how many there are in all. The
    /// search looks for its text in the names, makers, models, serial numbers,
    /// labs and permanent IDs, as it is written: no character is special.
    pub async fn devices(&self, search: &str) -> Result<(Vec<Device>, i64)> {
        const FITS: &str = "WHERE $1 = '' OR d.code = $2 OR strpos(lower(concat_ws(E'\\n', \
             d.name, d.serial, concat_ws(' ', d.maker, d.model), l.name, d.code)), lower($1)) > 0 ";
        // A permanent ID is found however it is typed.
        let code = search
            .parse::<DeviceCode>()
            .map(String::from)
            .unwrap_or_default();
        let all = format!("{DEVICE}{FITS}ORDER BY lower(d.name), lower(l.name) LIMIT {MOST_ROWS}");
        let devices = sqlx::query(sqlx::AssertSqlSafe(all))
            .bind(search)
            .bind(&code)
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(device)
            .collect::<Result<Vec<_>>>()?;
        let count = format!("SELECT count(*) FROM device d JOIN lab l ON l.id = d.lab_id {FITS}");
        let count = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
            .bind(search)
            .bind(&code)
            .fetch_one(&self.pool)
            .await?;
        Ok((devices, count))
    }

    pub async fn device(&self, code: &DeviceCode) -> Result<Option<Device>> {
        let one = format!("{DEVICE}WHERE d.code = $1");
        sqlx::query(sqlx::AssertSqlSafe(one))
            .bind(code.as_str())
            .fetch_optional(&self.pool)
            .await?
            .as_ref()
            .map(device)
            .transpose()
    }

    /// Registers a device under a new permanent ID.
    pub async fn register(
        &self,
        by: &Person,
        lab_id: Uuid,
        details: &DeviceDetails,
    ) -> Result<Saved> {
        // With 27 thousand million IDs, drawing one that is taken is next to
        // impossible; drawing three in a row is not a thing that happens.
        for _ in 0..3 {
            let mut numbers = [0u32; 7];
            for number in &mut numbers {
                *number = getrandom::u32()?;
            }
            let code = DeviceCode::from_random(numbers);
            let mut tx = self.pool.begin().await?;
            let added = sqlx::query(
                "INSERT INTO device (code, lab_id, kind, name, maker, model, serial, registered_by) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(code.as_str())
            .bind(lab_id)
            .bind(details.kind.key())
            .bind(&details.name)
            .bind(&details.maker)
            .bind(&details.model)
            .bind(&details.serial)
            .bind(by.id)
            .execute(&mut *tx)
            .await;
            match added.map_err(|error| constraint(error, "device_pkey")) {
                Ok(_) => {}
                Err(Ok(())) => continue,
                Err(Err(error)) => {
                    drop(tx);
                    return self.clash(error, lab_id, details).await;
                }
            }
            let after = snapshot(details);
            log(
                &mut tx,
                Some(by.id),
                "device",
                code.as_str(),
                "",
                None,
                Some(after),
            )
            .await?;
            tx.commit().await?;
            return Ok(Saved::Yes(code));
        }
        bail!("could not find a free permanent ID")
    }

    /// Changes a device's details, if nobody changed them since `version`.
    pub async fn edit(
        &self,
        by: &Person,
        code: &DeviceCode,
        version: i32,
        details: &DeviceDetails,
        why: &str,
    ) -> Result<Saved> {
        let mut tx = self.pool.begin().await?;
        let one = format!("{DEVICE}WHERE d.code = $1 FOR UPDATE OF d");
        let row = sqlx::query(sqlx::AssertSqlSafe(one))
            .bind(code.as_str())
            .fetch_one(&mut *tx)
            .await?;
        let old = device(&row)?;
        if old.version != version {
            return Ok(Saved::Outdated);
        }
        if old.details == *details {
            return Ok(Saved::Yes(code.clone()));
        }
        let changed = sqlx::query(
            "UPDATE device SET kind = $2, name = $3, maker = $4, model = $5, serial = $6, \
             version = version + 1 WHERE code = $1",
        )
        .bind(code.as_str())
        .bind(details.kind.key())
        .bind(&details.name)
        .bind(&details.maker)
        .bind(&details.model)
        .bind(&details.serial)
        .execute(&mut *tx)
        .await;
        if let Err(error) = changed {
            drop(tx);
            return self.clash(error, old.lab_id, details).await;
        }
        let (before, after) = (snapshot(&old.details), snapshot(details));
        log(
            &mut tx,
            Some(by.id),
            "device",
            code.as_str(),
            why,
            Some(before),
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok(Saved::Yes(code.clone()))
    }

    /// What to tell a person whose device clashes with another.
    async fn clash(
        &self,
        error: sqlx::Error,
        lab_id: Uuid,
        details: &DeviceDetails,
    ) -> Result<Saved> {
        let error = match constraint(error, "device_name") {
            Ok(()) => {
                let lab: String = sqlx::query_scalar("SELECT name FROM lab WHERE id = $1")
                    .bind(lab_id)
                    .fetch_one(&self.pool)
                    .await?;
                return Ok(Saved::Clash(FieldError {
                    field: "name",
                    message: format!("{lab} already has a device with this name."),
                }));
            }
            Err(error) => error,
        };
        match constraint(error, "device_serial") {
            Ok(()) => {
                let other = sqlx::query(
                    "SELECT d.name, l.name AS lab FROM device d JOIN lab l ON l.id = d.lab_id \
                     WHERE lower(maker) = lower($1) AND lower(model) = lower($2) AND lower(serial) = lower($3)",
                )
                .bind(&details.maker)
                .bind(&details.model)
                .bind(&details.serial)
                .fetch_optional(&self.pool)
                .await?;
                let message = match other {
                    Some(row) => format!(
                        "{} of {} has the same maker, model and serial number.",
                        row.try_get::<String, _>("name")?,
                        row.try_get::<String, _>("lab")?,
                    ),
                    None => "Another device has the same maker, model and serial number.".into(),
                };
                Ok(Saved::Clash(FieldError {
                    field: "serial",
                    message,
                }))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// A device's history, the latest change first.
    pub async fn history(&self, code: &DeviceCode) -> Result<Vec<Change>> {
        sqlx::query(
            "SELECT c.at, p.name AS person, c.why, c.before, c.after \
             FROM change c LEFT JOIN person p ON p.id = c.person_id \
             WHERE c.record_kind = 'device' AND c.record_id = $1 ORDER BY c.id DESC",
        )
        .bind(code.as_str())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(Change {
                at: row.try_get("at")?,
                person: row.try_get("person")?,
                why: row.try_get("why")?,
                before: row.try_get("before")?,
                after: row.try_get("after")?,
            })
        })
        .collect()
    }
}

/// `Ok` when an error comes from this constraint, and the error back if not.
fn constraint(error: sqlx::Error, name: &str) -> Result<(), sqlx::Error> {
    match error
        .as_database_error()
        .and_then(|error| error.constraint())
    {
        Some(found) if found == name => Ok(()),
        _ => Err(error),
    }
}

fn device(row: &sqlx::postgres::PgRow) -> Result<Device> {
    let kind: String = row.try_get("kind")?;
    let code: String = row.try_get("code")?;
    Ok(Device {
        code: code.parse()?,
        lab_id: row.try_get("lab_id")?,
        lab: row.try_get("lab")?,
        details: DeviceDetails {
            kind: DeviceKind::from_key(&kind).context("unknown kind of device")?,
            name: row.try_get("name")?,
            maker: row.try_get("maker")?,
            model: row.try_get("model")?,
            serial: row.try_get("serial")?,
        },
        registered_at: row.try_get("registered_at")?,
        registered_by: row.try_get("registered_by")?,
        version: row.try_get("version")?,
    })
}

/// A device's details as the history keeps them, in the words people see.
fn snapshot(details: &DeviceDetails) -> Value {
    json!({
        "Type": details.kind.label(),
        "Name": details.name,
        "Maker": details.maker,
        "Model": details.model,
        "Serial number": details.serial,
    })
}

async fn log(
    tx: &mut PgConnection,
    person: Option<Uuid>,
    kind: &str,
    id: &str,
    why: &str,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO change (person_id, record_kind, record_id, why, before, after) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(person)
    .bind(kind)
    .bind(id)
    .bind(why)
    .bind(before)
    .bind(after)
    .execute(tx)
    .await?;
    Ok(())
}
