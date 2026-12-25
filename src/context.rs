//! What "this" means: the text, files or folder in the window he was in when he called Brain.
use std::process::Command;
use std::os::windows::process::CommandExt;
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_IsPasswordPropertyId, UIA_TextPatternId};
use windows::Win32::UI::Shell::{Folder2, IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowTextW};
use windows::core::{Interface, Result};

/// One thing that goes with the message: what the window shows, and what Brain reads.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub text: String,
}

/// Looks for at most half a second, so the window never waits for a frozen program.
pub fn grab() -> Vec<Item> {
    let window = unsafe { GetForegroundWindow() }.0 as isize;
    let (send, found) = channel();
    std::thread::spawn(move || {
        let window = HWND(window as _);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let _ = send.send(if class(window) == "CabinetWClass" { explorer(window) } else { selection(window) });
    });
    found.recv_timeout(Duration::from_millis(500)).ok().and_then(Result::ok).into_iter().flatten().collect()
}

fn class(window: HWND) -> String {
    let mut name = [0u16; 128];
    let n = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..n as usize])
}

fn title(window: HWND) -> String {
    let mut name = [0u16; 512];
    let n = unsafe { GetWindowTextW(window, &mut name) };
    String::from_utf16_lossy(&name[..n as usize])
}

fn selection(window: HWND) -> Result<Option<Item>> {
    let text = unsafe {
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)?;
        let element = automation.GetFocusedElement()?;
        if bool::try_from(&element.GetCurrentPropertyValue(UIA_IsPasswordPropertyId)?).unwrap_or(true) {
            return Ok(None);
        }
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId)?;
        let ranges = pattern.GetSelection()?;
        if ranges.Length()? == 0 {
            return Ok(None);
        }
        ranges.GetElement(0)?.GetText(20_000)?.to_string()
    };
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let start: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(70).collect();
    Ok(Some(Item { label: format!("Selected: {start}"), text: format!("Text selected in \"{}\":\n{text}", title(window)) }))
}

fn explorer(window: HWND) -> Result<Option<Item>> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let title = title(window);
        let mut best = None;
        for n in 0..windows.Count()? {
            let Ok(browser) = windows.Item(&VARIANT::from(n)).and_then(|w| w.cast::<IWebBrowser2>()) else { continue };
            if browser.HWND()?.0 as isize != window.0 as isize {
                continue;
            }
            let Ok(view) = browser.Document().and_then(|d| d.cast::<IShellFolderViewDual>()) else { continue };
            // Every tab of the window is listed. The title of the window names the open one.
            let open = browser.LocationName().is_ok_and(|name| title.starts_with(&name.to_string()));
            if open || best.is_none() {
                best = Some(view);
            }
            if open {
                break;
            }
        }
        let Some(view) = best else { return Ok(None) };
        let folder = view.Folder()?.cast::<Folder2>()?.Self_()?.Path()?.to_string();
        let selected = view.SelectedItems()?;
        let mut paths = Vec::new();
        for n in 0..selected.Count()?.min(200) {
            paths.push(selected.Item(&VARIANT::from(n))?.Path()?.to_string());
        }
        Ok(if paths.is_empty() { Some(folder).filter(|f| !f.starts_with("::")).map(|f| item(&[f])) } else { Some(item(&paths)) })
    }
}

/// Files or folders, by their full paths.
pub fn item(paths: &[String]) -> Item {
    let name = |p: &String| p.trim_end_matches('\\').rsplit('\\').next().unwrap_or(p).to_string();
    let label = match paths {
        [one] => one.clone(),
        many => format!("{} files: {}", many.len(), many.iter().take(4).map(name).collect::<Vec<_>>().join(", ")),
    };
    Item { label, text: format!("Selected on the PC:\n{}", paths.join("\n")) }
}

/// True when the clipboard holds a picture or files, and no text that could simply be pasted.
pub fn clipboard_has_files() -> bool {
    let has = |format: u16| unsafe { IsClipboardFormatAvailable(format as u32) }.is_ok();
    !has(CF_UNICODETEXT.0) && (has(CF_DIB.0) || has(CF_HDROP.0))
}

// ImageGrab reads both: a list of files, or a picture that is saved as PNG.
const READ_CLIPBOARD: &str = "
import sys
from PIL import ImageGrab
sys.stdout.reconfigure(encoding='utf-8')
found = ImageGrab.grabclipboard()
if isinstance(found, list): print('\\n'.join(found))
elif found is not None: found.save(sys.argv[1]); print(sys.argv[1])
";
const SCREEN: &str = "
import sys
from PIL import ImageGrab
ImageGrab.grab().save(sys.argv[1]); print(sys.argv[1])
";

fn python(code: &str) -> Option<Item> {
    let folder = brain::runs().join("pictures");
    std::fs::create_dir_all(&folder).ok()?;
    let picture = folder.join(format!("{}.png", brain::clock::now()));
    let out = Command::new("python").arg("-c").arg(code).arg(&picture).creation_flags(brain::engine::NO_WINDOW).output().ok()?;
    let paths: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    if paths.is_empty() {
        return None;
    }
    let mut item = item(&paths);
    if picture.exists() {
        item.label = "Picture".into();
    }
    Some(item)
}

pub fn clipboard() -> Option<Item> {
    python(READ_CLIPBOARD)
}

pub fn screen() -> Option<Item> {
    python(SCREEN).map(|i| Item { label: "Picture of the screen".into(), ..i })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_files_get_a_short_label() {
        let paths: Vec<String> = (1..=6).map(|n| format!(r"C:\a\{n}.txt")).collect();
        let item = item(&paths);
        assert_eq!(item.label, "6 files: 1.txt, 2.txt, 3.txt, 4.txt");
        assert!(item.text.ends_with(r"C:\a\6.txt"));
    }

    /// Needs an open Explorer window: `cargo test -- --ignored --nocapture what_is_open`
    #[test]
    #[ignore]
    fn what_is_open() {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let window = FindWindowW(windows::core::w!("CabinetWClass"), None).expect("an Explorer window");
            println!("explorer: {:?}", explorer(window));
            println!("selection: {:?}", selection(GetForegroundWindow()).map(|i| i.map(|i| i.label)));
        }
    }
}
