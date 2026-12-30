//! Draws a plot's notes on one panel, over everything else on it.
use super::note_moves::{DrawnAxis, NotesPanel, PlacedNote};
use super::{plot_text, styled, unescape, Window, XAxis};
use crate::plot_style::AxisStyle;
use crate::plot_view::{AxisWords, NotePlace, PlotNote};
use anyhow::{anyhow, Result};
use plotters::{
    coord::Shift,
    prelude::*,
    style::text_anchor::{HPos, Pos, VPos},
};
use std::ops::Range;

/// What became of a note: on how many of its panels it is drawn, and why it
/// is left out of the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteDrawn {
    pub panels: usize,
    pub shown: usize,
    pub problem: Option<String>,
}

/// One axis as notes read positions along it.
pub struct NoteAxis<'a> {
    /// The rows' or categories' names, for an axis that has them.
    pub names: Option<&'a [String]>,
    pub words: AxisWords<'a>,
    pub log: bool,
    pub style: &'a AxisStyle,
}

impl<'a> NoteAxis<'a> {
    pub(super) fn of_x(axis: &'a XAxis, log: bool, style: &'a AxisStyle) -> Self {
        let (names, words) = match axis {
            XAxis::Time => (None, AxisWords::Times),
            XAxis::Numeric => (None, AxisWords::Numbers),
            XAxis::Named(names) => (None, AxisWords::Named(names)),
            XAxis::Hours => (None, AxisWords::Hours),
            XAxis::Categories(names) => (Some(names.as_slice()), AxisWords::Numbers),
        };
        Self {
            names,
            words,
            log,
            style,
        }
    }

    /// Where `text` lies along the axis, within `shown` if it can be. A
    /// category's name can say which of several of that name it is, and how
    /// far on towards the next category or back: `Evening (2) + 0.25`.
    pub fn read(&self, text: &str, shown: (f64, f64)) -> Result<f64> {
        let Some(names) = self.names else {
            let value = self.words.read(text)?;
            anyhow::ensure!(
                !self.log || value > 0.0,
                "a log axis has no place for {}",
                text.trim()
            );
            return Ok(if self.log { value.log10() } else { value });
        };
        let wanted = plot_text::one_line(&unescape(text.trim()));
        let found = self.find(names, &wanted, shown).or_else(|| {
            let aside = [(" + ", 1.0), (" - ", -1.0)]
                .iter()
                .find_map(|(sign, way)| {
                    let (name, aside) = wanted.rsplit_once(sign)?;
                    let aside: f64 = aside.trim().parse().ok()?;
                    (0.0..=1.0)
                        .contains(&aside)
                        .then(|| (name.trim_end(), way * aside))
                });
            let (name, aside) = aside?;
            Some(self.find(names, name, shown)? + aside)
        });
        found.ok_or_else(|| anyhow!("there is no \u{201c}{}\u{201d} on the axis", text.trim()))
    }

    /// The category of this name, perhaps with its number among several.
    fn find(&self, names: &[String], wanted: &str, shown: (f64, f64)) -> Option<f64> {
        // Rows of several panels can have the same name: those on this one
        // come first.
        let nth = |wanted: &str, number: usize| {
            // A name may be typed as the data have it or as the axis words it,
            // and a time or number that names a category in any form of it.
            let value = |text: &str| {
                let read = |words: AxisWords<'_>| words.read(text).ok();
                read(AxisWords::Times).or_else(|| read(AxisWords::Numbers))
            };
            let typed = value(wanted);
            let named = |name: &String| {
                names_match(name, wanted)
                    || names_match(&self.style.tick_label(name), wanted)
                    || (typed.is_some() && value(name) == typed)
            };
            let at = || {
                let named = names.iter().enumerate().filter(|(_, name)| named(name));
                named.map(|(position, _)| position as f64)
            };
            let on_panel = |at: &f64| (shown.0..=shown.1).contains(at);
            at().filter(on_panel)
                .nth(number)
                .or_else(|| at().nth(number))
        };
        nth(wanted, 0).or_else(|| {
            let (name, number) = wanted.strip_suffix(')')?.rsplit_once(" (")?;
            nth(
                name.trim_end(),
                number.parse::<usize>().ok()?.checked_sub(1)?,
            )
        })
    }
}

/// Whether two names are the same but for capitals and lines.
pub fn names_match(a: &str, b: &str) -> bool {
    let plain = |name: &str| plot_text::one_line(name).trim().to_lowercase();
    plain(a) == plain(b)
}

/// A panel that notes are drawn on.
pub struct NotePanel<'a, DB: DrawingBackend> {
    pub area: &'a DrawingArea<DB, Shift>,
    pub to_pixel: &'a dyn Fn(f64, f64) -> (i32, i32),
    pub window: Window,
    pub x_axis: NoteAxis<'a>,
    pub y_axis: NoteAxis<'a>,
    pub x_pixels: &'a Range<i32>,
    pub y_pixels: &'a Range<i32>,
    pub text_styles: styled::TextStyles,
    /// The text size of a note that sets none.
    pub text_size: u32,
    pub background: RGBColor,
    pub pixel_scale: f64,
}

