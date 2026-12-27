#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod bio;
mod labels;
mod ui;
mod update;

const APP_ID: &str = "net.datarose.fingerprint";

fn main() {
    rune::set_app_id(APP_ID);
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
        }

        let id: Vec<u16> = APP_ID.encode_utf16().chain([0]).collect();
        // SAFETY: The UTF-16 buffer is null-terminated and lives through the call.
        let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
        if hr < 0 {
            eprintln!("SetCurrentProcessExplicitAppUserModelID failed: 0x{hr:08X}");
        }
        rune::set_app_icon_resource(1);
    }
    ui::run();
}
