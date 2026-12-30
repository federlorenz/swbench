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
