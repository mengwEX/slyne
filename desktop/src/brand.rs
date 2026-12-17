use rune::{El, Pixels, TrayIcon, el};
use std::sync::OnceLock;

const MARK: &[u8] = include_bytes!("../assets/mark-64.rgba");
const TRAY_COLOR: &[u8] = include_bytes!("../assets/tray-color-32.rgba");
const TRAY_TEMPLATE: &[u8] = include_bytes!("../assets/tray-template-32.rgba");

pub fn mark(size: f32) -> El {
    static IMAGE: OnceLock<Pixels> = OnceLock::new();
    let image = IMAGE.get_or_init(|| Pixels::from_rgba(64, 64, MARK.to_vec()));
    el().size(size, size).pixels(image)
}

pub fn setup_window_icon() {
    #[cfg(all(target_os = "windows", relay_windows_icon))]
    rune::set_app_icon_resource(1);
    #[cfg(not(all(target_os = "windows", relay_windows_icon)))]
    let _ = rune::set_app_icon(include_bytes!("../assets/relay.png").to_vec());
}

pub fn tray_icon() -> TrayIcon {
    let rgba = if cfg!(target_os = "macos") {
        TRAY_TEMPLATE
    } else {
        TRAY_COLOR
    };
    TrayIcon::rgba(32, 32, rgba.to_vec()).template(cfg!(target_os = "macos"))
}
