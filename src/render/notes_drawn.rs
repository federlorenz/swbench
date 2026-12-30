//! Notes on every plot type, on panels, on log axes and in combined figures.
use super::panel_grid::{every_type, field, grid, settings, view, Study};
use super::*;
use crate::plot_style::{Color, TextLook};
use crate::plot_view::{NotePlace, NoteSide, PlotNote, PlotPanel, PlotSettings};

const MAGENTA: [u8; 3] = [255, 0, 255];
const GREEN: [u8; 3] = [0, 200, 0];

fn note(text: &str, x: &str, y: &str) -> PlotNote {
    PlotNote {
        text: text.into(),
        x: x.into(),
        y: y.into(),
        ..PlotNote::default()
    }
}

fn free(text: &str, across: &str, down: &str) -> PlotNote {
    PlotNote {
        place: NotePlace::Plot,
        ..note(text, across, down)
    }
}

fn arrow(text: &str, x: &str, y: &str, side: NoteSide) -> PlotNote {
    PlotNote {
        arrow: true,
        side,
        ..note(text, x, y)
    }
}

fn with(mut settings: PlotSettings, notes: Vec<PlotNote>) -> PlotSettings {
    settings.notes = PlotNotes { notes };
    settings
}

fn on_panel(mut note: PlotNote, values: &[(&str, &str)]) -> PlotNote {
    note.panel = values
        .iter()
        .map(|(name, value)| (field(name), serde_json::json!({ "Text": value })))
        .collect();
    note
}

fn nearly(pixel: Rgb, color: [u8; 3]) -> bool {
    pixel.0.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 80)
}

/// The pixels of nearly this colour: a box around them, and their number.
fn colored(image: &Bitmap, color: [u8; 3]) -> Option<([u32; 4], usize)> {
    let mut found: Option<([u32; 4], usize)> = None;
    for (index, pixel) in image.pixels.iter().enumerate() {
        if !nearly(*pixel, color) {
            continue;
        }
        let width = image.size[0];
        let (x, y) = ((index % width) as u32, (index / width) as u32);
        let (area, count) = found.get_or_insert(([x, y, x, y], 0));
        *area = [
            area[0].min(x),
            area[1].min(y),
            area[2].max(x),
            area[3].max(y),
        ];
        *count += 1;
    }
    found
}

/// A position on each plot type's axes, as they write it.
fn positions() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("line", "2026-03-02 19:00", "150"),
        ("box", "Kitchen", "100"),
        ("scatter", "24", "110"),
        ("density", "24", "110"),
        ("histogram", "100", "4"),
        ("ecdf", "100", "50"),
        ("bar", "Kitchen", "60"),
        ("bars-on-side", "60", "Kitchen"),
        ("rows-counted", "kitchen", "12"),
        ("heatmap", "2026-03-02 07:00", "Kitchen"),
        ("paired", "Evening", "70"),
        ("events", "2", "100"),
        ("map", "36.8112", "-1.2775"),
        ("estimates", "130", "H1"),
        ("timeline", "2026-03-02 19:30", "Control · Dry · H1"),
    ]
}

#[test]
fn every_plot_type_takes_notes() -> Result<()> {
    let study = Study::new()?;
    let plots: std::collections::HashMap<_, _> = every_type().into_iter().collect();
    for (name, x, y) in positions() {
        let mut plain = plots[name].clone();
        plain.panel = PlotPanel::default();
        let notes = vec![
            arrow("Cooking", x, y, NoteSide::AboveRight),
            free("n = 6 households", "100", "100"),
        ];
        let (image, svg, _, drawn) = study
            .draw_noted(&with(plain, notes.clone()))
            .with_context(|| format!("drawing {name}"))?;
        reference_renders::check_image(&format!("notes-{name}.png"), &image)?;
        // A heatmap without panel mode still has a panel for each group.
        let panels = if name == "heatmap" { 5 } else { 1 };
        for note in &drawn {
            let expected = NoteDrawn {
                panels,
                shown: panels,
                problem: None,
            };
            assert_eq!(*note, expected, "{name}");
        }
        assert_eq!(svg.matches("Cooking").count(), panels, "{name}");
        assert_eq!(svg.matches("n = 6 households").count(), panels, "{name}");
    }
    Ok(())
}