/// A rectangle's left, top, right and bottom.
pub type Box4 = (i32, i32, i32, i32);

/// `size` placed from `left_top`, moved to lie within `bounds`, with its left
/// and top in them where it is larger.
fn kept_within((left, top): (i32, i32), size: (i32, i32), bounds: Box4) -> Box4 {
    let left = left.min(bounds.2 - size.0).max(bounds.0);
    let top = top.min(bounds.3 - size.1).max(bounds.1);
    (left, top, left + size.0, top + size.1)
}

fn scaled(pixels: f64, pixel_scale: f64) -> i32 {
    (pixels * pixel_scale).round() as i32
}

/// Where the text of a note at `point` lies in a plotting box, and whether
/// it is to the left (-1) or right (1) of the point.
pub fn data_place(
    note: &PlotNote,
    point: (i32, i32),
    size: (i32, i32),
    (x_pixels, y_pixels): (&Range<i32>, &Range<i32>),
    pixel_scale: f64,
) -> (Box4, i32) {
    let edge = scaled(3.0, pixel_scale);
    let bounds = (
        x_pixels.start + edge,
        y_pixels.start + edge,
        x_pixels.end - edge,
        y_pixels.end - edge,
    );
    if let Some((right, down)) = note.offset {
        let middle =
            |at: i32, off: i32, size: i32| at + scaled(f64::from(off), pixel_scale) - size / 2;
        let corner = (
            middle(point.0, right, size.0),
            middle(point.1, down, size.1),
        );
        return (kept_within(corner, size, bounds), 0);
    }
    // The text's nearest side or corner lies the gap away.
    let beside = |(right, down): (i32, i32)| {
        let gap = f64::from(note.gap());
        let step = if right != 0 && down != 0 {
            scaled(gap * std::f64::consts::FRAC_1_SQRT_2, pixel_scale)
        } else {
            scaled(gap, pixel_scale)
        };
        let along = |at: i32, way: i32, size: i32| match way {
            -1 => at - step - size,
            1 => at + step,
            _ => at - size / 2,
        };
        let corner = (along(point.0, right, size.0), along(point.1, down, size.1));
        kept_within(corner, size, bounds)
    };
    let (right, down) = note.side.direction();
    let place = beside((right, down));
    // Without room there, it would cover its own point: the other side is
    // used if that is any better.
    if (right, down) != (0, 0) && holds(place, point) {
        let other = beside((-right, -down));
        if !holds(other, point) {
            return (other, -right);
        }
    }
    (place, right)
}

/// Where free notes lie.
pub mod free_place {
    use super::{scaled, Box4, Range};

    /// The gap between text and the edges of the plotting box.
    pub fn inset(pixel_scale: f64) -> i32 {
        scaled(8.0, pixel_scale)
    }

    /// Text these shares across and down. Its own point at the same share
    /// lies there, so that it is inside the box at every edge and corner.
    pub fn place(
        (across, down): (f64, f64),
        size: (i32, i32),
        (x_pixels, y_pixels): (&Range<i32>, &Range<i32>),
        pixel_scale: f64,
    ) -> Box4 {
        let inset = inset(pixel_scale);
        let at = |range: &Range<i32>, size: i32, share: f64| {
            let room = (range.end - range.start - 2 * inset - size).max(0);
            range.start + inset + (f64::from(room) * share).round() as i32
        };
        let (left, top) = (at(x_pixels, size.0, across), at(y_pixels, size.1, down));
        (left, top, left + size.0, top + size.1)
    }
}

fn holds(area: Box4, (x, y): (i32, i32)) -> bool {
    (area.0..=area.2).contains(&x) && (area.1..=area.3).contains(&y)
}

/// Where a line from the middle of `area` to `to` leaves it.
fn way_out(area: Box4, to: (i32, i32)) -> (f64, f64) {
    let middle = (
        f64::from(area.0 + area.2) / 2.0,
        f64::from(area.1 + area.3) / 2.0,
    );
    let half = (
        f64::from(area.2 - area.0) / 2.0,
        f64::from(area.3 - area.1) / 2.0,
    );
    let (dx, dy) = (f64::from(to.0) - middle.0, f64::from(to.1) - middle.1);
    let share = |half: f64, d: f64| {
        if d == 0.0 {
            f64::INFINITY
        } else {
            half / d.abs()
        }
    };
    let out = share(half.0, dx).min(share(half.1, dy)).min(1.0);
    (middle.0 + dx * out, middle.1 + dy * out)
}

