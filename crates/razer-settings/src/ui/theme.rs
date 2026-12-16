//! Colors of the Razer Synapse look: near-black cards on a dark grey page with a green accent.

use std::rc::Rc;

use ferroui_base::layout::Layoutable;
use ferroui_base::media::Color;
use ferroui_base::styling::ThemeVariant;
use ferroui_base::styling::{IStyle, Styles};
use ferroui_base::CornerRadius;
use ferroui_base::Ref;
use ferroui_controls::primitives::TemplatedControl;
use ferroui_themes_fluent::{ColorPaletteResources, FluentTheme};
use ferroui_view::style;

pub const BACKGROUND: &str = "#222222";
pub const TOP_BAR: &str = "#000000";
pub const NAV_BAR: &str = "#1A1A1A";
pub const CARD: &str = "#111111";
pub const CARD_SELECTED: &str = "#2B2B2B";
pub const FIELD: &str = "#2A2A2A";
pub const BORDER: &str = "#4A4A4A";
pub const DIVIDER: &str = "#333333";
pub const TEXT: &str = "#EDEDED";
pub const TEXT_DIM: &str = "#8F8F8F";
pub const WARNING: &str = "#E8A33C";
pub const ERROR: &str = "#E5484D";
/// Passed checks stay green whatever primary color the user picked.
pub const SUCCESS: &str = "#44D62C";
pub const TRANSPARENT: &str = "#00000000";

pub const DEFAULT_ACCENT: [u8; 3] = [0x44, 0xD6, 0x2C];

thread_local! {
    static ACCENT: std::cell::Cell<(&'static str, &'static str)> = const { std::cell::Cell::new(("#44D62C", "#2E8F1E")) };
    static PALETTE: std::cell::RefCell<Option<ferroui_base::Ref<ColorPaletteResources>>> = const { std::cell::RefCell::new(None) };
    static HOVER: std::cell::RefCell<Option<Ref<Styles>>> = const { std::cell::RefCell::new(None) };
}

/// The primary color of the app.
pub fn accent() -> &'static str {
    ACCENT.with(|a| a.get().0)
}

/// A darker shade of the primary color, for outlines and tracks.
pub fn accent_dark() -> &'static str {
    ACCENT.with(|a| a.get().1)
}

/// Changes the primary color; the strings are leaked, which is fine for a handful of user picks.
pub fn set_accent(rgb: [u8; 3]) {
    let main: &'static str = Box::leak(hex(rgb).into_boxed_str());
    let dark: &'static str = Box::leak(blend(rgb, [0, 0, 0], 0.33).into_boxed_str());
    ACCENT.with(|a| a.set((main, dark)));
    PALETTE.with(|p| {
        if let Some(palette) = p.borrow().as_ref() {
            palette.set_accent(color(main));
        }
    });
    HOVER.with(|h| {
        if let Some(styles) = h.borrow().as_ref() {
            fill_hover_styles(styles);
        }
    });
}

