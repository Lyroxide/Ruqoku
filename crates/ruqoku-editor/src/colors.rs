use gpui_kit::Hsla;

/// The WCAG 2.1 contrast ratio of two opaque colours, from 1 to 21.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let luminance = |c: Hsla| {
        let c = c.to_rgb();
        let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    };
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// On dark paper, use the lightest solid shade of the accent that still
/// gives the ink 4.5:1, with a little room for rounding to 8-bit colour.
pub fn dark_selection(accent: Hsla, ink: Hsla) -> Hsla {
    let mut fill = Hsla { a: 1.0, l: 0.0, ..accent };
    let mut upper = 1.0;
    for _ in 0..10 {
        let mid = Hsla { l: (fill.l + upper) * 0.5, ..fill };
        if contrast(mid, ink) >= 4.55 {
            fill = mid;
        } else {
            upper = mid.l;
        }
    }
    fill
}
