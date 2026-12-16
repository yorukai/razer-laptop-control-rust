//! Hand-drawn line icons, rendered as stroked vector paths so they scale and take any colour.

use std::f64::consts::{PI, TAU};

use ferroui_base::layout::{HorizontalAlignment, VerticalAlignment};
use ferroui_base::media::{Geometry, PenLineCap, PenLineJoin, Stretch};
use ferroui_view::prelude::*;

fn pt(cx: f64, cy: f64, r: f64, angle: f64) -> (f64, f64) {
    (cx + r * angle.cos(), cy + r * angle.sin())
}

fn circle(cx: f64, cy: f64, r: f64) -> String {
    format!(
        "M{:.2} {:.2} A{r} {r} 0 1 1 {:.2} {:.2} A{r} {r} 0 1 1 {:.2} {:.2} Z",
        cx - r,
        cy,
        cx + r,
        cy,
        cx - r,
        cy
    )
}

fn ring() -> String {
    circle(12.0, 12.0, 10.8)
}

fn tick(angle: f64, from: f64, to: f64) -> String {
    let (x1, y1) = pt(12.0, 12.0, from, angle);
    let (x2, y2) = pt(12.0, 12.0, to, angle);
    format!("M{x1:.2} {y1:.2} L{x2:.2} {y2:.2} ")
}

/// Speedometer: ring, scale ticks and a needle.
pub fn gauge() -> String {
    let mut d = ring();
    for deg in [-90.0_f64, -55.0, -125.0, -20.0, -160.0, 20.0, 160.0] {
        d.push_str(&tick(deg.to_radians(), 7.6, 9.0));
    }
    d.push_str(" M12 6.2 L13.1 13 A1.5 1.5 0 0 1 10.9 13 Z");
    d
}

/// Ring with a solid turbine inside. The "F:" prefix makes `icon` fill it.
pub fn silent() -> String {
    let (cx, cy) = (12.0, 12.0);
    let reverse = |r: f64| {
        format!(
            "M{:.2} {cy} A{r} {r} 0 1 0 {:.2} {cy} A{r} {r} 0 1 0 {:.2} {cy} Z ",
            cx - r,
            cx + r,
            cx - r
        )
    };
    format!(
        "F:{} {} {}",
        circle(cx, cy, 10.6),
        reverse(9.6),
        wedges(cx, cy, 5.5)
    )
}

/// Ring with a speed arc that thickens towards the needle.
pub fn turbo() -> String {
    let (cx, cy) = (12.0, 12.3);
    let reverse = |r: f64| {
        format!(
            "M{:.2} 12 A{r} {r} 0 1 0 {:.2} 12 A{r} {r} 0 1 0 {:.2} 12 Z ",
            12.0 - r,
            12.0 + r,
            12.0 - r
        )
    };
    let steps = 28;
    let (start, end) = (165.0_f64.to_radians(), 385.0_f64.to_radians());
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let a = start + (end - start) * t;
        outer.push(pt(cx, cy, 7.9, a));
        inner.push(pt(cx, cy, 7.9 - (0.5 + 2.4 * t * t), a));
    }
    let mut d = format!(
        "F:{} {} M{:.2} {:.2} ",
        circle(12.0, 12.0, 10.6),
        reverse(10.0),
        outer[0].0,
        outer[0].1
    );
    for p in outer.iter().skip(1).chain(inner.iter().rev()) {
        d.push_str(&format!("L{:.2} {:.2} ", p.0, p.1));
    }
    d.push_str("Z M11 12.6 L12.6 14.2 L17.8 16.4 Z");
    d
}

/// Ring with a cog inside.
pub fn custom() -> String {
    let teeth = 8;
    let step = TAU / teeth as f64;
    let mut d = format!("{} ", ring());
    for k in 0..teeth {
        let a = step * k as f64;
        for (i, (r, off)) in [(4.1, -0.3), (5.6, -0.2), (5.6, 0.2), (4.1, 0.3)]
            .into_iter()
            .enumerate()
        {
            let (x, y) = pt(12.0, 12.0, r, a + off);
            d.push_str(&format!(
                "{}{x:.2} {y:.2} ",
                if k == 0 && i == 0 { "M" } else { "L" }
            ));
        }
    }
    d.push_str("Z ");
    d.push_str(&circle(12.0, 12.0, 2.0));
    d
}

pub fn gear() -> String {
    let teeth = 8;
    let mut d = String::new();
    for k in 0..teeth * 2 {
        let a0 = TAU * k as f64 / (teeth * 2) as f64;
        let r = if k % 2 == 0 { 9.5 } else { 7.2 };
        let (x, y) = pt(12.0, 12.0, r, a0);
        d.push_str(&format!("{}{x:.2} {y:.2} ", if k == 0 { "M" } else { "L" }));
    }
    d.push('Z');
    format!("{d} {}", circle(12.0, 12.0, 3.2))
}

