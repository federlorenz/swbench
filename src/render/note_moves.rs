//! Notes as the mouse moves them: where a drawn plot has its panels, axes and
//! notes, and a position on it written as an axis writes it.
use super::notes::{data_place, free_place, names_match, Box4, NoteAxis, NoteDrawn};
use super::plot_text;
use crate::plot_view::{AxisWords, NotePlace, PlotNote};
use std::ops::Range;

/// A drawn plot's notes, and its panels to move them on.
#[derive(Clone, Debug, Default)]
pub struct NotesShown {
    pub notes: Vec<NoteDrawn>,
    /// The size the plot was drawn at, which its panels' pixels count in: a
    /// finished picture can be a reduced one.
    pub size: (u32, u32),
    pub panels: Vec<NotesPanel>,
}

/// One panel's axes and drawn notes, in the picture's pixels.
#[derive(Clone, Debug)]
pub struct NotesPanel {
    pub x: DrawnAxis,
    pub y: DrawnAxis,
    /// Screen pixels to one of the plot's.
    pub pixel_scale: f64,
    /// In the order drawn, the last on top.
    pub notes: Vec<PlacedNote>,
}

/// A note on a panel: its text's box, and the point it is at in the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedNote {
    /// Which of the plot's notes.
    pub index: usize,
    pub text: Box4,
    pub point: Option<(i32, i32)>,
}

