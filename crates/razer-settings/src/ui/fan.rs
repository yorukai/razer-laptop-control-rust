//! The cooling pad fan card: fixed speed presets and the smart fan curve chart.

use ferroui_base::layout::{HorizontalAlignment, Orientation, VerticalAlignment};
use ferroui_base::media::Points;
use ferroui_base::Point;
use ferroui_view::prelude::*;

use super::theme::*;
use super::widgets::*;
use super::Ctx;
use crate::profiles::{CurvePreset, FanPreset, Sensor, CURVE_TEMPS, FAN_MAX_RPM, FAN_MIN_RPM};

const CHART_W: f64 = 458.0;
const CHART_H: f64 = 290.0;
const PLOT_L: f64 = 52.0;
const PLOT_T: f64 = 12.0;
const PLOT_W: f64 = 396.0;
const PLOT_H: f64 = 236.0;
const RPM_SPAN: f64 = (FAN_MAX_RPM - FAN_MIN_RPM) as f64;
const DOT: f64 = 14.0;

#[derive(Clone, Copy)]
pub struct CurveDrag {
    index: usize,
    start_y: f64,
    start_rpm: f64,
    curve: [u16; 7],
}

fn apply_pad(p: &crate::profiles::Profile) -> bool {
    p.cooling_pad.apply_fan()
}

fn temp_x(temp: f64) -> f64 {
    let (first, last) = (f64::from(CURVE_TEMPS[0]), f64::from(CURVE_TEMPS[6]));
    PLOT_L + (temp.clamp(first, last) - first) / (last - first) * PLOT_W
}

fn rpm_y(rpm: f64) -> f64 {
    PLOT_T + (1.0 - (rpm - f64::from(FAN_MIN_RPM)) / RPM_SPAN) * PLOT_H
}

fn show_speed(rpm: f64, percent: bool) -> String {
    if percent {
        format!(
            "{}%",
            ((rpm - f64::from(FAN_MIN_RPM)) / RPM_SPAN * 100.0).round() as i32
        )
    } else {
        format!("{} RPM", rpm.round() as i32)
    }
}

fn show_temp(celsius: f64, fahrenheit: bool) -> i32 {
    (if fahrenheit {
        celsius * 1.8 + 32.0
    } else {
        celsius
    })
    .round() as i32
}

fn line(x: f64, y: f64, w: f64, h: f64, color: &str) -> Element {
    rsx! { Border { Canvas.left: x, Canvas.top: y, width: w, height: h, background: color } }
}

fn label(text: String, x: f64, y: f64) -> Element {
    rsx! { TextBlock { Canvas.left: x, Canvas.top: y, text: text, foreground: TEXT, font_size: 12.0 } }
}

