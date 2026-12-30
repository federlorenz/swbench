//! A figure's PDF, from its SVG: lines and text stay lines and text, at the
//! canvas's size, with the fonts it uses held in the file.

use super::plot_fonts;
use crate::plot_view::PlotVisual;
use anyhow::{anyhow, Result};
use plotters::style::FontStyle;
use std::sync::Arc;
use svg2pdf::usvg::{self, fontdb};

/// The size Plotters gives a font over the size its SVG writes.
const SIZE_OF_SVG: f64 = 1.24;

/// The SVG with its text where a PNG has it, and with see-through shapes that
/// a PDF writes shortly.
///
/// Plotters' SVG text is a little smaller than its bitmap text, for which the
/// plots are laid out, and stands a little lower. A shape's `opacity` makes a
/// PDF store the shape as a picture of its own, which its fill's or its
/// line's opacity does not; the shapes here have only one of the two.
fn prepared(svg: &str) -> String {
    // Where a line's `name` attribute is, and its value.
    fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
        let start = line.find(&format!(" {name}=\""))? + name.len() + 3;
        let end = start + line[start..].find('"')?;
        Some(&line[start..end])
    }
    let heights: Vec<(&str, bool, bool, f64)> = plot_fonts::registered()
        .into_iter()
        .filter_map(|(family, style, bytes)| {
            let face = ttf_parser::Face::parse(bytes, 0).ok()?;
            let height = f64::from(face.ascender()) - f64::from(face.descender());
            let regular = matches!(style, FontStyle::Normal | FontStyle::Bold);
            let bold = matches!(style, FontStyle::Bold);
            Some((
                family,
                bold,
                regular,
                height / f64::from(face.units_per_em()),
            ))
        })
        .collect();
    let mut prepared = String::with_capacity(svg.len() + svg.len() / 16);
    for line in svg.split_inclusive('\n') {
        let shape = [
            "<circle ",
            "<rect ",
            "<polygon ",
            "<polyline ",
            "<line ",
            "<path ",
        ]
        .iter()
        .any(|name| line.starts_with(name));
        if shape {
            let filled = attribute(line, "fill").is_some_and(|fill| fill != "none");
            let lined = attribute(line, "stroke").is_some_and(|stroke| stroke != "none");
            let name = match (filled, lined) {
                (true, false) => " fill-opacity=\"",
                (false, true) => " stroke-opacity=\"",
                _ => " opacity=\"",
            };
            prepared += &line.replacen(" opacity=\"", name, 1);
            continue;
        }
        let text = line.starts_with("<text ").then(|| {
            let size: f64 = attribute(line, "font-size")?.parse().ok()?;
            let family = attribute(line, "font-family")?;
            let bold = line.contains(" font-weight=\"bold\"");
            let upright = !line.contains(" font-style=\"");
            let named = || heights.iter().filter(|face| face.0 == family);
            let height = named()
                .find(|face| (face.1, face.2) == (bold, upright))
                .or_else(|| named().next())?
                .3;
            // A bitmap's text hangs from half the font's size above its
            // baseline, and is taken to be as tall as the SVG's size.
            let anchor = attribute(line, "dy")?;
            let below = match anchor {
                "0.76em" => 0.0,
                "0.5ex" => 0.5,
                "-0.5ex" => 1.0,
                _ => return None,
            };
            let baseline = (SIZE_OF_SVG / 2.0 - below) * size;
            let written = attribute(line, "font-size")?;
            Some(
                line.replacen(
                    &format!(" dy=\"{anchor}\""),
                    &format!(" dy=\"{baseline}\""),
                    1,
                )
                .replacen(
                    &format!(" font-size=\"{written}\""),
                    &format!(" font-size=\"{}\"", size * SIZE_OF_SVG / height),
                    1,
                ),
            )
        });
        prepared += text.flatten().as_deref().unwrap_or(line);
    }
    prepared
}

