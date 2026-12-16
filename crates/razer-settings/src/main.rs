// The rsx! macro expands loops into closures that clippy flags as redundant.

mod daemon;
mod gpu;
mod instance;
mod profiles;
mod sensors;
mod settings;
mod status;
mod tray;
mod ui;

use ferroui_view::prelude::*;

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("razer-settings {}", env!("BLADECONTROL_VERSION"));
        return;
    }
    let state = ui::AppState::load();

    if let Some(name) = std::env::args().skip_while(|a| a != "--apply").nth(1) {
        std::process::exit(if state.apply_by_name(&name) { 0 } else { 1 });
    }
    if std::env::args().any(|a| a == "--list") {
        state.print_profiles();
        return;
    }

    if !instance::claim(std::env::args().any(|a| a == "--minimized")) {
        return;
    }
    state.sync_battery_limit();

    ui::theme::set_accent(state.settings().accent);
    settings::ensure_autostart_minimized();
    launch(move || {
        window()
            .title("BladeControl")
            .width(1100.0)
            .height(860.0)
            // Below this the cards and the profile bar no longer fit comfortably.
            .min_width(880.0)
            .min_height(620.0)
            .child(IntoElement::into_element(ui::app(state)))
            .into()
    });
}

// Same as ferroui_view::launch_themed, but prefers the native Wayland backend
// (the X11 backend ignores the Wayland cursor theme and size under XWayland).
// FERROUI_X11=1 forces X11.
fn launch(view: impl FnOnce() -> Element + 'static) {
    use ferroui_controls::{AppBuilder, Application};
    use ferroui_desktop::AppBuilderDesktopExtensions;
    use ferroui_wayland::FerroWaylandPlatformExtensions;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut builder = AppBuilder::configure::<Application>().use_platform_detect();
    if std::env::var_os("FERROUI_X11").is_none() {
        builder = builder.use_wayland_with_fallback();
    }
    builder.start(
        move |app, _| {
            app.styles().add(ui::theme::app_theme());
            app.styles().add(ui::theme::hover_styles());
            let window = ferroui_view::mount_window(view);
            ferroui_view::hot::watch();
            #[cfg(debug_assertions)]
            ferroui_view::inspect::attach_inspector(&window);
            tray::install(&window);
            app.run_window(window);
        },
        &args,
    );
}