/// An arrow's tip is just short of where a horizontal and a vertical
/// reference line at the same values cross, from every side and on a log
/// axis: the lines are drawn by other code.
#[test]
fn arrows_point_at_the_values_given() -> Result<()> {
    let study = Study::new()?;
    let plain = |log: bool| {
        let mut plot = settings(PlotType::Line, &["time"], &["pm25"], &[]);
        plot.panel = PlotPanel::default();
        plot.axes.y_log = log;
        plot
    };
    let (x, y) = ("2026-03-03 04:30", "90");
    for log in [false, true] {
        let mut crossed = plain(log);
        crossed.references.lines = [(ReferenceAxis::X, x), (ReferenceAxis::Y, y)]
            .map(|(axis, value)| ReferenceLine {
                axis,
                value: value.into(),
                color: GREEN,
                style: LineStyle::Solid,
                ..ReferenceLine::default()
            })
            .into();
        let (image, ..) = study.draw_noted(&crossed)?;
        // The longest green row and column are the two lines.
        let (width, height) = (image.size[0] as u32, image.size[1] as u32);
        let green =
            |x: u32, y: u32| nearly(image.pixels[y as usize * image.size[0] + x as usize], GREEN);
        let row = (0..height)
            .max_by_key(|&y| (0..width).filter(|&x| green(x, y)).count())
            .unwrap();
        let column = (0..width)
            .max_by_key(|&x| (0..height).filter(|&y| green(x, y)).count())
            .unwrap();
        for &side in NoteSide::ALL {
            let mut pointer = arrow("", x, y, side);
            pointer.look.color = Some(Color::opaque(MAGENTA));
            let (image, _, _, drawn) = study.draw_noted(&with(plain(log), vec![pointer]))?;
            let (right, down) = side.direction();
            if side == NoteSide::Over {
                // Neither a text nor an arrow is left to draw.
                assert_eq!(colored(&image, MAGENTA), None);
                continue;
            }
            assert_eq!(drawn[0].shown, 1);
            let ([left, top, end, bottom], count) = colored(&image, MAGENTA).unwrap();
            assert!(count >= 30, "{side:?}: {count}");
            // The tip is the end nearest the point; the tail lies `side`.
            let near = |way: i32, low: u32, high: u32, at: u32| match way {
                1 => low.abs_diff(at),
                -1 => high.abs_diff(at),
                _ => ((low + high) / 2).abs_diff(at),
            };
            let off = (near(right, left, end, column), near(down, top, bottom, row));
            assert!(off.0 <= 5 && off.1 <= 5, "{side:?}, log {log}: {off:?}");
            let far = (end - left).max(bottom - top);
            assert!((15..=32).contains(&far), "{side:?}: {far}");
        }
    }
    Ok(())
}

