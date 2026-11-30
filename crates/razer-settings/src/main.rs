mod daemon;
mod profiles;
mod sensors;
mod settings;
mod tray;
mod ui;

#[path = "../../../razer_control_gui/src/comms.rs"]
mod comms;

use ferroui_view::prelude::*;

fn main() {
    let state = ui::AppState::load();

    if let Some(name) = std::env::args().skip_while(|a| a != "--apply").nth(1) {
        std::process::exit(if state.apply_by_name(&name) { 0 } else { 1 });
    }
    if std::env::args().any(|a| a == "--list") {
        state.print_profiles();
        return;
    }

    ui::theme::set_accent(state.settings().accent);
    settings::ensure_autostart_minimized();
    launch_themed(
        ui::theme::app_theme,
        move || {
            window()
                .title("Razer Laptop Control")
                .width(1100.0)
                .height(860.0)
                .child(IntoElement::into_element(ui::app(state)))
                .into()
        },
        tray::install,
    );
}
