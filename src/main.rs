#![windows_subsystem = "windows"]
//! The Brain window. Started again, it shows the one that already runs.
mod chat;
mod context;
mod folders;
mod phone;
mod startup;
mod tray;
mod ui;

use phone::Phone;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_NOREPEAT, RegisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

slint::include_modules!();

static PHONE: Phone = Phone::new();

fn main() {
    // A copy for tests has its own home, and then its own port, no shortcut and no phone.
    let test = std::env::var_os("BRAIN_HOME").is_some();
    let port = if test { 47614 } else { 47613 };
    let Ok(door) = TcpListener::bind(("127.0.0.1", port)) else {
        let _ = TcpStream::connect(("127.0.0.1", port)); // knocking is enough to show the first one
        return;
    };
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let _ = slint::BackendSelector::new().renderer_name("software".into()).select(); // about 25 MB instead of 150
    }
    let prepared = brain::prepare();
    let app = App::new().expect("could not create the window");
    let ui = ui::Ui::new(&app);
    if let Err(text) = prepared {
        ui.note(text);
    }
    chat::guard(ui.folder().as_deref());
    if !test {
        *PHONE.when.lock().unwrap() = ui.phone_when();
    }
    let tray = tray::build(&ui);
    if let Some(tray) = &tray {
        ui.set_tray(tray.window_handle() as isize);
    }

    let u = ui.clone();
    std::thread::spawn(move || door.incoming().for_each(|_| u.appear(Vec::new())));
    let u = ui.clone();
    std::thread::spawn(move || brain::pilot::forever(&mut |news| u.news(news)));
    let u = ui.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            u.watch_profile();
        }
    });
    if !test {
        std::thread::spawn(|| PHONE.keep());
        let u = ui.clone();
        std::thread::spawn(move || shortcut(&u));
        let u = ui.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(60)); // the first time: until the network is up
                u.overview();
            }
        });
    } else {
        PHONE.gone.store(true, Ordering::Relaxed);
    }
    if !std::env::args().any(|a| a == "--hidden") {
        ui.appear(Vec::new());
    }
    slint::run_event_loop_until_quit().expect("the window loop failed");
}

/// Alt+Q. A shortcut belongs to the thread that registered it, so this thread also waits for it.
fn shortcut(ui: &ui::Ui) {
    unsafe {
        if RegisterHotKey(None, 1, MOD_ALT | MOD_NOREPEAT, 'Q' as u32).is_err() {
            return ui.note("Alt+Q is taken by another program. Open Brain from the tray.".into());
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if message.message == WM_HOTKEY {
                ui.toggle();
            }
        }
    }
}