#[test]
fn a_note_is_on_the_panels_with_its_values() -> Result<()> {
    let study = Study::new()?;
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &["household"]);
    let at = ("2026-03-02 19:00", "140");
    let notes = vec![
        note("every", at.0, at.1),
        on_panel(note("rains", at.0, at.1), &[("season", "Wet")]),
        on_panel(
            arrow("one", at.0, at.1, NoteSide::Right),
            &[("season", "Wet"), ("arm", "LPG")],
        ),
        on_panel(free("other", "0", "0"), &[("season", "Cold")]),
    ];
    let count = |svg: &str| {
        ["every", "rains", "one", "other"].map(|text| svg.matches(&format!("\n{text}\n")).count())
    };
    // In rows and columns, the empty panel takes notes too.
    let (image, svg, _, drawn) = study.draw_noted(&with(line.clone(), notes.clone()))?;
    reference_renders::check_image("notes-on-panels.png", &image)?;
    assert_eq!(count(&svg), [6, 3, 1, 0]);
    assert_eq!(
        drawn.iter().map(|note| note.panels).collect::<Vec<_>>(),
        [6, 3, 1, 0]
    );
    assert_eq!(drawn[3].problem.as_deref(), Some("its panel is not shown"));
    // One after another, a panel is known by the same values.
    line.panel.grid = None;
    let (_, svg, ..) = study.draw_noted(&with(line.clone(), notes.clone()))?;
    assert_eq!(count(&svg), [5, 2, 1, 0]);
    // Both ways, the values to choose from are the same.
    let choices = panel_values(&study.plot(&line)?, &line.panel.variables);
    assert_eq!(
        choices[1],
        (
            field("season"),
            ["Dry", "Wet"]
                .map(|value| (serde_json::json!({ "Text": value }), value.to_owned()))
                .into()
        )
    );
    // Without panels, a note for one is left out and says so.
    line.panel = PlotPanel::default();
    let (_, svg, _, drawn) = study.draw_noted(&with(line.clone(), notes))?;
    assert_eq!(count(&svg), [1, 0, 0, 0]);
    assert!(drawn[1].problem.is_some());

    // With a range for each row, a value can be in some rows' ranges only.
    line.panel = grid(&["arm"]);
    line.axes.share_y = false;
    let (_, _, ranges, drawn) = study.draw_noted(&with(line, vec![note("high", at.0, "147")]))?;
    let within = ranges.iter().filter(|(_, y)| y.1 >= 147.0).count();
    assert!(within > 0 && within < 6);
    assert_eq!((drawn[0].panels, drawn[0].shown), (6, within));
    assert!(drawn[0].problem.as_ref().unwrap().contains("outside"));
    Ok(())
}

#[test]
fn a_note_without_a_place_is_left_out_and_the_plot_still_drawn() -> Result<()> {
    let study = Study::new()?;
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &[]);
    line.panel = PlotPanel::default();
    let (bare, _, ranges, _) = study.draw_noted(&line)?;
    for (x, y, problem) in [
        ("2027-03-02 19:00", "100", "outside the axis range"),
        ("2026-03-02 19:00", "9000", "outside the axis range"),
        ("22", "100", "not a date and time"),
        ("2026-03-02 19:00", "high", "not a number"),
    ] {
        let (image, _, own, drawn) =
            study.draw_noted(&with(line.clone(), vec![note("lost", x, y)]))?;
        assert!(drawn[0].problem.as_ref().unwrap().contains(problem));
        assert_eq!(drawn[0].shown, 0);
        // It neither widens the axes nor leaves a trace.
        assert_eq!(own, ranges);
        assert!(image.pixels == bare.pixels);
    }
    line.axes.y_log = true;
    let (.., drawn) = study.draw_noted(&with(line, vec![note("zero", "2026-03-02 19:00", "0")]))?;
    assert!(drawn[0].problem.as_ref().unwrap().contains("log axis"));
    let mut bars = settings(PlotType::Bar, &["room"], &["pm25"], &[]);
    bars.panel = PlotPanel::default();
    let (.., drawn) = study.draw_noted(&with(bars, vec![note("gone", "Attic", "10")]))?;
    assert!(drawn[0].problem.as_ref().unwrap().contains("Attic"));
    Ok(())
}

