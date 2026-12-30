//! Notes written on a plot: at a position in the data, with an arrow to it
//! if wanted, or anywhere on the plot, whatever the data are.
use super::parse_limit;
use crate::plot_style::TextLook;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

choice! {
    /// What a note's position is counted in.
    NotePlace {
        Data => "At a data position",
        Plot => "Anywhere on the plot",
    }
}

choice! {
    /// Where a note's text goes, seen from its data position.
    NoteSide {
        Above => "Above",
        AboveRight => "Above right",
        Right => "Right",
        BelowRight => "Below right",
        Below => "Below",
        BelowLeft => "Below left",
        Left => "Left",
        AboveLeft => "Above left",
        Over => "On the position",
    }
}

impl NoteSide {
    /// Which way the text lies: -1, 0 or 1 to the right and down.
    pub fn direction(self) -> (i32, i32) {
        match self {
            Self::Above => (0, -1),
            Self::AboveRight => (1, -1),
            Self::Right => (1, 0),
            Self::BelowRight => (1, 1),
            Self::Below => (0, 1),
            Self::BelowLeft => (-1, 1),
            Self::Left => (-1, 0),
            Self::AboveLeft => (-1, -1),
            Self::Over => (0, 0),
        }
    }
}

/// Text on the plot, such as what happened at a peak.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotNote {
    /// The text; `\n` starts a new line. May be empty with an arrow.
    pub text: String,
    /// `data` for a position on the axes, which moves with them, or `plot`
    /// for a place on the plot, which stays whatever the data are.
    pub place: NotePlace,
    /// At a data position, the X value as the axis shows it: a number, a
    /// date and time such as `2026-03-01 19:00`, or a category's name.
    /// Anywhere on the plot, how far across from the left, in percent.
    pub x: String,
    /// At a data position, the Y value, or a row's name. Anywhere on the
    /// plot, how far down from the top, in percent.
    pub y: String,
    /// Where the text goes from its data position.
    pub side: NoteSide,
    /// The gap between the data position and the text, in pixels; None for
    /// a gap that suits an arrow or its absence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<u32>,
    /// How far the text's middle lies from the data position, in pixels to
    /// the right and down, as set by dragging it: in place of `side` and
    /// `distance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<(i32, i32)>,
    /// Draw an arrow from the text to its data position.
    pub arrow: bool,
    /// A light background behind the text, so the data do not run through it.
    pub backing: bool,
    /// The text's look, and the arrow's colour.
    #[serde(skip_serializing_if = "is_default")]
    pub look: TextLook,
    /// Only on the panels with these values of their panel columns, each as
    /// a panel's `values` are written. Empty for every panel.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub panel: BTreeMap<String, serde_json::Value>,
}

fn is_default(look: &TextLook) -> bool {
    *look == TextLook::default()
}

impl Default for PlotNote {
    fn default() -> Self {
        Self {
            text: String::new(),
            place: NotePlace::default(),
            x: String::new(),
            y: String::new(),
            side: NoteSide::default(),
            distance: None,
            offset: None,
            arrow: false,
            backing: true,
            look: TextLook::default(),
            panel: BTreeMap::new(),
        }
    }
}

/// How the values along an axis are written.
#[derive(Clone, Copy, Debug)]
pub enum AxisWords<'a> {
    Numbers,
    Times,
    /// Clock times, as hours from 0 to 24.
    Hours,
    /// Numbers with names, such as weekdays.
    Named(&'a [(f64, &'static str)]),
}

impl AxisWords<'_> {
    /// The value written, as the axis counts it.
    pub fn read(self, text: &str) -> anyhow::Result<f64> {
        let text = text.trim();
        let found = match self {
            Self::Times => parse_limit(text, true)?,
            Self::Hours => match text.split_once(':') {
                Some((hours, minutes)) => {
                    let parts = hours
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .zip(minutes.trim().parse().ok());
                    let (hours, minutes): (u32, u32) = parts
                        .filter(|&(hours, minutes)| hours <= 24 && minutes < 60)
                        .ok_or_else(|| anyhow::anyhow!("'{text}' is not a time such as 19:30"))?;
                    Some(f64::from(hours) + f64::from(minutes) / 60.0)
                }
                None => parse_limit(text, false)?,
            },
            Self::Named(names) => match names
                .iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(text))
            {
                Some((value, _)) => Some(*value),
                None => parse_limit(text, false)?,
            },
            Self::Numbers => parse_limit(text, false)?,
        };
        found.ok_or_else(|| anyhow::anyhow!("no position is given"))
    }
}

