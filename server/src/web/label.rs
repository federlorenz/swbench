use super::{devices::find, App, Page};
use crate::store::Device;
use askama::Template;
use axum::extract::{Path, Query, State};
use qrcode::{Color, EcLevel, QrCode};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Wanted {
    print: Option<String>,
}

#[derive(Template)]
#[template(path = "label.html")]
struct LabelPage {
    device: Device,
    qr: Qr,
    print: bool,
}

pub async fn page(
    State(app): State<App>,
    Path(code): Path<String>,
    Query(wanted): Query<Wanted>,
) -> Page {
    let device = find(&app.store, &code).await?;
    let qr = Qr::of(device.code.as_str())?;
    super::page(&LabelPage {
        device,
        qr,
        print: wanted.print.is_some(),
    })
}

/// A QR code as the outline of its dark squares, for an SVG.
struct Qr {
    /// The squares along one side, with the white border that readers need.
    side: usize,
    path: String,
}

impl Qr {
    /// The white border that the QR standard asks for, in squares.
    const BORDER: usize = 4;

    fn of(text: &str) -> anyhow::Result<Self> {
        // Level Q still reads with a quarter of the code dirty or scratched.
        let code = QrCode::with_error_correction_level(text, EcLevel::Q)
            .map_err(|error| anyhow::anyhow!("could not draw the QR code: {error}"))?;
        let width = code.width();
        let mut path = String::new();
        for (row, colors) in code.to_colors().chunks(width).enumerate() {
            let mut at = 0;
            while at < width {
                let run = colors[at..]
                    .iter()
                    .take_while(|c| **c == Color::Dark)
                    .count();
                if run > 0 {
                    let (x, y) = (at + Self::BORDER, row + Self::BORDER);
                    path += &format!("M{x} {y}h{run}v1h-{run}z");
                }
                at += run.max(1);
            }
        }
        Ok(Self {
            side: width + 2 * Self::BORDER,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_id_fits_the_smallest_code() {
        let qr = Qr::of("WB-7K3M-Q2XA").unwrap();
        assert_eq!(qr.side, 21 + 8);
        // The corner squares start at the border.
        assert!(qr.path.starts_with("M4 4h7v1h-7z"));
    }
}