/// Text stays inside the plotting box, wherever it is put.
#[test]
fn notes_stay_inside_the_plotting_box() -> Result<()> {
    let study = Study::new()?;
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &[]);
    line.panel = PlotPanel::default();
    line.legend.show = false;
    // The box, coloured, is where the notes may be.
    let mut filled = line.clone();
    filled.style.canvas.plot_area = Some(Color::opaque(GREEN));
    let (image, ..) = study.draw_noted(&filled)?;
    let (inside, _) = colored(&image, GREEN).unwrap();
    let look = TextLook {
        color: Some(Color::opaque(MAGENTA)),
        bold: true,
        ..TextLook::default()
    };
    let mut places = Vec::new();
    for across in ["0", "50", "100"] {
        for down in ["0", "50", "100"] {
            let mut free = free("Two\\nlines here", across, down);
            free.look = look.clone();
            places.push(free);
        }
    }
    for &side in NoteSide::ALL {
        // At the end of the data, near the edge.
        let mut near = arrow("A longer text", "2026-03-03 23:00", "40", side);
        near.look = look.clone();
        places.push(near);
    }
    for place in places {
        let (image, _, _, drawn) = study.draw_noted(&with(line.clone(), vec![place.clone()]))?;
        assert_eq!(drawn[0].shown, 1);
        let ([left, top, right, bottom], _) = colored(&image, MAGENTA).unwrap();
        assert!(
            left > inside[0] && top > inside[1] && right < inside[2] && bottom < inside[3],
            "{place:?}"
        );
        // A corner's text is at that corner.
        if place.place == NotePlace::Plot {
            let (x, y) = ((left + right) / 2, (top + bottom) / 2);
            let third = |at: u32, low: u32, high: u32| 3 * (at - low) / (high - low);
            let percent = |text: &str| text.parse::<u32>().unwrap() / 50;
            assert_eq!(third(x, inside[0], inside[2]), percent(&place.x));
            assert_eq!(third(y, inside[1], inside[3]), percent(&place.y));
        }
    }
    Ok(())
}

#[test]
fn combined_figures_and_the_command_line_draw_the_notes() -> Result<()> {
    use crate::combined::{FigureHistory, FigureOptions, FigurePart};
    let study = Study::new()?;
    let cache = study.folder.path().join("cache");
    let mut line = settings(PlotType::Line, &["time"], &["pm25"], &["household"]);
    line.panel = PlotPanel::default();
    let notes = vec![
        arrow("Stove lit", "2026-03-02 19:00", "150", NoteSide::AboveRight),
        free("n = 6 households", "0", "0"),
    ];
    let noted = view(&with(line, notes))?;
    let parts = vec![
        FigurePart::from_history("First", &noted),
        FigurePart::from_history("Second", &noted),
    ];
    let settings = FigureHistory::combine(parts, FigureOptions::default())?.settings();
    let cells = settings
        .parts
        .cells
        .iter()
        .flatten()
        .map(|part| {
            let part = combined::prepare_part(&cache, &study.revision, part);
            part.map(combined::PartCell::Ready)
                .map_err(|message| anyhow!(message))
        })
        .collect::<Result<Vec<_>>>()?;
    let figure = combined::CombinedFigure {
        settings: &settings,
        cells: &cells,
        space: None,
        problems: None,
    };
    reference_renders::check_image("notes-in-figure.png", &render_bitmap(&figure, 96.0)?)?;

    let drawn = ViewPlot::prepare(&cache, &study.revision, &noted)?;
    let path = study.folder.path().join("view.svg");
    export(&drawn.figure(), ExportFormat::Svg, &path)?;
    assert!(std::fs::read_to_string(&path)?.contains("Stove lit"));
    let path = study.folder.path().join("view.pdf");
    export(&drawn.figure(), ExportFormat::Pdf, &path)?;
    Ok(())
}

/// Plots of every type without panels, by name.
fn plain_plots() -> Vec<(&'static str, PlotSettings)> {
    let mut plots = every_type();
    for (_, plot) in &mut plots {
        plot.panel = PlotPanel::default();
    }
    plots
}

fn near(a: i32, b: f64, allowed: f64) -> bool {
    (f64::from(a) - b).abs() <= allowed
}