impl PlotNote {
    /// The widest gap between a data position and its text, in pixels.
    pub const MAX_DISTANCE: u32 = 500;

    /// The furthest text can be dragged from its data position, in pixels
    /// each way.
    pub const MAX_OFFSET: i32 = 10_000;

    /// The gap between the data position and the text, in pixels.
    pub fn gap(&self) -> u32 {
        self.distance.unwrap_or(if self.arrow { 32 } else { 6 })
    }

    /// Whether an arrow is drawn: only to a position in the data, from text
    /// that is not on it.
    pub fn points(&self) -> bool {
        let beside = self.offset.is_some() || self.side != NoteSide::Over;
        self.arrow && self.place == NotePlace::Data && beside
    }

    /// How far across from the left and down from the top a note anywhere on
    /// the plot lies, each from 0 to 1.
    pub fn shares(&self) -> anyhow::Result<(f64, f64)> {
        let share = |way: &str, text: &str| {
            text.trim()
                .trim_end_matches('%')
                .trim_end()
                .parse::<f64>()
                .ok()
                .filter(|percent| (0.0..=100.0).contains(percent))
                .map(|percent| percent / 100.0)
                .ok_or_else(|| anyhow::anyhow!("{way}: enter a percentage from 0 to 100"))
        };
        Ok((share("Across", &self.x)?, share("Down", &self.y)?))
    }

    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.text.trim().is_empty() || self.points(),
            "Enter a text, or tick the arrow"
        );
        match self.place {
            NotePlace::Plot => {
                self.shares()?;
            }
            // Values depend on the axes, so they are read when drawn.
            NotePlace::Data => anyhow::ensure!(
                !self.x.trim().is_empty() && !self.y.trim().is_empty(),
                "Enter a position along X and along Y"
            ),
        }
        anyhow::ensure!(
            self.gap() <= Self::MAX_DISTANCE,
            "Enter a distance up to {} pixels",
            Self::MAX_DISTANCE
        );
        let furthest = -Self::MAX_OFFSET..=Self::MAX_OFFSET;
        anyhow::ensure!(
            self.offset
                .is_none_or(|(x, y)| furthest.contains(&x) && furthest.contains(&y)),
            "The text is too far from its position"
        );
        anyhow::ensure!(
            self.look
                .size
                .is_none_or(|size| TextLook::SIZE.contains(&size)),
            "Enter a text size from {} to {}",
            TextLook::SIZE.start(),
            TextLook::SIZE.end()
        );
        Ok(())
    }
}

/// Everything written on the plot, the last note on top.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct PlotNotes {
    pub notes: Vec<PlotNote>,
}

