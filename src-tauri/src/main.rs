#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // WebKitGTK's GStreamer pipeline hitting real VA-API hardware video
    // decode crashed the whole app (glibc `free(): corrupted unsorted
    // chunks`) as soon as the art picker (#328) showed an animated
    // SteamGridDB preview — a known VA-API/driver instability class, not
    // specific to this app (confirmed against public GStreamer/WebKitGTK
    // bug reports). Forcing VA-API init to fail with a bogus driver name
    // makes GStreamer fall back to software decode, which doesn't touch
    // the broken hardware path at all. Set before any GTK/WebKit init
    // happens inside `run()`, and only ever from this single, still-
    // single-threaded point — safe despite `set_var` being `unsafe` since
    // edition 2024.
    #[cfg(unix)]
    unsafe {
        std::env::set_var("LIBVA_DRIVER_NAME", "tatu-disable-vaapi");
    }

    // Name the process after the app's identifier before GTK starts: GTK
    // uses it as the window's Wayland app id and X11 WM_CLASS, which is what
    // KDE/GNOME match against `com.lobinux.tatu-tracker.desktop` to show
    // Tatu's icon. Left to GTK it was the binary's name, `tatu-tracker`,
    // which matches no menu entry: a copy opened from the menu could still
    // be paired through the launch, but the copy the updater relaunches got
    // the desktop's generic icon.
    #[cfg(target_os = "linux")]
    glib::set_prgname(Some(tatu_updater::desktop::APP_ID));

    tatu_tracker::run();
}