/// HyperBoost: converging arrows around a dot, with a plus.
pub fn snowflake() -> String {
    [
        "M25 25 V27",
        "M9 12 L21 19 V6",
        "M27 13 H39 M33 7 V19",
        "M5 19 L18 26 L5 33",
        "M45 19 L32 26 L45 33",
        "M9 39 L21 33 V46",
        "M41 39 L29 33 V46",
    ]
    .join(" ")
}

fn wedges(cx: f64, cy: f64, outer: f64) -> String {
    let inner = outer * 0.33;
    let count = 9;
    let pitch = TAU / count as f64;
    (0..count)
        .map(|k| {
            let a = pitch * k as f64 - PI / 2.0;
            let (x1, y1) = pt(cx, cy, inner, a);
            let (x2, y2) = pt(cx, cy, outer, a + pitch * 0.12);
            let (x3, y3) = pt(cx, cy, outer, a + pitch * 0.66);
            let (x4, y4) = pt(cx, cy, inner, a + pitch * 0.5);
            format!("M{x1:.2} {y1:.2} L{x2:.2} {y2:.2} A{outer} {outer} 0 0 1 {x3:.2} {y3:.2} L{x4:.2} {y4:.2} Z ")
        })
        .collect()
}

/// Solid turbine used by the fan speed legend.
pub fn fan() -> String {
    format!("{} {}", wedges(12.0, 12.0, 10.0), circle(12.0, 12.0, 1.0))
}

/// Solid turbine with wavy sound lines on the right-hand side.
pub fn fan_waves() -> String {
    let wave = |y: f64| format!("M22.5 {y} Q24.5 {} 26.5 {y} T30.5 {y} ", y - 2.0);
    format!(
        "{} {} {} {}",
        wedges(10.0, 12.0, 9.0),
        wave(7.0),
        wave(12.0),
        wave(17.0)
    )
}

pub fn laptop() -> String {
    "M5 5 H19 V15 H5 Z M2 19 H22".to_string()
}

pub fn chevron_up() -> String {
    "M4 15 L12 7 L20 15".to_string()
}

pub fn plug() -> String {
    "M9 3 V8 M15 3 V8 M6 8 H18 V12 A6 6 0 0 1 6 12 Z M12 18 V21".to_string()
}

/// Two chain links.
pub fn link() -> String {
    "M10 14 A4 4 0 0 0 15.7 14 L19 10.7 A4 4 0 0 0 13.3 5 L12 6.3 M14 10 A4 4 0 0 0 8.3 10 L5 13.3 A4 4 0 0 0 10.7 19 L12 17.7".to_string()
}

pub fn copy() -> String {
    concat!(
        "M0 6.75C0 5.784.784 5 1.75 5h1.5a.75.75 0 0 1 0 1.5h-1.5a.25.25 0 0 0-.25.25v7.5c0 .138.112.25.25.25h7.5a.25.25 0 0 0 .25-.25v-1.5a.75.75 0 0 1 1.5 0v1.5A1.75 1.75 0 0 1 9.25 16h-7.5A1.75 1.75 0 0 1 0 14.25Z ",
        "M5 1.75C5 .784 5.784 0 6.75 0h7.5C15.216 0 16 .784 16 1.75v7.5A1.75 1.75 0 0 1 14.25 11h-7.5A1.75 1.75 0 0 1 5 9.25Zm1.75-.25a.25.25 0 0 0-.25.25v7.5c0 .138.112.25.25.25h7.5a.25.25 0 0 0 .25-.25v-7.5a.25.25 0 0 0-.25-.25Z",
    )
    .to_string()
}

pub fn icon(path: &str, color: &str, size: f64) -> Element {
    if let Some(solid) = path.strip_prefix("F:") {
        return solid_icon(solid, color, size);
    }
    rsx! {
        Path { data: Geometry::parse(path).ok(), stroke: color, stroke_thickness: 1.6, stroke_line_cap: PenLineCap::Round,
            stroke_join: PenLineJoin::Round, stretch: Stretch::Uniform, width: size, height: size,
            horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
    }
}

/// Like `icon`, but the shapes are filled as well as stroked (for solid glyphs).
pub fn solid_icon(path: &str, color: &str, size: f64) -> Element {
    rsx! {
        Path { data: Geometry::parse(path).ok(), fill: color, stroke: color, stroke_thickness: 0.8, stroke_line_cap: PenLineCap::Round,
            stroke_join: PenLineJoin::Round, stretch: Stretch::Uniform, width: size, height: size,
            horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
    }
}

/// Solid icon with an explicit width and height, for glyphs that are not square.
pub fn solid_icon_sized(path: &str, color: &str, width: f64, height: f64) -> Element {
    rsx! {
        Path { data: Geometry::parse(path).ok(), fill: color, stroke: color, stroke_thickness: 0.8, stroke_line_cap: PenLineCap::Round,
            stroke_join: PenLineJoin::Round, stretch: Stretch::Uniform, width: width, height: height,
            horizontal_alignment: HorizontalAlignment::Center, vertical_alignment: VerticalAlignment::Center }
    }
}