fn curve_chart(
    ctx: &Ctx,
    curve: [u16; 7],
    drag: Signal<Option<CurveDrag>>,
    hover: Signal<Option<usize>>,
    enabled: bool,
) -> Element {
    let app = ctx.settings.get();
    let (fahrenheit, percent) = (app.fahrenheit, app.fan_percent);
    let shown = drag.get().map_or(curve, |d| d.curve);
    let mut parts: Vec<Element> = Vec::new();

    for i in 0..5 {
        let rpm = f64::from(FAN_MIN_RPM) + RPM_SPAN * f64::from(i) / 4.0;
        parts.push(line(PLOT_L, rpm_y(rpm), PLOT_W, 1.0, DIVIDER));
        let axis = if percent {
            format!(
                "{}%",
                ((rpm - f64::from(FAN_MIN_RPM)) / RPM_SPAN * 100.0).round() as i32
            )
        } else {
            format!("{}", rpm.round() as i32)
        };
        parts.push(label(axis, 4.0, rpm_y(rpm) - 8.0));
    }
    for i in 0..13 {
        let temp = 40.0 + 5.0 * f64::from(i);
        parts.push(line(temp_x(temp), PLOT_T, 1.0, PLOT_H, DIVIDER));
        parts.push(label(
            format!("{}°", show_temp(temp, fahrenheit)),
            temp_x(temp) - 12.0,
            PLOT_T + PLOT_H + 6.0,
        ));
    }
    if let Some(live) = ctx.temp.get() {
        parts.push(line(temp_x(live), PLOT_T, 1.0, PLOT_H, TEXT_DIM));
        parts.push(label(
            format!("{}°", show_temp(live, fahrenheit)),
            temp_x(live) - 12.0,
            0.0,
        ));
    }

    let points = Points::from_items(shown.iter().enumerate().map(|(i, rpm)| Point {
        x: temp_x(f64::from(CURVE_TEMPS[i])),
        y: rpm_y(f64::from(*rpm)),
    }));
    parts.push(rsx! { Polyline { points: Some(points), stroke: accent(), stroke_thickness: 2.0 } });

    for (i, rpm) in shown.iter().enumerate() {
        let (x, y, rpm) = (
            temp_x(f64::from(CURVE_TEMPS[i])),
            rpm_y(f64::from(*rpm)),
            f64::from(*rpm),
        );
        parts.push(rsx! {
            Ellipse { key: i, Canvas.left: x - DOT / 2.0, Canvas.top: y - DOT / 2.0, width: DOT, height: DOT, fill: accent(),
                cursor: if enabled { Some(hand()) } else { None },
                on_pointer_entered: move |_| hover.set(Some(i)),
                on_pointer_moved: move |_| hover.set_if_changed(Some(i)),
                on_pointer_exited: move |_| hover.set(None),
                on_pointer_pressed: move |e| {
                    if enabled {
                        drag.set(Some(CurveDrag { index: i, start_y: e.get_position(None).y, start_rpm: rpm, curve: shown }));
                    }
                }
            }
        });
    }

    let tip_index = drag.get().map(|d| d.index).or(hover.get());
    if let Some(i) = tip_index {
        let (x, y) = (
            temp_x(f64::from(CURVE_TEMPS[i])),
            rpm_y(f64::from(shown[i])),
        );
        let text = format!(
            "{}  ·  {}°",
            show_speed(f64::from(shown[i]), percent),
            show_temp(f64::from(CURVE_TEMPS[i]), fahrenheit)
        );
        let left = (x - 52.0).clamp(0.0, CHART_W - 120.0);
        let top = if y < 40.0 { y + 12.0 } else { y - 36.0 };
        parts.push(rsx! {
            Border { Canvas.left: left, Canvas.top: top, background: "#1A1A1A", border_brush: accent(), border_thickness: 1.0, padding: (8.0, 4.0), is_hit_test_visible: false,
                TextBlock { text: text, foreground: TEXT, font_size: 12.0 }
            }
        });
    }

    let commit_ctx = ctx.clone();
    let commit = std::rc::Rc::new(move |curve: [u16; 7]| {
        commit_ctx.edit(
            |p| {
                let pad = &mut p.cooling_pad;
                let slot = pad.curve_preset.index();
                pad.curves[slot] = curve;
            },
            apply_pad,
        );
    });
    let commit_release = commit.clone();

    rsx! {
        Canvas { width: CHART_W, height: CHART_H, background: "#000000", horizontal_alignment: HorizontalAlignment::Left,
            on_pointer_moved: move |e| {
                let Some(d) = drag.get_untracked() else { return };
                if !e.properties().is_left_button_pressed {
                    drag.set(None);
                    commit(d.curve);
                    return;
                }
                let dy = e.get_position(None).y - d.start_y;
                let raw = d.start_rpm - dy / PLOT_H * RPM_SPAN;
                let mut rpm = ((raw / 50.0).round() * 50.0).clamp(f64::from(FAN_MIN_RPM), f64::from(FAN_MAX_RPM)) as u16;
                if d.index > 0 {
                    rpm = rpm.max(d.curve[d.index - 1]);
                }
                if d.index < 6 {
                    rpm = rpm.min(d.curve[d.index + 1]);
                }
                let mut curve = d.curve;
                curve[d.index] = rpm;
                drag.set(Some(CurveDrag { curve, ..d }));
            },
            on_pointer_released: move |_| {
                if let Some(d) = drag.get_untracked() {
                    drag.set(None);
                    commit_release(d.curve);
                }
            },
            {parts}
        }
    }
}

