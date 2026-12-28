use crate::core::proxy_core::{ConnectionStateSnapshot, ConnectionStatus, ProxyCore};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const TRAY_ID: &str = "vectra-main-tray";
const MENU_STATUS: &str = "tray_status";
const MENU_TOGGLE_CONNECT: &str = "tray_toggle_connect";
const MENU_TOGGLE_SYSPROXY: &str = "tray_toggle_sysproxy";
const MENU_OPEN: &str = "tray_open";
const MENU_RESTORE_PROXY: &str = "tray_restore_proxy";
const MENU_QUIT: &str = "tray_quit";

const ICON_CONNECTED_BYTES: &[u8] = include_bytes!("../../../icons/tray-connected.png");
const ICON_DISCONNECTED_BYTES: &[u8] = include_bytes!("../../../icons/tray-disconnected.png");

pub struct UiVisibility(pub AtomicBool);

impl UiVisibility {
    pub fn new(visible: bool) -> Self {
        Self(AtomicBool::new(visible))
    }

    pub fn is_visible(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set_visible(&self, visible: bool) {
        self.0.store(visible, Ordering::Relaxed);
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(vis) = app.try_state::<Arc<UiVisibility>>() {
        vis.set_visible(true);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn hide_main_window_to_tray(app: &AppHandle) {
    if let Some(vis) = app.try_state::<Arc<UiVisibility>>() {
        vis.set_visible(false);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

fn build_tray_menu(app: &AppHandle, state: &ConnectionStateSnapshot) -> tauri::Result<Menu<tauri::Wry>> {
    let status_text = match state.status {
        ConnectionStatus::Connected => {
            let sp = if state.system_proxy_enabled {
                "系统代理已开"
            } else if state.tun_enabled {
                "TUN 已开"
            } else {
                "仅本地代理"
            };
            format!(
                "状态：已连接 · {} ({})",
                state.active_node.as_deref().unwrap_or("就绪"),
                sp
            )
        }
        ConnectionStatus::Starting => "状态：正在启动内核…".to_string(),
        ConnectionStatus::Stopping => "状态：正在断开…".to_string(),
        ConnectionStatus::Error => "状态：连接异常".to_string(),
        ConnectionStatus::Disconnected => "状态：未连接".to_string(),
    };

    let connect_label = if state.status == ConnectionStatus::Connected {
        "断开代理"
    } else {
        "连接代理"
    };
    let sysproxy_label = if state.system_proxy_enabled {
        "关闭 Windows 系统代理"
    } else {
        "开启 Windows 系统代理"
    };

    let status_item = MenuItem::with_id(app, MENU_STATUS, status_text, false, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let toggle_connect = MenuItem::with_id(app, MENU_TOGGLE_CONNECT, connect_label, true, None::<&str>)?;
    let toggle_sysproxy = MenuItem::with_id(
        app,
        MENU_TOGGLE_SYSPROXY,
        sysproxy_label,
        state.core_running,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let open_item = MenuItem::with_id(app, MENU_OPEN, "打开主窗口", true, None::<&str>)?;
    let restore_item =
        MenuItem::with_id(app, MENU_RESTORE_PROXY, "恢复修改前的系统代理", true, None::<&str>)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "退出 Vectra", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &status_item,
            &sep1,
            &toggle_connect,
            &toggle_sysproxy,
            &sep2,
            &open_item,
            &restore_item,
            &sep3,
            &quit_item,
        ],
    )
}

pub fn setup_system_tray(app: &AppHandle, initial_state: &ConnectionStateSnapshot) -> tauri::Result<()> {
    let menu = build_tray_menu(app, initial_state)?;
    let icon = Image::from_bytes(ICON_DISCONNECTED_BYTES)?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Vectra — 未连接")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(win) = app.get_webview_window("main") {
                    if win.is_visible().unwrap_or(false) {
                        hide_main_window_to_tray(app);
                    } else {
                        show_main_window(app);
                    }
                }
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => show_main_window(app),
            MENU_TOGGLE_CONNECT => {
                if let Some(core) = app.try_state::<Arc<ProxyCore>>() {
                    let core = Arc::clone(core.inner());
                    tauri::async_runtime::spawn(async move {
                        if core.get_state().status == ConnectionStatus::Connected {
                            let _ = core.disconnect().await;
                        } else {
                            let _ = core.connect().await;
                        }
                    });
                }
            }
            MENU_TOGGLE_SYSPROXY => {
                if let Some(core) = app.try_state::<Arc<ProxyCore>>() {
                    let core = Arc::clone(core.inner());
                    let next = !core.get_state().system_proxy_enabled;
                    tauri::async_runtime::spawn(async move {
                        let _ = core.set_system_proxy_enabled(next).await;
                    });
                }
            }
            MENU_RESTORE_PROXY => {
                if let Some(core) = app.try_state::<Arc<ProxyCore>>() {
                    let _ = core.restore_system_proxy_manual();
                }
            }
            MENU_QUIT => {
                if let Some(core) = app.try_state::<Arc<ProxyCore>>() {
                    core.shutdown_sync();
                }
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;

    Ok(())
}

pub fn update_tray_for_state(app: &AppHandle, state: &ConnectionStateSnapshot) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let bytes = if state.status == ConnectionStatus::Connected {
        ICON_CONNECTED_BYTES
    } else {
        ICON_DISCONNECTED_BYTES
    };
    if let Ok(icon) = Image::from_bytes(bytes) {
        let _ = tray.set_icon(Some(icon));
    }

    let tooltip = match state.status {
        ConnectionStatus::Connected => format!(
            "Vectra — 已连接 ({})",
            if state.tun_enabled {
                "TUN 模式"
            } else if state.system_proxy_enabled {
                "系统代理"
            } else {
                "仅本地端口"
            }
        ),
        ConnectionStatus::Starting => "Vectra — 正在启动内核…".to_string(),
        ConnectionStatus::Stopping => "Vectra — 正在断开…".to_string(),
        ConnectionStatus::Error => "Vectra — 连接异常".to_string(),
        ConnectionStatus::Disconnected => "Vectra — 未连接".to_string(),
    };
    let _ = tray.set_tooltip(Some(tooltip));

    if let Ok(menu) = build_tray_menu(app, state) {
        let _ = tray.set_menu(Some(menu));
    }
}