/// The faces the plots are drawn with, by the names the SVG gives them.
/// Only these: another computer's fonts would change the text's width.
fn fonts() -> fontdb::Database {
    let mut database = fontdb::Database::new();
    for (family, style, bytes) in plot_fonts::registered() {
        let ids = database.load_font_source(fontdb::Source::Binary(Arc::new(bytes)));
        // A collection's chosen face comes first.
        let face = ids.first().and_then(|&id| database.face(id)).cloned();
        for id in ids {
            database.remove_face(id);
        }
        let Some(mut face) = face else {
            continue;
        };
        // As it was registered, whatever the file calls itself.
        face.families = vec![(family.to_owned(), fontdb::Language::English_UnitedStates)];
        (face.weight, face.style) = match style {
            FontStyle::Bold => (fontdb::Weight::BOLD, fontdb::Style::Normal),
            FontStyle::Italic => (fontdb::Weight::NORMAL, fontdb::Style::Italic),
            // Bold italic, which the SVG writes as oblique.
            FontStyle::Oblique => (fontdb::Weight::NORMAL, fontdb::Style::Oblique),
            FontStyle::Normal => (fontdb::Weight::NORMAL, fontdb::Style::Normal),
        };
        face.stretch = fontdb::Stretch::Normal;
        database.push_face_info(face);
    }
    database
}

pub(super) fn from_svg(svg: &str) -> Result<Vec<u8>> {
    let options = usvg::Options {
        fontdb: Arc::new(fonts()),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(&prepared(svg), &options).map_err(|error| {
        anyhow!(
            "This plot could not be written as a PDF ({error}). One of very many points or \
             cells may be too large for it: export a PNG instead."
        )
    })?;
    let page = svg2pdf::PageOptions {
        dpi: PlotVisual::REFERENCE_DPI as f32,
    };
    svg2pdf::to_pdf(&tree, svg2pdf::ConversionOptions::default(), page)
        .map_err(|error| anyhow!("This plot could not be written as a PDF: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot_view::PlotFont;
    use plotters::prelude::*;

    /// Text in every face, a see-through marker and a line, 90 mm wide.
    #[test]
    fn a_pdf_has_the_canvas_size_and_holds_its_fonts() -> Result<()> {
        let mut svg = String::new();
        {
            let area = SVGBackend::with_string(&mut svg, (340, 255)).into_drawing_area();
            for (row, (font, bold, italic)) in [
                (PlotFont::DejaVuSans, false, false),
                (PlotFont::DejaVuSans, true, false),
                (PlotFont::DejaVuSans, false, true),
                (PlotFont::DejaVuSans, true, true),
                (PlotFont::Ubuntu, false, false),
                (PlotFont::Hack, false, false),
            ]
            .into_iter()
            .enumerate()
            {
                let (family, style) = plot_fonts::render_face(font, bold, italic)?;
                let style = (family, 20, style).into_font();
                area.draw(&Text::new(
                    "PM2.5 (µg/m³)",
                    (20, 20 + 30 * row as i32),
                    style,
                ))?;
            }
            area.draw(&Circle::new((300, 200), 5, RED.mix(0.5).filled()))?;
            area.draw(&PathElement::new([(0, 0), (300, 200)], BLUE.mix(0.5)))?;
        }
        let written = prepared(&svg);
        assert!(written.contains(" fill-opacity=\"0.5\"") && written.contains("stroke-opacity"));
        // As large as Plotters' bitmap text: 20 pixels from ascent to descent.
        assert!(written.contains("font-size=\"17.18"), "{written}");
        let pdf = from_svg(&svg)?;
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-"));
        // 340 pixels are 255 points.
        assert!(text.contains("/MediaBox [0 0 255 191.25]"));
        for face in [
            "+DejaVuSans",
            "+DejaVuSans-Bold",
            "+DejaVuSans-Oblique",
            "+DejaVuSans-BoldOblique",
            "+Ubuntu-Light",
            "+Hack-Regular",
        ] {
            assert!(text.contains(face), "no {face}");
        }
        assert_eq!(text.matches("/ToUnicode").count(), 6);
        assert!(from_svg("<svg").is_err());
        Ok(())
    }
}