/// Border of a hovered input field, check box or segmented control; the Border sets the `hoverable` class.
fn fill_hover_styles(styles: &Ref<Styles>) {
    const RING: &str = "#A8A8A8";
    const TRACK: &str = "#6A6A6A";
    let accent = accent();
    styles.clear();
    styles.add(
        style("Border.hoverable")
            .set(ferroui_controls::Border::border_brush_property(), BORDER)
            .nested(
                style("^:pointerover")
                    .set(ferroui_controls::Border::border_brush_property(), accent),
            )
            .build(),
    );
    styles.add(
        style("ComboBox:pointerover /template/ Border#Background")
            .set(ferroui_controls::Border::border_brush_property(), accent)
            .build(),
    );
    styles.add(
        style("TextBox:pointerover /template/ Border#PART_BorderElement")
            .set(ferroui_controls::Border::border_brush_property(), accent)
            .build(),
    );
    styles.add(
        style("Slider /template/ RepeatButton /template/ Border#TrackBackground")
            .set(Layoutable::height_property(), 6.0)
            .set(
                ferroui_controls::Border::corner_radius_property(),
                CornerRadius::uniform(3.0),
            )
            .build(),
    );
    // Fluent recolours the track and thumb on hover; keep them fixed and only ring the thumb.
    for state in ["", ":pointerover", ":pressed"] {
        styles.add(
            style(&format!(
                "Slider{state} /template/ RepeatButton#PART_IncreaseButton"
            ))
            .set(TemplatedControl::background_property(), TRACK)
            .build(),
        );
        styles.add(
            style(&format!(
                "Slider{state} /template/ RepeatButton#PART_DecreaseButton"
            ))
            .set(TemplatedControl::background_property(), accent)
            .build(),
        );
        styles.add(
            style(&format!("Slider{state} /template/ Thumb"))
                .set(TemplatedControl::background_property(), accent)
                .build(),
        );
    }
    for state in [":pointerover", ":pressed"] {
        styles.add(
            style(&format!("Slider /template/ Thumb{state}"))
                .set(TemplatedControl::border_brush_property(), RING)
                .set(TemplatedControl::border_thickness_property(), 3.0)
                .build(),
        );
    }
}

/// Styles for the hover look of inputs, kept up to date when the primary color changes.
pub fn hover_styles() -> Rc<dyn IStyle> {
    let styles = Styles::new();
    fill_hover_styles(&styles);
    HOVER.with(|h| *h.borrow_mut() = Some(styles.clone()));
    ferroui_base::styling::styles_as_style(&styles)
}

fn color(hex: &str) -> Color {
    Color::parse(hex).expect("theme colors are valid hex literals")
}

/// The Fluent theme with a dark palette in the green of the accent.
pub fn app_theme() -> Rc<dyn IStyle> {
    let theme = FluentTheme::new();
    let palette = ColorPaletteResources::new();
    palette.set_accent(color(accent()));
    palette.set_region_color(color(BACKGROUND));
    PALETTE.with(|p| *p.borrow_mut() = Some(palette.clone()));
    theme.palettes().add(ThemeVariant::dark(), palette);
    theme.as_style()
}

pub fn hex(color: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let text = text.trim().trim_start_matches('#');
    if text.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(text, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

/// Linear interpolation between two colors, as `#RRGGBB`.
pub fn blend(from: [u8; 3], to: [u8; 3], t: f64) -> String {
    let channel = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    hex([
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
    ])
}

/// A linear gradient brush from `(offset, color)` stops, horizontal or vertical.
pub fn gradient(
    stops: &[(f64, &str)],
    vertical: bool,
) -> Option<std::rc::Rc<dyn ferroui_base::media::IBrush>> {
    use ferroui_base::media::immutable::{ImmutableGradientStop, ImmutableLinearGradientBrush};
    use ferroui_base::media::{Color, GradientSpreadMethod};
    use ferroui_base::{RelativePoint, RelativeUnit};
    let stops: Vec<ImmutableGradientStop> = stops
        .iter()
        .map(|(offset, color)| {
            ImmutableGradientStop::new(*offset, Color::parse(color).unwrap_or_default())
        })
        .collect();
    let (start, end) = if vertical {
        ((0.0, 0.0), (0.0, 1.0))
    } else {
        ((0.0, 0.0), (1.0, 0.0))
    };
    let brush = ImmutableLinearGradientBrush::new(
        &stops,
        1.0,
        None,
        None,
        GradientSpreadMethod::Pad,
        Some(RelativePoint::new(start.0, start.1, RelativeUnit::Relative)),
        Some(RelativePoint::new(end.0, end.1, RelativeUnit::Relative)),
        None,
    );
    Some(std::rc::Rc::new(brush))
}

pub fn hand() -> std::rc::Rc<ferroui_base::input::Cursor> {
    ferroui_base::input::Cursor::new(ferroui_base::input::StandardCursorType::Hand)
}
