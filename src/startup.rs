//! "Start with Windows": one value under the user's Run key.
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Brain");

pub fn is_on() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set(on: bool) -> Result<()> {
    if !on {
        return unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }.ok();
    }
    let text = HSTRING::from(format!("\"{}\" --hidden", std::env::current_exe()?.display()));
    let size = (text.len() as u32 + 1) * 2;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(text.as_ptr() as _), size) }.ok()
}