/// A vertical RPM / % switch beside the chart.
fn unit_pill(percent: bool, on_change: impl Fn(bool) + 'static) -> Element {
    let on_change = std::rc::Rc::new(on_change);
    let option = |label: &'static str, is_percent: bool| {
        let on_change = on_change.clone();
        let on = percent == is_percent;
        rsx! {
            Border { background: if on { accent() } else { TRANSPARENT }, corner_radius: 14.0, padding: (10.0, 5.0), cursor: hand(), on_tapped: move |_| on_change(is_percent),
                TextBlock { text: label, font_size: 14.0, foreground: if on { "#000000" } else { TEXT }, horizontal_alignment: HorizontalAlignment::Center }
            }
        }
    };
    rsx! {
        Border { border_brush: BORDER, border_thickness: 1.0, corner_radius: 18.0, padding: 3.0,
            StackPanel { spacing: 4.0,
                {option("RPM", false)}
                {option("%", true)}
            }
        }
    }
}

#[component(rerender)]
pub fn PadFanCard() -> Element {
    let ctx = use_context::<Ctx>().expect("context");
    let slide = use_signal(|| None::<Slide>);
    let curve_drag = use_signal(|| None::<CurveDrag>);
    let hover = use_signal(|| None::<usize>);

    let power = ctx.store.get().active_profile().cooling_pad.clone();
    let active = power.fan_enabled;
    let settings = ctx.settings.get();

    let toggle_ctx = ctx.clone();
    let mode_ctx = ctx.clone();
    let preset_ctx = ctx.clone();
    let reset_ctx = ctx.clone();
    let unit_ctx = ctx.clone();
    let shortcuts_enabled = ctx.shortcuts_enabled();
    let percent_ctx = ctx.clone();
    let slide_ctx = ctx.clone();
    let curve_preset_ctx = ctx.clone();
    let sensor_ctx = ctx.clone();
    let ramp_ctx = ctx.clone();

    let reset_curve = power.fan_curve;
    let reset = move || {
        reset_ctx.edit(
            |p| {
                let power = &mut p.cooling_pad;
                if reset_curve {
                    power.curves[power.curve_preset.index()] = power.curve_preset.default_curve();
                } else {
                    power.fan_rpm = power.fan_preset.default_rpm();
                    power.fan_rpms[power.fan_preset.index()] = power.fan_rpm;
                }
            },
            apply_pad,
        );
    };
    let reset_button = rsx! {
        Border { padding: (10.0, 4.0), background: TRANSPARENT, cursor: hand(), on_tapped: move |_| reset(), TextBlock { text: "↺", font_size: 22.0, foreground: TEXT } }
    };

    let body = if power.fan_curve {
        let selected = power.curve_preset.index();
        rsx! {
            StackPanel { spacing: 18.0,
                Grid { column_definitions: "Auto,Auto,*",
                    StackPanel { orientation: Orientation::Horizontal, spacing: 14.0, vertical_alignment: VerticalAlignment::Center,
                        TextBlock { text: "MODE", foreground: TEXT, font_size: 15.0, vertical_alignment: VerticalAlignment::Center }
                        {segmented(&CurvePreset::ALL.map(|c| c.label()), selected, move |i| {
                            curve_preset_ctx.edit(|p| p.cooling_pad.curve_preset = CurvePreset::ALL[i], apply_pad);
                        })}
                    }
                    Border { Grid.column: 1, {reset_button} }
                }
                Grid { column_definitions: "Auto,*", column_spacing: 14.0,
                    {curve_chart(&ctx, *power.curve(), curve_drag, hover, active)}
                    Border { Grid.column: 1, vertical_alignment: VerticalAlignment::Top,
                        {unit_pill(settings.fan_percent, move |percent| {
                            percent_ctx.settings.update(|s| { s.fan_percent = percent; let _ = s.save(); });
                        })}
                    }
                }
                StackPanel { orientation: Orientation::Horizontal, spacing: 14.0,
                    TextBlock { text: "Temperature", foreground: TEXT, font_size: 15.0, vertical_alignment: VerticalAlignment::Center }
                    {segmented(&["CPU", "GPU"], usize::from(power.curve_sensor == Sensor::Gpu), move |i| {
                        sensor_ctx.edit(|p| p.cooling_pad.curve_sensor = if i == 1 { Sensor::Gpu } else { Sensor::Cpu }, apply_pad);
                    })}
                }
                {checkbox("Fan speed ramping", Some("Gradually adjusts fan speed."), power.ramp_enabled, move |on| {
                    ramp_ctx.edit(|p| p.cooling_pad.ramp_enabled = on, apply_pad);
                })}
            }
        }
    } else {
        let (lo, hi) = power.fan_preset.range();
        let selected = FanPreset::ALL
            .iter()
            .position(|p| *p == power.fan_preset)
            .unwrap_or(1);
        rsx! {
            StackPanel { spacing: 18.0,
                Grid { column_definitions: "Auto,Auto,*",
                    StackPanel { orientation: Orientation::Horizontal, spacing: 14.0, vertical_alignment: VerticalAlignment::Center,
                        TextBlock { text: "PRESET", foreground: TEXT, font_size: 15.0, vertical_alignment: VerticalAlignment::Center }
                        {segmented(&FanPreset::ALL.map(|p| p.label()), selected, move |i| {
                            let preset = FanPreset::ALL[i];
                            preset_ctx.edit(
                                |p| { let power = &mut p.cooling_pad; power.fan_preset = preset; power.fan_rpm = power.fan_rpms[preset.index()].clamp(preset.range().0, preset.range().1); },
                                apply_pad,
                            );
                        })}
                    }
                    Border { Grid.column: 1, {reset_button} }
                }
                {fan_slider(slide, (FAN_MIN_RPM, FAN_MAX_RPM), power.fan_rpm.clamp(lo, hi), lo, hi, active, move |rpm| {
                    if slide_ctx.store.get_untracked().active_profile().cooling_pad.fan_rpm == rpm { return; }
                    slide_ctx.edit(|p| { let pad = &mut p.cooling_pad; pad.fan_rpm = rpm; pad.fan_rpms[pad.fan_preset.index()] = rpm; }, apply_pad);
                })}
                {fan_slider_legend()}
            }
        }
    };

    rsx! {
        StackPanel {
            Card { width: 600.0, tip: "",
                Grid { column_definitions: "*,Auto",
                    {toggle_title("Fan Control", active, true, move |on| {
                        if toggle_ctx.store.get_untracked().active_profile().cooling_pad.fan_enabled == on { return; }
                        toggle_ctx.edit(|p| p.cooling_pad.fan_enabled = on, apply_pad);
                    })}
                    StackPanel { Grid.column: 1, orientation: Orientation::Horizontal, spacing: 16.0,
                        if shortcuts_enabled { {key_hint("FN", "F")} }
                        {segmented(&["°C", "°F"], usize::from(settings.fahrenheit), move |i| {
                            unit_ctx.settings.update(|s| { s.fahrenheit = i == 1; let _ = s.save(); });
                        })}
                    }
                }
                Border { is_enabled: active, opacity: if active { 1.0 } else { 0.4 },
                    StackPanel {
                        Border { margin: (0.0, 14.0, 0.0, 14.0),
                            {segmented(&["Fixed RPM", "Smart Fan Curve"], usize::from(power.fan_curve), move |i| {
                                if mode_ctx.store.get_untracked().active_profile().cooling_pad.fan_curve == (i == 1) { return; }
                                mode_ctx.edit(|p| p.cooling_pad.fan_curve = i == 1, apply_pad);
                            })}
                        }
                        {body}
                    }
                }
            }
        }
    }
}