/// A click gives the position whose note is then drawn where the click was.
#[test]
fn a_click_is_written_as_the_axes_write_it() -> Result<()> {
    let study = Study::new()?;
    for (name, plot) in plain_plots() {
        for log in [false, true] {
            let mut plot = plot.clone();
            if log {
                if !matches!(name, "line" | "scatter") {
                    continue;
                }
                plot.axes.y_log = true;
            }
            let (.., shown) = study.draw_shown(&plot)?;
            let panel = &shown.panels[0];
            let at = |range: &std::ops::Range<i32>, share: f64| {
                f64::from(range.start) + share * f64::from(range.end - range.start)
            };
            for (x, y) in [
                (0.0, 1.0),
                (0.13, 0.81),
                (0.5, 0.37),
                (0.77, 0.6),
                (1.0, 0.0),
            ] {
                let click = (at(&panel.x.pixels, x), at(&panel.y.pixels, y));
                assert!(panel.holds(click));
                let note = panel.put(&note("here", "", ""), click);
                let (.., shown) = study.draw_shown(&with(plot.clone(), vec![note.clone()]))?;
                assert_eq!(shown.notes[0].problem, None, "{name}: {note:?}");
                let point = shown.panels[0].notes[0].point.unwrap();
                // Categories: a twentieth of one, or half a narrow cell.
                let allowed = |categories: usize, range: &std::ops::Range<i32>| {
                    if categories == 0 {
                        return 2.0;
                    }
                    let wide = f64::from(range.end - range.start) / categories as f64;
                    if wide > 10.0 {
                        0.05 * wide + 1.0
                    } else {
                        0.5 * wide + 2.0
                    }
                };
                let count = |word: &str| usize::from(word.contains(char::is_alphabetic));
                let categories = match name {
                    "heatmap" => (48, 2),
                    "box" | "bar" | "rows-counted" => (2, 0),
                    "bars-on-side" => (0, 2),
                    "paired" => (10, 0),
                    "estimates" => (0, 6),
                    "timeline" => (0, 10),
                    _ => (0, 0),
                };
                assert_eq!(count(&note.y) > 0, categories.1 > 0, "{name}: {note:?}");
                assert!(
                    near(point.0, click.0, allowed(categories.0, &panel.x.pixels))
                        && near(point.1, click.1, allowed(categories.1, &panel.y.pixels)),
                    "{name}, log {log}: clicked {click:?}, drawn {point:?}: {note:?}"
                );
                // A free note goes under the click too.
                let free = panel.put(&free("here", "", ""), click);
                assert!(free.shares().is_ok(), "{free:?}");
            }
        }
    }
    Ok(())
}

/// The places reported are those of the finished picture, in shares of it.
#[test]
fn a_note_is_found_where_the_picture_shows_it() -> Result<()> {
    let study = Study::new()?;
    let (_, line) = plain_plots().swap_remove(0);
    for mut note in [
        free("free", "30", "50"),
        arrow("", "2026-03-02 14:00", "100", NoteSide::Right),
    ] {
        note.look.color = Some(Color::opaque(MAGENTA));
        let (image, _, _, shown) = study.draw_shown(&with(line.clone(), vec![note]))?;
        let ([left, top, right, bottom], _) = colored(&image, MAGENTA).unwrap();
        let scale = f64::from(shown.size.0) / image.size[0] as f64;
        let placed = shown.panels[0].notes[0];
        match placed.point {
            // The arrow's tip is 3 pixels right of its point.
            Some(point) => {
                assert!(near(point.0, (f64::from(left) - 3.0) * scale, 3.0 * scale));
                let middle = f64::from(top + bottom) / 2.0 * scale;
                assert!(near(point.1, middle, 2.0 * scale));
            }
            None => {
                let inside = [
                    (placed.text.0, left, true),
                    (placed.text.1, top, true),
                    (placed.text.2, right, false),
                    (placed.text.3, bottom, false),
                ];
                for (edge, at, before) in inside {
                    let off = f64::from(at) * scale - f64::from(edge);
                    let off = if before { off } else { -off };
                    assert!((-2.0 * scale..8.0 * scale).contains(&off), "{edge} {at}");
                }
            }
        }
    }
    Ok(())
}

