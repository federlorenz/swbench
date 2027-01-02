use crate::{
    device::{tidy_text, too_long},
    FieldError,
};
use serde::{Deserialize, Serialize};

/// The details of a lab. Only the name is needed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabDetails {
    pub name: String,
    pub country: String,
    /// An IANA time zone, such as `Africa/Nairobi`. Whoever saves it checks
    /// that it exists.
    pub time_zone: String,
}

impl LabDetails {
    pub fn tidy(mut self) -> Self {
        for text in [&mut self.name, &mut self.country, &mut self.time_zone] {
            *text = tidy_text(text);
        }
        self
    }

    pub fn problems(&self) -> Vec<FieldError> {
        let mut problems = Vec::new();
        if self.name.is_empty() {
            problems.push(FieldError {
                field: "name",
                message: "Enter a name for the lab.".into(),
            });
        }
        problems.extend(too_long([("name", &self.name), ("country", &self.country)]));
        problems
    }
}

/// How a person is named, and the email they sign in with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonDetails {
    pub name: String,
    pub email: String,
}

impl PersonDetails {
    pub fn tidy(mut self) -> Self {
        self.name = tidy_text(&self.name);
        self.email = self.email.trim().to_owned();
        self
    }

    pub fn problems(&self) -> Vec<FieldError> {
        let mut problems = Vec::new();
        if self.name.is_empty() {
            problems.push(FieldError {
                field: "name",
                message: "Enter a name.".into(),
            });
        }
        // Whether an address works shows only when it is used. This catches
        // what is plainly something else.
        let parts = self.email.split_once('@');
        let plausible =
            parts.is_some_and(|(before, after)| !before.is_empty() && !after.is_empty());
        if !plausible || self.email.contains(char::is_whitespace) {
            problems.push(FieldError {
                field: "email",
                message: "Enter an email address.".into(),
            });
        }
        problems.extend(too_long([("name", &self.name), ("email", &self.email)]));
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lab_needs_only_a_name() {
        let lab = LabDetails {
            name: "  Lab   A ".into(),
            ..Default::default()
        };
        assert_eq!(lab.clone().tidy().name, "Lab A");
        assert!(lab.tidy().problems().is_empty());
        assert_eq!(LabDetails::default().problems()[0].field, "name");
    }

    #[test]
    fn a_person_needs_a_name_and_an_email() {
        let person = |email: &str| PersonDetails {
            name: "Ada".into(),
            email: email.into(),
        };
        assert!(person(" ada@example.org ").tidy().problems().is_empty());
        for email in [
            "",
            "ada",
            "@example.org",
            "ada@",
            "ada lovelace@example.org",
        ] {
            assert_eq!(person(email).problems()[0].field, "email", "{email}");
        }
    }
}