/// How a drawn axis writes its values.
#[derive(Clone, Debug)]
enum Words {
    Numbers,
    Times,
    Hours,
    Named(Vec<(f64, &'static str)>),
    /// The names of categories or rows, one after another from 0.
    Names(Vec<String>),
}

/// An axis from one edge of a panel's plotting box to the other.
#[derive(Clone, Debug)]
pub struct DrawnAxis {
    /// The plotting box along the picture.
    pub pixels: Range<i32>,
    /// The values shown, as logarithms on a log axis, and their pixels.
    shown: (f64, f64),
    ends: (i32, i32),
    log: bool,
    words: Words,
}

impl DrawnAxis {
    pub fn new(
        axis: &NoteAxis<'_>,
        shown: (f64, f64),
        ends: (i32, i32),
        pixels: &Range<i32>,
    ) -> Self {
        let words = match (axis.names, axis.words) {
            (Some(names), _) => Words::Names(names.to_vec()),
            (None, AxisWords::Numbers) => Words::Numbers,
            (None, AxisWords::Times) => Words::Times,
            (None, AxisWords::Hours) => Words::Hours,
            (None, AxisWords::Named(names)) => Words::Named(names.to_vec()),
        };
        Self {
            pixels: pixels.clone(),
            shown,
            ends,
            log: axis.log,
            words,
        }
    }

    /// The value at a pixel, or at the nearest edge of the plotting box.
    fn value(&self, pixel: f64) -> f64 {
        let (from, to) = (f64::from(self.ends.0), f64::from(self.ends.1));
        if from == to {
            return self.shown.0;
        }
        let share = ((pixel - from) / (to - from)).clamp(0.0, 1.0);
        self.shown.0 + share * (self.shown.1 - self.shown.0)
    }

    /// The position at a pixel as notes write it, no finer than the pixels
    /// tell values apart.
    pub fn write(&self, pixel: f64) -> String {
        let value = self.value(pixel);
        let span = self.shown.1 - self.shown.0;
        let step = span / f64::from((self.ends.1 - self.ends.0).abs().max(1));
        match &self.words {
            Words::Names(names) => self.write_name(names, value, step),
            Words::Times => {
                let unit = match step {
                    step if step >= 60_000.0 => 60_000.0,
                    step if step >= 1_000.0 => 1_000.0,
                    _ => 1.0,
                };
                let format = match unit as u32 {
                    60_000 => "%Y-%m-%d %H:%M",
                    1_000 => "%Y-%m-%d %H:%M:%S",
                    _ => "%Y-%m-%d %H:%M:%S%.3f",
                };
                let time = rounded(value, unit, self.shown);
                chrono::DateTime::from_timestamp_millis(time as i64)
                    .map(|time| time.format(format).to_string())
                    .unwrap_or_default()
            }
            Words::Hours => {
                let shown = (self.shown.0 * 60.0, self.shown.1 * 60.0);
                let minutes = rounded(value * 60.0, 1.0, shown).max(0.0) as u32;
                format!("{:02}:{:02}", minutes / 60, minutes % 60)
            }
            Words::Named(names) => names
                .iter()
                .find(|(known, _)| (known - value).abs() < step.max(0.05))
                .map_or_else(
                    || number(value, step, self.shown),
                    |(_, name)| (*name).to_owned(),
                ),
            Words::Numbers if self.log => {
                let shown = (10_f64.powf(self.shown.0), 10_f64.powf(self.shown.1));
                let value = 10_f64.powf(value);
                number(value, value * std::f64::consts::LN_10 * step, shown)
            }
            Words::Numbers => number(value, step, self.shown),
        }
    }

    /// The nearest category, with which of those of its name it is, and how
    /// far on towards the next one or back.
    fn write_name(&self, names: &[String], value: f64, step: f64) -> String {
        let within = |&at: &usize| (self.shown.0..=self.shown.1).contains(&(at as f64));
        let shown: Vec<usize> = (0..names.len()).filter(within).collect();
        let off = |at: usize| (value - at as f64).abs();
        let Some(&nearest) = shown.iter().min_by(|a, b| off(**a).total_cmp(&off(**b))) else {
            return String::new();
        };
        let mut text = plot_text::one_line(&names[nearest]).replace('\\', "\\\\");
        let same: Vec<usize> = shown
            .into_iter()
            .filter(|&at| names_match(&names[at], &names[nearest]))
            .collect();
        if same.len() > 1 {
            let which = same.iter().position(|&at| at == nearest).unwrap_or(0);
            text += &format!(" ({})", which + 1);
        }
        // Only where categories are wide enough to point within one.
        let aside = value - nearest as f64;
        let hundredths = (aside.abs() * 100.0).round();
        if step < 0.1 && aside.abs() >= step.max(0.04) && hundredths > 0.0 {
            let sign = if aside < 0.0 { '-' } else { '+' };
            text += &format!(" {sign} {}", hundredths / 100.0);
        }
        text
    }
}

/// `value` in whole `unit`s, within `shown` where one is.
fn rounded(value: f64, unit: f64, shown: (f64, f64)) -> f64 {
    let units = (value / unit).round();
    let units = if units * unit > shown.1 {
        units - 1.0
    } else if units * unit < shown.0 {
        units + 1.0
    } else {
        units
    };
    units * unit
}

/// A number with the digits that a `step` between pixels tells apart.
fn number(value: f64, step: f64, shown: (f64, f64)) -> String {
    let digits = if step > 0.0 {
        step.log10().floor() as i32
    } else {
        -6
    };
    if digits >= 0 {
        return format!("{}", rounded(value, 10_f64.powi(digits), shown) + 0.0);
    }
    let places = digits.unsigned_abs().min(15) as usize;
    // Counted in whole units, so that adding one keeps its digits exact.
    let scale = 10_f64.powi(places as i32);
    let units = rounded(value * scale, 1.0, (shown.0 * scale, shown.1 * scale));
    let text = format!("{:.places$}", units / scale + 0.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

/// The part of a drawn note that the mouse holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteGrip {
    Text,
    /// An arrow's tip.
    Point,
}

/// A note moved, and where it would be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct MovedNote {
    pub note: PlotNote,
    pub text: Box4,
    pub point: Option<(i32, i32)>,
}

impl NotesPanel {
    /// Whether a pixel is in the plotting box.
    pub fn holds(&self, (x, y): (f64, f64)) -> bool {
        let within = |range: &Range<i32>, at: f64| {
            (f64::from(range.start)..=f64::from(range.end)).contains(&at)
        };
        within(&self.x.pixels, x) && within(&self.y.pixels, y)
    }

    fn inset(&self) -> f64 {
        f64::from(free_place::inset(self.pixel_scale))
    }

    /// The note at a pixel: its position in the data there, or a free note
    /// over it.
    pub fn put(&self, note: &PlotNote, (x, y): (f64, f64)) -> PlotNote {
        let mut note = note.clone();
        match note.place {
            NotePlace::Data => {
                note.x = self.x.write(x);
                note.y = self.y.write(y);
            }
            NotePlace::Plot => {
                let share = |range: &Range<i32>, at: f64| {
                    let start = f64::from(range.start) + self.inset();
                    let room = f64::from(range.end) - self.inset() - start;
                    percent((at - start) / room.max(1.0))
                };
                note.x = share(&self.x.pixels, x);
                note.y = share(&self.y.pixels, y);
            }
        }
        note
    }

    /// `note`, drawn at `placed`, moved by some pixels held at `grip`. Moving
    /// the text of a note with an arrow leaves the arrow's tip where it is.
    pub fn drag(
        &self,
        note: &PlotNote,
        placed: &PlacedNote,
        grip: NoteGrip,
        by: (f64, f64),
    ) -> MovedNote {
        let size = (placed.text.2 - placed.text.0, placed.text.3 - placed.text.1);
        let mut moved = note.clone();
        let Some(point) = placed.point else {
            let share = |range: &Range<i32>, low: i32, size: i32, by: f64, was: &str| {
                let room = f64::from(range.end - range.start - size) - 2.0 * self.inset();
                // Text as wide as the plot has nowhere to go.
                if by == 0.0 || room <= 0.0 {
                    return was.to_owned();
                }
                let start = f64::from(range.start) + self.inset();
                percent((f64::from(low) + by - start) / room)
            };
            moved.x = share(&self.x.pixels, placed.text.0, size.0, by.0, &note.x);
            moved.y = share(&self.y.pixels, placed.text.1, size.1, by.1, &note.y);
            let text = moved.shares().map_or(placed.text, |shares| {
                free_place::place(
                    shares,
                    size,
                    (&self.x.pixels, &self.y.pixels),
                    self.pixel_scale,
                )
            });
            return MovedNote {
                note: moved,
                text,
                point: None,
            };
        };
        let mut at = point;
        if note.points() && grip == NoteGrip::Text {
            // The text stays where it is let go, kept inside the box.
            let middle = |low: i32, size: i32, by: f64, range: &Range<i32>, point: i32| {
                let low = f64::from(low) + by;
                let last = f64::from(range.end - size).max(f64::from(range.start));
                let low = low.clamp(f64::from(range.start), last);
                let off = low + f64::from(size) / 2.0 - f64::from(point);
                (off / self.pixel_scale).round() as i32
            };
            let (x, y) = (&self.x.pixels, &self.y.pixels);
            moved.offset = Some((
                middle(placed.text.0, size.0, by.0, x, point.0),
                middle(placed.text.1, size.1, by.1, y, point.1),
            ));
        } else {
            let to = |axis: &DrawnAxis, at: i32, by: f64| {
                let (low, high) = (f64::from(axis.pixels.start), f64::from(axis.pixels.end));
                (f64::from(at) + by).clamp(low, high)
            };
            let to = (to(&self.x, point.0, by.0), to(&self.y, point.1, by.1));
            // An axis it does not move along keeps what was typed.
            if by.0 != 0.0 {
                moved.x = self.x.write(to.0);
            }
            if by.1 != 0.0 {
                moved.y = self.y.write(to.1);
            }
            at = (to.0.round() as i32, to.1.round() as i32);
        }
        let (text, _) = data_place(
            &moved,
            at,
            size,
            (&self.x.pixels, &self.y.pixels),
            self.pixel_scale,
        );
        MovedNote {
            note: moved,
            text,
            point: Some(at),
        }
    }
}

/// A share from 0 to 1 as a percentage, to a tenth.
fn percent(share: f64) -> String {
    format!("{}", (share.clamp(0.0, 1.0) * 1000.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot_style::AxisStyle;

    fn axis(
        names: Option<&[String]>,
        words: AxisWords<'_>,
        log: bool,
        shown: (f64, f64),
    ) -> DrawnAxis {
        let axis = NoteAxis {
            names,
            words,
            log,
            style: &AxisStyle::default(),
        };
        DrawnAxis::new(&axis, shown, (100, 500), &(100..500))
    }

    #[test]
    fn positions_have_the_digits_that_pixels_tell_apart() {
        let numbers = |shown| axis(None, AxisWords::Numbers, false, shown);
        assert_eq!(numbers((0.0, 100.0)).write(300.0), "50");
        assert_eq!(numbers((0.0, 100.0)).write(301.0), "50.2");
        assert_eq!(numbers((0.0, 1.0)).write(232.0), "0.33");
        assert_eq!(numbers((0.0, 4e6)).write(233.0), "1330000");
        assert_eq!(numbers((-0.001, 0.001)).write(300.0), "0");
        // Outside the box it is at its edge, and never rounded out of it.
        assert_eq!(numbers((0.0, 37.284)).write(900.0), "37.28");
        assert_eq!(numbers((-1.286, 5.0)).write(0.0), "-1.28");
        // A log axis from 1 to 10 000: more digits for smaller values.
        let log = axis(None, AxisWords::Numbers, true, (0.0, 4.0));
        assert_eq!(
            (log.write(200.0), log.write(400.0)),
            ("10".into(), "1000".into())
        );
        assert_eq!(log.write(130.0), "2");

        let day = 86_400_000.0;
        let start = 1_772_323_200_000.0; // 2026-03-01 00:00
        let time = |span: f64| axis(None, AxisWords::Times, false, (start, start + span));
        assert_eq!(time(day).write(300.0), "2026-03-01 12:00");
        assert_eq!(time(day / 24.0).write(301.0), "2026-03-01 00:30:09");
        assert_eq!(time(1_000.0).write(301.0), "2026-03-01 00:00:00.503");
        let hours = axis(None, AxisWords::Hours, false, (0.0, 24.0));
        assert_eq!(
            (hours.write(300.0), hours.write(500.0)),
            ("12:00".into(), "24:00".into())
        );
        let days = [(1.0, "Mon"), (2.0, "Tue"), (3.0, "Wed")];
        let named = axis(None, AxisWords::Named(&days), false, (1.0, 3.0));
        assert_eq!(
            (named.write(300.0), named.write(350.0)),
            ("Tue".into(), "2.25".into())
        );
    }

    #[test]
    fn categories_are_named_with_how_far_within_them() {
        let names = ["A", "B\\n", "a", "House (2)"].map(str::to_owned);
        let axis = axis(Some(&names), AxisWords::Numbers, false, (-0.5, 3.5));
        // Each is 100 pixels wide, the first's middle at 150.
        assert_eq!(axis.write(150.0), "A (1)");
        assert_eq!(axis.write(152.0), "A (1)");
        assert_eq!(axis.write(175.0), "A (1) + 0.25");
        assert_eq!(axis.write(250.0), "B\\\\n");
        assert_eq!(axis.write(320.0), "a (2) - 0.3");
        assert_eq!(axis.write(450.0), "House (2)");
        // And read back.
        let style = AxisStyle::default();
        let read = NoteAxis {
            names: Some(&names),
            words: AxisWords::Numbers,
            log: false,
            style: &style,
        };
        for pixel in [150.0, 175.0, 250.0, 320.0, 450.0, 480.0] {
            let at = read.read(&axis.write(pixel), (-0.5, 3.5)).unwrap();
            assert!((at - axis.value(pixel)).abs() < 0.04, "{pixel}: {at}");
        }
    }
}
