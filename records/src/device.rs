use serde::{Deserialize, Serialize};

/// The longest text that one field of a record may hold.
const LONGEST: usize = 100;

/// What a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Logger,
    ParticleMonitor,
    CoMonitor,
    FilterSampler,
    Other,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 5] = [
        DeviceKind::Logger,
        DeviceKind::ParticleMonitor,
        DeviceKind::CoMonitor,
        DeviceKind::FilterSampler,
        DeviceKind::Other,
    ];

    /// The name the kind is stored under.
    pub fn key(self) -> &'static str {
        match self {
            DeviceKind::Logger => "logger",
            DeviceKind::ParticleMonitor => "particle_monitor",
            DeviceKind::CoMonitor => "co_monitor",
            DeviceKind::FilterSampler => "filter_sampler",
            DeviceKind::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Logger => "Logger",
            DeviceKind::ParticleMonitor => "Particle monitor",
            DeviceKind::CoMonitor => "CO monitor",
            DeviceKind::FilterSampler => "Pump or filter sampler",
            DeviceKind::Other => "Other",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// The details of a device that a person enters and can correct later. Its
/// permanent ID and the lab that owns it are kept apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceDetails {
    pub kind: DeviceKind,
    /// The name on the label, such as "Logger 014".
    pub name: String,
    pub maker: String,
    pub model: String,
    pub serial: String,
}

/// A field that cannot be saved as it is, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub field: &'static str,
    pub message: String,
}

/// A text with the spaces at its ends, and doubled spaces, taken out.
pub(crate) fn tidy_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The fields whose text is too long.
pub(crate) fn too_long<const N: usize>(fields: [(&'static str, &String); N]) -> Vec<FieldError> {
    fields
        .into_iter()
        .filter(|(_, text)| text.chars().count() > LONGEST)
        .map(|(field, _)| FieldError {
            field,
            message: format!("Use at most {LONGEST} characters."),
        })
        .collect()
}

impl DeviceDetails {
    /// The details with spaces at their ends, and doubled spaces, taken out.
    pub fn tidy(mut self) -> Self {
        for text in [
            &mut self.name,
            &mut self.maker,
            &mut self.model,
            &mut self.serial,
        ] {
            *text = tidy_text(text);
        }
        self
    }

    /// What stops these details from being saved. Only the name is needed:
    /// an old monitor may have lost its serial number.
    pub fn problems(&self) -> Vec<FieldError> {
        let mut problems = Vec::new();
        if self.name.is_empty() {
            problems.push(FieldError {
                field: "name",
                message: "Enter a name for the label.".into(),
            });
        }
        problems.extend(too_long([
            ("name", &self.name),
            ("maker", &self.maker),
            ("model", &self.model),
            ("serial", &self.serial),
        ]));
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(name: &str) -> DeviceDetails {
        DeviceDetails {
            kind: DeviceKind::Logger,
            name: name.into(),
            maker: "  Own   design ".into(),
            model: String::new(),
            serial: String::new(),
        }
    }

    #[test]
    fn spaces_are_tidied_and_only_the_name_is_needed() {
        let tidy = details(" Logger  014 ").tidy();
        assert_eq!(
            (tidy.name.as_str(), tidy.maker.as_str()),
            ("Logger 014", "Own design")
        );
        assert!(tidy.problems().is_empty());
        assert_eq!(details("   ").tidy().problems()[0].field, "name");
    }

    #[test]
    fn a_long_text_names_its_field() {
        let mut long = details("Logger 014");
        long.serial = "é".repeat(100);
        assert!(long.problems().is_empty());
        long.serial.push('é');
        assert_eq!(long.problems()[0].field, "serial");
    }

    #[test]
    fn kinds_read_back_from_their_keys() {
        for kind in DeviceKind::ALL {
            assert_eq!(DeviceKind::from_key(kind.key()), Some(kind));
            assert_eq!(
                serde_json::to_string(&kind).unwrap(),
                format!("\"{}\"", kind.key())
            );
        }
    }
}
