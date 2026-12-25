use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

fn local(epoch: u64) -> SYSTEMTIME {
    let ticks = (epoch + 11_644_473_600) * 10_000_000; // Windows counts from 1601
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut here);
    }
    here
}

/// Reads "2026-12-25T20:17:41.757Z".
pub fn from_utc(text: &str) -> Option<u64> {
    let mut parts = text.split(['-', 'T', ':', '.', 'Z']).map(|p| p.parse::<u16>().ok());
    let mut next = || parts.next().flatten();
    let utc = SYSTEMTIME { wYear: next()?, wMonth: next()?, wDay: next()?, wHour: next()?, wMinute: next()?, wSecond: next()?, ..Default::default() };
    let mut file = FILETIME::default();
    unsafe { SystemTimeToFileTime(&utc, &mut file) }.ok()?;
    let ticks = (file.dwHighDateTime as u64) << 32 | file.dwLowDateTime as u64;
    (ticks / 10_000_000).checked_sub(11_644_473_600)
}

pub fn date(epoch: u64) -> String {
    let t = local(epoch);
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// "21:10", with the date in front when it is not today.
pub fn at(epoch: u64) -> String {
    let t = local(epoch);
    let hour = format!("{:02}:{:02}", t.wHour, t.wMinute);
    if date(epoch) == date(now()) { hour } else { format!("{:02}.{:02}. {hour}", t.wDay, t.wMonth) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn epoch_becomes_a_date() {
        assert_eq!(super::date(1_798_200_000), "2026-12-25"); // 12:00 UTC, the same day in Europe
        assert_eq!(super::from_utc("2026-12-25T12:00:00.757Z"), Some(1_798_200_000));
        assert_eq!(super::from_utc("yesterday"), None);
    }
}