impl<DB: DrawingBackend> NotePanel<'_, DB> {
    fn px(&self, pixels: u32) -> i32 {
        (f64::from(pixels) * self.pixel_scale).round() as i32
    }

    /// Draw the note, the plot's `index`th, or say why it has no place on
    /// this panel.
    pub fn draw(
        &self,
        index: usize,
        note: &PlotNote,
    ) -> Result<std::result::Result<PlacedNote, String>> {
        let (font, color) = self.text_styles.resolve(&note.look, self.text_size)?;
        let text = unescape(note.text.trim());
        let size = if text.is_empty() {
            (0, 0)
        } else {
            plot_text::measure(&font, &text)?
        };
        if note.place == NotePlace::Plot {
            let (across, down) = match note.shares() {
                Ok(shares) => shares,
                Err(error) => return Ok(Err(error.to_string())),
            };
            let place = free_place::place(
                (across, down),
                size,
                (self.x_pixels, self.y_pixels),
                self.pixel_scale,
            );
            let align = if across < 1.0 / 3.0 {
                HPos::Left
            } else if across > 2.0 / 3.0 {
                HPos::Right
            } else {
                HPos::Center
            };
            self.write(note, &text, (font, color), place, align)?;
            return Ok(Ok(PlacedNote {
                index,
                text: place,
                point: None,
            }));
        }
        let read = |name: &str, axis: &NoteAxis<'_>, text: &str, shown| {
            axis.read(text, shown)
                .map_err(|error| format!("along {name}, {error}"))
        };
        let position = match (
            read("X", &self.x_axis, &note.x, self.window.x),
            read("Y", &self.y_axis, &note.y, self.window.y),
        ) {
            (Ok(x), Ok(y)) => (x, y),
            (Err(problem), _) | (_, Err(problem)) => return Ok(Err(problem)),
        };
        if !self.window.contains(position) {
            return Ok(Err("its position is outside the axis range".into()));
        }
        let point = (self.to_pixel)(position.0, position.1);
        let (place, align) = data_place(
            note,
            point,
            size,
            (self.x_pixels, self.y_pixels),
            self.pixel_scale,
        );
        if note.points() {
            self.arrow(place, point, color)?;
        }
        let align = match align {
            1 => HPos::Left,
            -1 => HPos::Right,
            _ => HPos::Center,
        };
        self.write(note, &text, (font, color), place, align)?;
        Ok(Ok(PlacedNote {
            index,
            text: place,
            point: Some(point),
        }))
    }

    /// The panel as the mouse finds it, with the notes drawn on it.
    pub fn shown(&self, notes: Vec<PlacedNote>) -> NotesPanel {
        let (x, y) = (self.window.x, self.window.y);
        let (start, end) = ((self.to_pixel)(x.0, y.0), (self.to_pixel)(x.1, y.1));
        NotesPanel {
            x: DrawnAxis::new(&self.x_axis, x, (start.0, end.0), self.x_pixels),
            y: DrawnAxis::new(&self.y_axis, y, (start.1, end.1), self.y_pixels),
            pixel_scale: self.pixel_scale,
            notes,
        }
    }

    fn write(
        &self,
        note: &PlotNote,
        text: &str,
        (font, color): (FontDesc<'_>, RGBAColor),
        place: Box4,
        align: HPos,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if note.backing {
            let edge = self.px(2);
            self.area
                .draw(&Rectangle::new(
                    [
                        (place.0 - edge, place.1 - edge),
                        (place.2 + edge, place.3 + edge),
                    ],
                    self.background.mix(0.75).filled(),
                ))
                .map_err(|error| anyhow!("{error}"))?;
        }
        let x = match align {
            HPos::Left => place.0,
            HPos::Right => place.2,
            HPos::Center => (place.0 + place.2) / 2,
        };
        let look = TextStyle::from(font)
            .color(&color)
            .pos(Pos::new(align, VPos::Center));
        plot_text::draw(self.area, text, &look, (x, (place.1 + place.3) / 2))
            .map_err(|error| anyhow!("{error}"))
    }

    /// An arrow from the text's edge to just short of its point.
    fn arrow(&self, text: Box4, point: (i32, i32), color: RGBAColor) -> Result<()> {
        let draw_error = |error| anyhow!("{error}");
        let edge = self.px(3);
        let text = (text.0 - edge, text.1 - edge, text.2 + edge, text.3 + edge);
        if holds(text, point) {
            return Ok(());
        }
        let from = way_out(text, point);
        let (dx, dy) = (f64::from(point.0) - from.0, f64::from(point.1) - from.1);
        let length = dx.hypot(dy);
        let short = 3.0 * self.pixel_scale;
        let head = (8.0 * self.pixel_scale).min(length - short);
        if head <= 1.0 {
            return Ok(());
        }
        let (dx, dy) = (dx / length, dy / length);
        let at = |along: f64, aside: f64| {
            (
                (from.0 + dx * along - dy * aside).round() as i32,
                (from.1 + dy * along + dx * aside).round() as i32,
            )
        };
        let tip = length - short;
        let width = (1.5 * self.pixel_scale).round().max(1.0) as u32;
        self.area
            .draw(&PathElement::new(
                [at(0.0, 0.0), at(tip - head * 0.8, 0.0)],
                color.stroke_width(width),
            ))
            .map_err(draw_error)?;
        let half = head * 0.4;
        self.area
            .draw(&Polygon::new(
                [at(tip, 0.0), at(tip - head, half), at(tip - head, -half)],
                color.filled(),
            ))
            .map_err(draw_error)
    }
}
