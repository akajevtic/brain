use crate::phone::When;
use crate::ui::Ui;
use crate::{PHONE, startup};
use std::cell::RefCell;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{NIF_INFO, NIIF_NONE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};

const PHONE_CHOICES: [(When, &str); 3] = [(When::Off, "Off"), (When::Away, "When I'm away"), (When::Always, "Always")];

thread_local! {
    /// Only the thread of the tray may touch its menu.
    static PHONE_ITEMS: RefCell<Vec<CheckMenuItem>> = const { RefCell::new(Vec::new()) };
}

pub fn build(ui: &Ui) -> Option<TrayIcon> {
    let open = MenuItem::new("Open (Alt+Q)", true, None);
    let new_chat = MenuItem::new("New chat", true, None);
    let now = ui.phone_when();
    let choices = PHONE_CHOICES.map(|(when, name)| CheckMenuItem::new(name, true, when == now, None));
    let phone = Submenu::with_items("Phone chat", true, &[&choices[0], &choices[1], &choices[2]]).ok()?;
    let auto = CheckMenuItem::new("Start with Windows", true, startup::is_on(), None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let line = PredefinedMenuItem::separator();
    menu.append_items(&[&open, &new_chat, &line, &phone, &auto, &PredefinedMenuItem::separator(), &quit]).ok()?;

    let ids = [&open, &new_chat, &quit].map(|i| i.id().clone());
    let (phone_ids, auto_id) = (choices.each_ref().map(|c| c.id().clone()), auto.id().clone());
    PHONE_ITEMS.set(choices.into());
    let u = ui.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == ids[0] {
            u.appear(Vec::new());
        } else if event.id == ids[1] {
            u.new_chat();
        } else if event.id == ids[2] {
            u.quit();
        } else if let Some(n) = phone_ids.iter().position(|id| event.id == *id) {
            // Windows has already changed the tick of this one, also when it was the chosen one.
            PHONE_ITEMS.with_borrow(|items| items.iter().enumerate().for_each(|(i, item)| item.set_checked(i == n)));
            let when = PHONE_CHOICES[n].0;
            *PHONE.when.lock().unwrap() = when;
            u.keep_setting(|s| s.phone = when);
        } else if event.id == auto_id
            && let Err(e) = startup::set(!startup::is_on())
        {
            u.note(format!("Start with Windows could not be changed: {e}"));
        }
    }));
    let u = ui.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            u.appear(Vec::new());
        }
    }));
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Brain")
        .with_icon(Icon::from_rgba(picture(), 32, 32).ok()?)
        .build()
        .ok()
}

/// The same mark as ui/brain.svg: a disc with two joined dots.
fn picture() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let near = |cx: f32, r: f32| (r + 0.5 - (x - cx).hypot(y - 16.0)).clamp(0.0, 1.0);
            let bar = if (11.0..21.0).contains(&x) && (15.0..17.0).contains(&y) { 1.0 } else { 0.0 };
            let dark = near(11.0, 3.2).max(near(21.0, 3.2)).max(bar);
            let mix = |light: f32, ink: f32| (light + (ink - light) * dark) as u8;
            pixels.extend([mix(143.0, 20.0), mix(132.0, 18.0), mix(255.0, 31.0), (near(16.0, 14.0) * 255.0) as u8]);
        }
    }
    pixels
}

/// A Windows notification from the tray icon.
pub fn notify(window: isize, title: &str, text: &str) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(window as _),
        uID: 1, // tray-icon numbers its icons from 1, and there is only one
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_NONE,
        ..Default::default()
    };
    let fill = |to: &mut [u16], text: &str| {
        let letters: Vec<u16> = text.chars().take(to.len() / 2 - 1).collect::<String>().encode_utf16().collect();
        to[..letters.len()].copy_from_slice(&letters);
    };
    fill(&mut data.szInfoTitle, title);
    fill(&mut data.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}
