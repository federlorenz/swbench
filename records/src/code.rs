//! A device's permanent ID, as printed on its label: `WB-7K3M-Q2XA`.
//!
//! Seven of the characters are random and the last one checks them, so an ID
//! typed by hand with one wrong character, or with two characters swapped, is
//! refused instead of naming another device.
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// The digits and letters an ID uses. 0, I, L, O and U are left out, because
/// they are easily misread. There are 31, a prime, which is what lets the
/// check character catch every single mistake and every swap.
const ALPHABET: &[u8; 31] = b"123456789ABCDEFGHJKMNPQRSTVWXYZ";
const RANDOM_CHARACTERS: usize = 7;

/// A device's permanent ID. It never changes and is never used again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DeviceCode(String);

/// Why a text is not a device ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeError {
    /// It has too few or too many characters, or one that no ID uses.
    Shape,
    /// It looks like an ID, but its check character does not fit.
    Mistyped,
}

impl fmt::Display for CodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shape => "This is not a device ID. One looks like WB-7K3M-Q2XA.",
            Self::Mistyped => "This device ID has a typing mistake. Check it against the label.",
        })
    }
}

impl std::error::Error for CodeError {}

impl DeviceCode {
    /// The ID for seven random numbers. Only their remainder by 31 counts.
    pub fn from_random(numbers: [u32; RANDOM_CHARACTERS]) -> Self {
        let mut values: Vec<usize> = numbers
            .iter()
            .map(|n| *n as usize % ALPHABET.len())
            .collect();
        values.push(check_value(&values));
        let text: String = values.iter().map(|v| ALPHABET[*v] as char).collect();
        Self(format!("WB-{}-{}", &text[..4], &text[4..]))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The value of the character that makes the weighted sum of all eight a
/// multiple of 31. The weights all differ, so no single change and no swap
/// leaves the sum as it was.
fn check_value(values: &[usize]) -> usize {
    let sum: usize = values.iter().enumerate().map(|(i, v)| (i + 2) * v).sum();
    (ALPHABET.len() - sum % ALPHABET.len()) % ALPHABET.len()
}

impl FromStr for DeviceCode {
    type Err = CodeError;

    /// Reads an ID in capitals or small letters, with or without its dashes
    /// and its `WB`.
    fn from_str(text: &str) -> Result<Self, CodeError> {
        let plain: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let body = match plain.strip_prefix("WB") {
            Some(rest) if plain.len() == RANDOM_CHARACTERS + 3 => rest,
            _ => &plain,
        };
        let values: Option<Vec<usize>> = body
            .bytes()
            .map(|b| ALPHABET.iter().position(|a| *a == b))
            .collect();
        let values = values.ok_or(CodeError::Shape)?;
        if values.len() != RANDOM_CHARACTERS + 1 {
            return Err(CodeError::Shape);
        }
        if check_value(&values[..RANDOM_CHARACTERS]) != values[RANDOM_CHARACTERS] {
            return Err(CodeError::Mistyped);
        }
        Ok(Self(format!("WB-{}-{}", &body[..4], &body[4..])))
    }
}

impl fmt::Display for DeviceCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for DeviceCode {
    type Error = CodeError;
    fn try_from(text: String) -> Result<Self, CodeError> {
        text.parse()
    }
}

impl From<DeviceCode> for String {
    fn from(code: DeviceCode) -> Self {
        code.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<DeviceCode> {
        (0..200u32)
            .map(|n| {
                DeviceCode::from_random([
                    n,
                    n * 7 + 3,
                    n * 13,
                    n * n,
                    5 * n + 1,
                    n / 3,
                    30 - n % 31,
                ])
            })
            .collect()
    }

    #[test]
    fn an_id_reads_back_however_it_is_typed() {
        for code in samples() {
            let text = code.as_str();
            for typed in [
                text.to_owned(),
                text.to_lowercase(),
                text.replace('-', ""),
                text[3..].to_owned(),
                format!("  {} ", text.replace('-', " ")),
            ] {
                assert_eq!(typed.parse(), Ok(code.clone()), "{typed}");
            }
        }
    }

    #[test]
    fn one_wrong_character_is_always_caught() {
        for code in samples() {
            let text = code.as_str().replace('-', "");
            for at in 2..text.len() {
                for other in ALPHABET {
                    let mut typed = text.clone().into_bytes();
                    if typed[at] == *other {
                        continue;
                    }
                    typed[at] = *other;
                    let typed = String::from_utf8(typed).unwrap();
                    assert_eq!(
                        typed.parse::<DeviceCode>(),
                        Err(CodeError::Mistyped),
                        "{typed}"
                    );
                }
            }
        }
    }

    #[test]
    fn two_swapped_characters_are_always_caught() {
        for code in samples() {
            let text = code.as_str().replace('-', "").into_bytes();
            for a in 2..text.len() {
                for b in a + 1..text.len() {
                    if text[a] == text[b] {
                        continue;
                    }
                    let mut typed = text.clone();
                    typed.swap(a, b);
                    let typed = String::from_utf8(typed).unwrap();
                    assert_eq!(
                        typed.parse::<DeviceCode>(),
                        Err(CodeError::Mistyped),
                        "{typed}"
                    );
                }
            }
        }
    }

    #[test]
    fn other_texts_are_not_ids() {
        for text in [
            "",
            "WB",
            "Logger 014",
            "WB-7K3M-Q2X",
            "WB-7K3M-Q2XAA",
            "WB-0000-0000",
            "é",
        ] {
            assert_eq!(text.parse::<DeviceCode>(), Err(CodeError::Shape), "{text}");
        }
    }

    #[test]
    fn an_id_in_json_is_checked_too() {
        let code = samples().pop().unwrap();
        let json = serde_json::to_string(&code).unwrap();
        assert_eq!(serde_json::from_str::<DeviceCode>(&json).unwrap(), code);
        assert!(serde_json::from_str::<DeviceCode>("\"WB-1111-1112\"").is_err());
    }
}
