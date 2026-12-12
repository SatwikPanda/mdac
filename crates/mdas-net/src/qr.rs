use qrcode::render::{svg, unicode};
use qrcode::QrCode;

use crate::interfaces::NetError;

pub fn render_pairing_qr_svg(url: &str) -> Result<String, NetError> {
    let code = QrCode::new(url.as_bytes()).map_err(|e| NetError::Qr(e.to_string()))?;
    let svg_str = code
        .render::<svg::Color>()
        .min_dimensions(240, 240)
        .dark_color(svg::Color("#0b0e14"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Ok(svg_str)
}

pub fn render_pairing_qr_unicode(url: &str) -> Result<String, NetError> {
    let code = QrCode::new(url.as_bytes()).map_err(|e| NetError::Qr(e.to_string()))?;
    let text = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .build();
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_offline_svg_and_unicode_qr() {
        let url = "http://192.168.1.50:8765/#s=abc&t=xyz";
        let svg = render_pairing_qr_svg(url).expect("svg");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));

        let uni = render_pairing_qr_unicode(url).expect("unicode");
        assert!(!uni.is_empty());
    }
}
