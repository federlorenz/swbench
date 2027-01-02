//! Calibrations and their certificates.
use super::{constraint, log, Device, Outcome, Store};
use crate::account::Person;
use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgRow, PgConnection, Row};
use uuid::Uuid;
use workbench_records::{Calibration, DeviceCode, FieldError, Lasts, Quantity};

/// A calibration as it is stored.
#[derive(Debug, Clone)]
pub struct StoredCalibration {
    pub id: Uuid,
    pub device: DeviceCode,
    pub rule: Calibration,
    /// Why it ended early, such as "Sensor swapped".
    pub ended_why: String,
    pub version: i32,
}

/// A certificate without its contents.
#[derive(Debug, Clone)]
pub struct Certificate {
    pub id: Uuid,
    pub name: String,
    pub added_at: DateTime<Utc>,
}

/// A file that somebody sent, or asks for.
pub struct FileOf {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

const CALIBRATION: &str = "SELECT id, device_code, corrects, factor, \"offset\", valid_from, \
     lasts_days, lasts_months, ended_early, ended_why, counts, method, done_by, version \
     FROM calibration ";

pub fn day(day: NaiveDate) -> String {
    day.format("%-d %B %Y").to_string()
}

fn read(row: &PgRow) -> Result<StoredCalibration> {
    let code: String = row.try_get("device_code")?;
    let corrects: String = row.try_get("corrects")?;
    let days: Option<i32> = row.try_get("lasts_days")?;
    let months: Option<i32> = row.try_get("lasts_months")?;
    Ok(StoredCalibration {
        id: row.try_get("id")?,
        device: code.parse()?,
        rule: Calibration {
            corrects: Quantity::from_key(&corrects).context("unknown quantity")?,
            factor: row.try_get("factor")?,
            offset: row.try_get("offset")?,
            valid_from: row.try_get("valid_from")?,
            lasts: match (days, months) {
                (Some(days), _) => Lasts::Days(days.try_into()?),
                (None, Some(months)) => Lasts::Months(months.try_into()?),
                (None, None) => Lasts::UntilNext,
            },
            ended_early: row.try_get("ended_early")?,
            counts: row.try_get("counts")?,
            method: row.try_get("method")?,
            done_by: row.try_get("done_by")?,
        },
        ended_why: row.try_get("ended_why")?,
        version: row.try_get("version")?,
    })
}

/// A calibration as the history keeps it, in the words people see.
async fn snapshot(tx: &mut PgConnection, one: &StoredCalibration) -> Result<Value> {
    let files: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM certificate WHERE calibration_id = $1 ORDER BY added_at, id",
    )
    .bind(one.id)
    .fetch_all(tx)
    .await?;
    let rule = &one.rule;
    Ok(json!({
        "Corrects": rule.corrects.label(),
        "Correction": rule.formula(),
        "Valid from": day(rule.valid_from),
        "Lasts": rule.lasts.label(),
        "How it was done": rule.method,
        "Done by": rule.done_by,
        "Ended early": rule.ended_early.map(day).unwrap_or_default(),
        "Counts": if rule.counts { "yes" } else { "no" },
        "Certificates": files.join(", "),
    }))
}

impl Store {
    /// The calibrations of these devices, or of all, the latest first.
    pub async fn calibrations(&self, of: Option<&[&str]>) -> Result<Vec<StoredCalibration>> {
        let some = format!(
            "{CALIBRATION}WHERE $1::text[] IS NULL OR device_code = ANY($1) \
             ORDER BY valid_from DESC, corrects, id"
        );
        sqlx::query(sqlx::AssertSqlSafe(some))
            .bind(of)
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(read)
            .collect()
    }

