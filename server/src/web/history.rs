use crate::store::Change;
use chrono::{DateTime, Utc};
use serde_json::Value;

/// One entry of a record's history, in words.
pub struct Entry {
    pub at: DateTime<Utc>,
    pub who: String,
    pub what: Vec<String>,
    pub why: String,
}

impl Entry {
    /// A history in words. `made` says how the record came to be.
    pub fn all(changes: Vec<Change>, made: &str) -> Vec<Self> {
        changes
            .into_iter()
            .map(|change| Self::of(change, made))
            .collect()
    }

    fn of(change: Change, made: &str) -> Self {
        let what = match (&change.before, &change.after) {
            (Some(before), Some(after)) => differences(before, after),
            (None, Some(_)) => vec![made.to_owned()],
            // Nothing that can be shown, such as a new password.
            _ => vec![change.why.clone()],
        };
        let why = if change.after.is_some() {
            change.why
        } else {
            String::new()
        };
        Self {
            at: change.at,
            who: change
                .person
                .unwrap_or_else(|| "The server's keeper".into()),
            what,
            why,
        }
    }
}

/// The order of the fields on the forms, which the database does not keep.
/// Others follow, by name.
const ORDER: [&str; 10] = [
    "Name",
    "Email",
    "Administrator",
    "Can sign in",
    "Country",
    "Time zone",
    "Type",
    "Maker",
    "Model",
    "Serial number",
];

fn differences(before: &Value, after: &Value) -> Vec<String> {
    let names = |value: &Value| -> Vec<String> {
        value
            .as_object()
            .map(|fields| fields.keys().cloned().collect())
            .unwrap_or_default()
    };
    let mut fields = names(before);
    fields.extend(names(after));
    fields.sort_by_key(|field| {
        let place = ORDER.iter().position(|known| known == field);
        (place.unwrap_or(ORDER.len()), field.clone())
    });
    fields.dedup();
    let text = |value: &Value, field: &str| {
        let text = value.get(field).and_then(Value::as_str).unwrap_or_default();
        if text.is_empty() {
            "nothing".to_owned()
        } else {
            text.to_owned()
        }
    };
    fields
        .iter()
        .map(|field| (field, text(before, field), text(after, field)))
        .filter(|(_, before, after)| before != after)
        .map(|(field, before, after)| format!("{field} changed from {before} to {after}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_role_that_is_given_or_taken_shows() {
        let before = json!({"Name": "Ada", "Role in Lab A": "Member"});
        let after = json!({"Name": "Ada L", "Role in Lab B": "Lab manager"});
        assert_eq!(
            differences(&before, &after),
            [
                "Name changed from Ada to Ada L",
                "Role in Lab A changed from Member to nothing",
                "Role in Lab B changed from nothing to Lab manager",
            ]
        );
    }
}