/// A dragged note is drawn where the drag showed it.
#[test]
fn a_dragged_note_goes_where_it_was_let_go() -> Result<()> {
    let study = Study::new()?;
    let (_, line) = plain_plots().swap_remove(0);
    let at = ("2026-03-02 14:00", "100");
    let mut notes = vec![free("free note", "40", "60"), note("no arrow", at.0, at.1)];
    notes.extend(
        NoteSide::ALL
            .iter()
            .map(|&side| arrow("Stove lit", at.0, at.1, side)),
    );
    let close = |a: notes::Box4, b: notes::Box4, allowed: f64| {
        near(a.0, b.0.into(), allowed) && near(a.1, b.1.into(), allowed)
    };
    for before in notes {
        let (.., shown) = study.draw_shown(&with(line.clone(), vec![before.clone()]))?;
        let panel = &shown.panels[0];
        let placed = panel.notes[0];
        for grip in [NoteGrip::Text, NoteGrip::Point] {
            for by in [
                (0.0, 0.0),
                (60.0, 0.0),
                (0.0, -45.0),
                (-70.0, 50.0),
                (900.0, 900.0),
            ] {
                let moved = panel.drag(&before, &placed, grip, by);
                let (.., shown) =
                    study.draw_shown(&with(line.clone(), vec![moved.note.clone()]))?;
                assert_eq!(shown.notes[0].problem, None);
                let drawn = shown.panels[0].notes[0];
                let what = format!("{before:?} {grip:?} by {by:?}: {moved:?}, drawn {drawn:?}");
                assert!(close(drawn.text, moved.text, 2.0), "{what}");
                let around = before.points() && grip == NoteGrip::Text;
                if around {
                    // The tip stays where it was.
                    assert_eq!((&moved.note.x, &moved.note.y), (&before.x, &before.y));
                    assert_eq!(drawn.point, placed.point, "{what}");
                    // The text is where it was let go, or at the edge.
                    if by.0 < 900.0 {
                        let to = (placed.text.0 + by.0 as i32, placed.text.1 + by.1 as i32);
                        assert!(close(drawn.text, (to.0, to.1, 0, 0), 2.0), "{what}");
                    }
                } else if by.0 < 900.0 {
                    let to = placed
                        .point
                        .map(|point| (point.0 + by.0 as i32, point.1 + by.1 as i32));
                    if let (Some(to), Some(point)) = (to, drawn.point) {
                        assert!(near(point.0, to.0.into(), 1.5), "{what}");
                        assert!(near(point.1, to.1.into(), 1.5), "{what}");
                    }
                    if before.place == NotePlace::Plot {
                        let to = placed.text;
                        let to = (to.0 + by.0 as i32, to.1 + by.1 as i32, 0, 0);
                        assert!(close(drawn.text, to, 1.5), "{what}");
                    }
                }
                // Along an axis it does not move on, what was typed stays.
                if !around && by.0 == 0.0 {
                    assert_eq!(moved.note.x, before.x);
                }
                if !around && by.1 == 0.0 {
                    assert_eq!(moved.note.y, before.y);
                }
            }
        }
    }
    Ok(())
}

/// On a paired plot the same category comes once for each group.
#[test]
fn a_repeated_category_is_told_apart_by_its_number() -> Result<()> {
    let study = Study::new()?;
    let plots: std::collections::HashMap<_, _> = plain_plots().into_iter().collect();
    let point = |x: &str| -> Result<Option<i32>> {
        let plot = with(plots["paired"].clone(), vec![note("here", x, "60")]);
        let (.., shown) = study.draw_shown(&plot)?;
        let placed = shown.panels[0].notes.first();
        Ok(placed.and_then(|placed| placed.point).map(|point| point.0))
    };
    let first = point("Evening")?.unwrap();
    assert_eq!(point("evening (1)")?, Some(first));
    let (second, third) = (
        point("Evening (2)")?.unwrap(),
        point("Evening (3)")?.unwrap(),
    );
    assert!(first < second && second < third);
    // Groups are evenly spaced, and parts of a category lie between.
    assert!((third - second - (second - first)).abs() <= 1);
    let (after, back) = (
        point("Evening (2) + 0.5")?.unwrap(),
        point("Evening (2) - 0.5")?,
    );
    assert!(second < after && after < third && back.unwrap() < second);
    assert_eq!(point("Evening (6)")?, None);
    assert_eq!(point("Evening (0)")?, None);
    assert_eq!(point("Evening + 3")?, None);
    // A click on the third is written as the third.
    let (.., shown) = study.draw_shown(&plots["paired"])?;
    let put = shown.panels[0].put(&note("here", "", ""), (f64::from(third), 100.0));
    assert_eq!(put.x, "Evening (3)");
    Ok(())
}