    pub async fn calibration(&self, id: Uuid) -> Result<Option<StoredCalibration>> {
        let one = format!("{CALIBRATION}WHERE id = $1");
        sqlx::query(sqlx::AssertSqlSafe(one))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    /// Adds a calibration beside those the device has.
    pub async fn add_calibration(
        &self,
        by: &Person,
        device: &Device,
        rule: &Calibration,
        file: Option<&FileOf>,
    ) -> Result<(Uuid, Outcome)> {
        let new = StoredCalibration {
            id: Uuid::new_v4(),
            device: device.code.clone(),
            rule: rule.clone(),
            ended_why: String::new(),
            version: 1,
        };
        let mut tx = self.pool.begin().await?;
        let added = sqlx::query(
            "INSERT INTO calibration (id, device_code, corrects, factor, \"offset\", valid_from, \
             lasts_days, lasts_months, method, done_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(new.id)
        .bind(device.code.as_str())
        .bind(rule.corrects.key())
        .bind(rule.factor)
        .bind(rule.offset)
        .bind(rule.valid_from)
        .bind(days(rule.lasts))
        .bind(months(rule.lasts))
        .bind(&rule.method)
        .bind(&rule.done_by)
        .execute(&mut *tx)
        .await;
        if let Err(error) = added {
            constraint(error, "calibration_day")?;
            return Ok((new.id, same_day(rule)));
        }
        attach(&mut tx, new.id, file).await?;
        let after = snapshot(&mut tx, &new).await?;
        log(
            &mut tx,
            Some(by.id),
            "calibration",
            &new.id.to_string(),
            "",
            None,
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok((new.id, Outcome::Yes))
    }

    /// Changes a calibration, or ends it early, if nobody changed it since
    /// `new.version`.
    pub async fn change_calibration(
        &self,
        by: &Person,
        new: &StoredCalibration,
        file: Option<&FileOf>,
        why: &str,
    ) -> Result<Outcome> {
        let mut tx = self.pool.begin().await?;
        let one = format!("{CALIBRATION}WHERE id = $1 FOR UPDATE");
        let row = sqlx::query(sqlx::AssertSqlSafe(one))
            .bind(new.id)
            .fetch_one(&mut *tx)
            .await?;
        let old = read(&row)?;
        if old.version != new.version {
            return Ok(Outcome::Outdated);
        }
        let before = snapshot(&mut tx, &old).await?;
        let rule = &new.rule;
        let changed = sqlx::query(
            "UPDATE calibration SET corrects = $2, factor = $3, \"offset\" = $4, valid_from = $5, \
             lasts_days = $6, lasts_months = $7, ended_early = $8, ended_why = $9, counts = $10, \
             method = $11, done_by = $12, version = version + 1 WHERE id = $1",
        )
        .bind(new.id)
        .bind(rule.corrects.key())
        .bind(rule.factor)
        .bind(rule.offset)
        .bind(rule.valid_from)
        .bind(days(rule.lasts))
        .bind(months(rule.lasts))
        .bind(rule.ended_early)
        .bind(if rule.ended_early.is_some() {
            &new.ended_why
        } else {
            ""
        })
        .bind(rule.counts)
        .bind(&rule.method)
        .bind(&rule.done_by)
        .execute(&mut *tx)
        .await;
        if let Err(error) = changed {
            constraint(error, "calibration_day")?;
            return Ok(same_day(rule));
        }
        attach(&mut tx, new.id, file).await?;
        let after = snapshot(&mut tx, new).await?;
        if before == after {
            return Ok(Outcome::Yes);
        }
        log(
            &mut tx,
            Some(by.id),
            "calibration",
            &new.id.to_string(),
            why,
            Some(before),
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok(Outcome::Yes)
    }

    pub async fn certificates(&self, of: Uuid) -> Result<Vec<Certificate>> {
        sqlx::query(
            "SELECT id, name, added_at FROM certificate WHERE calibration_id = $1 ORDER BY added_at, id",
        )
        .bind(of)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok(Certificate {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                added_at: row.try_get("added_at")?,
            })
        })
        .collect()
    }

    pub async fn certificate(&self, id: Uuid) -> Result<Option<FileOf>> {
        let row = sqlx::query("SELECT name, media_type, bytes FROM certificate WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.map(|row| {
            Ok(FileOf {
                name: row.try_get("name")?,
                media_type: row.try_get("media_type")?,
                bytes: row.try_get("bytes")?,
            })
        })
        .transpose()
    }
}

fn days(lasts: Lasts) -> Option<i32> {
    match lasts {
        Lasts::Days(days) => Some(days.into()),
        _ => None,
    }
}

fn months(lasts: Lasts) -> Option<i32> {
    match lasts {
        Lasts::Months(months) => Some(months.into()),
        _ => None,
    }
}

fn same_day(rule: &Calibration) -> Outcome {
    Outcome::Problem(FieldError {
        field: "valid_from",
        message: format!(
            "This device already has a calibration of {} from this day.",
            rule.corrects.label()
        ),
    })
}

async fn attach(tx: &mut PgConnection, to: Uuid, file: Option<&FileOf>) -> Result<()> {
    if let Some(file) = file {
        sqlx::query(
            "INSERT INTO certificate (id, calibration_id, name, media_type, bytes) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(Uuid::new_v4())
        .bind(to)
        .bind(&file.name)
        .bind(&file.media_type)
        .bind(&file.bytes)
        .execute(tx)
        .await?;
    }
    Ok(())
}
