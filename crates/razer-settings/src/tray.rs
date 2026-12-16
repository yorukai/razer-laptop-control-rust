//! System tray icon: closing the window hides it; the tray menu switches performance modes and profiles.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ferroui_base::threading::{Dispatcher, DispatcherPriority, DispatcherTimer};

use ferroui_base::Ref;
use ferroui_controls::{
    Application, MenuItemToggleType, NativeMenu, NativeMenuItem, NativeMenuItemSeparator, TrayIcon,
    TrayIcons, Window, WindowIcon,
};

use crate::profiles::{
    CoolingPadSettings, CurvePreset, FanPreset, POWER_MODE_CUSTOM, POWER_MODE_HYPERBOOST,
};
use crate::ui;

const ICON: &[u8] = include_bytes!("../assets/tray.png");

const MODES: [(&str, u8); 5] = [
    ("Balanced", 0),
    ("Silent", 3),
    ("Turbo", 1),
    ("Custom", POWER_MODE_CUSTOM),
    ("HyperBoost", POWER_MODE_HYPERBOOST),
];

thread_local! {
    static REFRESH: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static SHOW: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Re-syncs the tray menu with the app state; called after every change made in the window.
pub fn refresh() {
    let f = REFRESH.with(|r| r.borrow().clone());
    if let Some(f) = f {
        f();
    }
}

type Refreshers = Rc<RefCell<Vec<Box<dyn Fn()>>>>;

pub fn install(window: &Ref<Window>) {
    let closing_window = window.clone();
    window
        .closing(move |e| {
            if !e.is_programmatic() {
                e.set_cancel(true);
                closing_window.hide();
            }
        })
        .detach();

    if std::env::args().any(|a| a == "--minimized") {
        let hidden = window.clone();
        DispatcherTimer::run_once(
            move || hidden.hide(),
            Duration::from_millis(50),
            DispatcherPriority::NORMAL,
        )
        .detach();
    }

    let Some(app) = Application::current() else {
        return;
    };
    let tray = TrayIcon::new();
    if let Ok(icon) = WindowIcon::from_stream(&mut &ICON[..]) {
        tray.set_icon(Some(icon));
    }
    tray.set_tool_tip_text(Some("BladeControl".into()));

    let show = {
        let window = window.clone();
        move || {
            window.show();
            window.activate();
        }
    };
    let on_request = show.clone();
    SHOW.with(|s| *s.borrow_mut() = Some(Rc::new(on_request)));
    let dispatcher = Dispatcher::ui_thread();
    crate::instance::on_show_request(move || {
        dispatcher.post(
            || {
                if let Some(show) = SHOW.with(|s| s.borrow().clone()) {
                    show();
                }
            },
            DispatcherPriority::NORMAL,
        )
    });
    let on_click = show.clone();
    tray.clicked(move |_| on_click()).detach();

    let menu = NativeMenu::new();
    let open = NativeMenuItem::with_header("Open BladeControl");
    open.click(move |_| show()).detach();
    menu.add(open);
    menu.add(NativeMenuItemSeparator::new());

    let refreshers: Refreshers = Rc::default();
    let refresh_all: Rc<dyn Fn()> = {
        let refreshers = refreshers.clone();
        Rc::new(move || refreshers.borrow().iter().for_each(|f| f()))
    };

    let mode_menu = NativeMenu::new();
    for (label, mode) in MODES {
        let item = NativeMenuItem::with_header(label);
        item.set_toggle_type(MenuItemToggleType::Radio);
        let again = refresh_all.clone();
        item.click(move |_| {
            if let Some(ctx) = ui::current_ctx() {
                let plugged = crate::sensors::ac_online().unwrap_or(true);
                ctx.edit(
                    |p| p.power_mut(plugged).mode = mode,
                    move |p| p.apply_power(plugged),
                );
            }
            again();
        })
        .detach();
        let handle = item.clone();
        refreshers.borrow_mut().push(Box::new(move || {
            let Some(ctx) = ui::current_ctx() else { return };
            let plugged = crate::sensors::ac_online().unwrap_or(true);
            let current = ctx
                .store
                .get_untracked()
                .active_profile()
                .power(plugged)
                .mode;
            let balanced_only = !plugged && ctx.device.get_untracked().battery_balanced_only;
            handle.set_is_checked(if balanced_only {
                mode == 0
            } else {
                current == mode
            });
            if balanced_only {
                handle.set_is_visible(mode == 0);
            } else if mode == POWER_MODE_HYPERBOOST {
                handle.set_is_visible(
                    plugged
                        && (ctx.pad.get_untracked().present
                            || ctx.settings.get_untracked().always_show_hyperboost
                            || current == mode),
                );
            } else {
                handle.set_is_visible(true);
            }
        }));
        mode_menu.add(item);
    }
    let modes = NativeMenuItem::with_header("Performance Mode");
    modes.set_menu(Some(mode_menu));
    menu.add(modes);

    let pad_menu = NativeMenu::new();
    let pad_item = |label: &str,
                    radio: bool,
                    edit: Rc<dyn Fn(&mut CoolingPadSettings)>,
                    checked: Rc<dyn Fn(&CoolingPadSettings) -> bool>| {
        let item = NativeMenuItem::with_header(label);
        item.set_toggle_type(if radio {
            MenuItemToggleType::Radio
        } else {
            MenuItemToggleType::CheckBox
        });
        let again = refresh_all.clone();
        item.click(move |_| {
            if let Some(ctx) = ui::current_ctx() {
                ctx.edit(|p| edit(&mut p.cooling_pad), |p| p.apply_cooling_pad());
            }
            again();
        })
        .detach();
        let handle = item.clone();
        refreshers.borrow_mut().push(Box::new(move || {
            let Some(ctx) = ui::current_ctx() else { return };
            handle.set_is_checked(checked(
                &ctx.store.get_untracked().active_profile().cooling_pad,
            ));
        }));
        item
    };

    pad_menu.add(pad_item(
        "Fan Control",
        false,
        Rc::new(|pad| pad.fan_enabled = !pad.fan_enabled),
        Rc::new(|pad| pad.fan_enabled),
    ));
    pad_menu.add(NativeMenuItemSeparator::new());
    for preset in FanPreset::ALL {
        pad_menu.add(pad_item(
            preset.label(),
            true,
            Rc::new(move |pad| {
                pad.fan_enabled = true;
                pad.fan_curve = false;
                pad.fan_preset = preset;
                pad.fan_rpm =
                    pad.fan_rpms[preset.index()].clamp(preset.range().0, preset.range().1);
            }),
            Rc::new(move |pad| !pad.fan_curve && pad.fan_preset == preset),
        ));
    }
    pad_menu.add(NativeMenuItemSeparator::new());
    pad_menu.add(pad_item(
        "Smart Fan Curve",
        false,
        Rc::new(|pad| {
            pad.fan_enabled = true;
            pad.fan_curve = !pad.fan_curve;
        }),
        Rc::new(|pad| pad.fan_curve),
    ));
    for preset in CurvePreset::ALL {
        pad_menu.add(pad_item(
            &format!("    {}", preset.label()),
            true,
            Rc::new(move |pad| {
                pad.fan_enabled = true;
                pad.fan_curve = true;
                pad.curve_preset = preset;
            }),
            Rc::new(move |pad| pad.fan_curve && pad.curve_preset == preset),
        ));
    }
    let pad = NativeMenuItem::with_header("Cooling Pad Fan");
    pad.set_menu(Some(pad_menu));
    let pad_handle = pad.clone();
    refreshers.borrow_mut().push(Box::new(move || {
        let Some(ctx) = ui::current_ctx() else { return };
        pad_handle.set_is_visible(ctx.pad.get_untracked().present);
    }));
    menu.add(pad);

    let profile_menu = NativeMenu::new();
    let profiles = NativeMenuItem::with_header("Profile");
    profiles.set_menu(Some(profile_menu.clone()));
    menu.add(profiles);
    let again = refresh_all.clone();
    refreshers.borrow_mut().push(Box::new(move || {
        let Some(ctx) = ui::current_ctx() else { return };
        let store = ctx.store.get_untracked();
        profile_menu.items().clear();
        for name in store.names() {
            let item = NativeMenuItem::with_header(&name);
            item.set_toggle_type(MenuItemToggleType::Radio);
            item.set_is_checked(name == store.active);
            let again = again.clone();
            item.click(move |_| {
                if let Some(ctx) = ui::current_ctx() {
                    ctx.activate(&name);
                }
                again();
            })
            .detach();
            profile_menu.add(item);
        }
    }));

    menu.add(NativeMenuItemSeparator::new());
    let quit = NativeMenuItem::with_header("Quit");
    quit.click(|_| std::process::exit(0)).detach();
    menu.add(quit);

    let on_update = refresh_all.clone();
    menu.needs_update(move |_| on_update()).detach();
    let on_open = refresh_all.clone();
    menu.opening(move |_| on_open()).detach();
    REFRESH.with(|r| *r.borrow_mut() = Some(refresh_all.clone()));
    refresh_all();
    tray.set_menu(Some(menu));

    let icons = TrayIcons::new();
    icons.add(tray);
    TrayIcon::set_icons(&app, Some(icons));
}