impl PlotNotes {
    /// Whether these are `other` with some of them elsewhere, as after a
    /// drag.
    pub fn only_moves(&self, other: &Self) -> bool {
        self.notes.len() == other.notes.len()
            && self.notes.iter().zip(&other.notes).all(|(note, other)| {
                let there = PlotNote {
                    x: other.x.clone(),
                    y: other.y.clone(),
                    offset: other.offset,
                    ..note.clone()
                };
                there == *other
            })
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        for (index, note) in self.notes.iter().enumerate() {
            note.validate()
                .map_err(|error| anyhow::anyhow!("Note {}: {error}.", index + 1))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot_view::{PlotEdit, PlotSettings};

    #[test]
    fn positions_are_read_as_the_axis_writes_them() {
        let read = |words: AxisWords<'_>, text: &str| words.read(text).ok();
        assert_eq!(read(AxisWords::Numbers, " 15.5 "), Some(15.5));
        assert_eq!(read(AxisWords::Numbers, "Kitchen"), None);
        assert_eq!(read(AxisWords::Numbers, ""), None);
        assert_eq!(
            read(AxisWords::Times, "2026-03-01 06:30"),
            Some(1_772_346_600_000.0)
        );
        assert_eq!(read(AxisWords::Hours, "19:30"), Some(19.5));
        assert_eq!(read(AxisWords::Hours, "7"), Some(7.0));
        assert_eq!(read(AxisWords::Hours, "25:00"), None);
        assert_eq!(read(AxisWords::Hours, "19:75"), None);
        let days = [(1.0, "Mon"), (2.0, "Tue")];
        assert_eq!(read(AxisWords::Named(&days), "tue"), Some(2.0));
        assert_eq!(read(AxisWords::Named(&days), "1.5"), Some(1.5));
    }

    #[test]
    fn notes_say_what_is_missing() -> anyhow::Result<()> {
        let problem = |note: PlotNote| {
            let notes = PlotNotes {
                notes: vec![PlotNote::default(), note],
            };
            // The first, still empty, is refused first.
            assert!(notes.validate().is_err());
            PlotNotes {
                notes: notes.notes[1..].to_vec(),
            }
            .validate()
            .err()
            .map(|error| error.to_string())
        };
        let peak = PlotNote {
            text: "Stove lit".into(),
            x: "2026-03-01 19:00".into(),
            y: "150".into(),
            ..PlotNote::default()
        };
        assert_eq!(problem(peak.clone()), None);
        let of = |change: &dyn Fn(&mut PlotNote)| {
            let mut note = peak.clone();
            change(&mut note);
            problem(note)
        };
        assert!(of(&|note| note.y.clear()).unwrap().contains("along Y"));
        assert!(of(&|note| note.text.clear()).unwrap().contains("a text"));
        let bare_arrow = |note: &mut PlotNote| {
            note.text.clear();
            note.arrow = true;
        };
        assert_eq!(of(&bare_arrow), None);
        assert!(of(&|note| note.distance = Some(501)).is_some());
        assert!(of(&|note| note.look.size = Some(200)).is_some());
        // The same values are no place on the plot.
        assert!(of(&|note| note.place = NotePlace::Plot).is_some());
        let corner = PlotNote {
            text: "n = 24".into(),
            place: NotePlace::Plot,
            x: "100".into(),
            y: "2.5 %".into(),
            ..PlotNote::default()
        };
        assert_eq!(corner.shares()?, (1.0, 0.025));
        assert_eq!(problem(corner), None);
        Ok(())
    }

    #[test]
    fn a_drag_only_moves_notes() {
        let peak = PlotNote {
            text: "Stove lit".into(),
            x: "1".into(),
            y: "2".into(),
            arrow: true,
            ..PlotNote::default()
        };
        let of = |note: PlotNote| PlotNotes { notes: vec![note] };
        let before = of(peak.clone());
        let mut moved = peak.clone();
        (moved.x, moved.offset) = ("3".into(), Some((40, -20)));
        assert!(moved.points() && of(moved.clone()).only_moves(&before));
        assert!(before.only_moves(&of(moved.clone())));
        moved.text = "Stove out".into();
        assert!(!of(moved).only_moves(&before));
        assert!(!PlotNotes::default().only_moves(&before));
        // As saved before notes could be dragged, nothing is written of it.
        let saved = serde_json::to_string(&peak).unwrap();
        assert!(!saved.contains("offset"), "{saved}");
        let far = PlotNote {
            offset: Some((0, 20_000)),
            ..peak
        };
        assert!(of(far).validate().is_err());
    }

    #[test]
    fn notes_are_a_step_of_their_own() -> anyhow::Result<()> {
        // What is left out takes its default, as the assistant may write it.
        let edit: PlotEdit = serde_json::from_str(
            r#"{"section":"notes","settings":{"notes":[
                {"text":"Stove lit","x":"2026-03-01 19:00","y":"150","arrow":true,
                 "panel":{"season":{"Text":"Wet"}}}]}}"#,
        )?;
        edit.validate()?;
        let mut plot = PlotSettings::default();
        edit.apply(&mut plot);
        let note = &plot.notes.notes[0];
        assert!(note.points() && note.backing && note.gap() == 32);
        assert_eq!(note.panel["season"], serde_json::json!({"Text": "Wet"}));
        let again: PlotEdit = serde_json::from_str(&serde_json::to_string(&edit)?)?;
        assert_eq!(again, edit);
        Ok(())
    }
}
