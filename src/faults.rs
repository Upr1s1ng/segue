//! What Windows wrote down about the GPU and about sudden restarts. Only ever reads the event logs.
use crate::win;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::EventLog::EVT_HANDLE;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};

/// Windows repeats its old reports every day, dozens at a time. Newest first, this many hold every recent one.
const MOST: usize = 600;

/// Days since 1970 of a date like 20261229.
pub fn day(date: u32) -> i64 {
    let (y, m, d) = ((date / 10_000) as i64, (date / 100 % 100) as i64, (date % 100) as i64);
    let y = if m <= 2 { y - 1 } else { y };
    let (era, doy) = (y.div_euclid(400), (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1);
    let yoe = y.rem_euclid(400);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn today() -> u32 {
    let t = unsafe { GetLocalTime() };
    t.wYear as u32 * 10_000 + t.wMonth as u32 * 100 + t.wDay as u32
}

/// The day a GPU timeout really happened, from the name of its dump. The event itself may be a repeat days later.
fn dump_date(xml: &str) -> Option<u32> {
    // 141 = one engine of the GPU timed out, 117 = the whole GPU did.
    if !["<Data>141</Data>", "<Data>117</Data>"].iter().any(|c| xml.contains(c)) {
        return None;
    }
    let is = |s: &str| s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit());
    xml.split("WATCHDOG-").skip(1).filter_map(|s| s.get(..8).filter(|d| is(d)).and_then(|d| d.parse().ok())).filter(|d| (20_000_101..=99_991_231).contains(d)).max()
}

/// Hand the newest events that match to `f`, as XML, until it has seen enough.
fn read(log: PCWSTR, query: &str, mut f: impl FnMut(&str) -> bool) -> Result<()> {
    type Query = unsafe extern "system" fn(isize, PCWSTR, PCWSTR, u32) -> isize;
    type Next = unsafe extern "system" fn(isize, u32, *mut isize, u32, u32, *mut u32) -> BOOL;
    type Render = unsafe extern "system" fn(isize, isize, u32, u32, *mut u16, *mut u32, *mut u32) -> BOOL;
    type Close = unsafe extern "system" fn(isize) -> BOOL;
    const CHANNEL_NEWEST_FIRST: u32 = 0x1 | 0x200;
    const AS_XML: u32 = 1;
    let dll = w!("wevtapi.dll");
    let query = HSTRING::from(query);
    unsafe {
        let (open, next, render, close): (Query, Next, Render, Close) =
            (win::system_fn(dll, s!("EvtQuery"))?, win::system_fn(dll, s!("EvtNext"))?, win::system_fn(dll, s!("EvtRender"))?, win::system_fn(dll, s!("EvtClose"))?);
        let all = open(EVT_HANDLE::default().0, log, PCWSTR(query.as_ptr()), CHANNEL_NEWEST_FIRST);
        if all == 0 {
            return Err(Error::from_thread());
        }
        let mut b = vec![0u16; 32 * 1024];
        let mut more = true;
        let mut result = Ok(());
        while more {
            let (mut e, mut n) = (0isize, 0u32);
            if !next(all, 1, &mut e, 2000, 0, &mut n).as_bool() {
                let why = GetLastError();
                if why != ERROR_NO_MORE_ITEMS {
                    result = Err(why.into());
                }
                break;
            }
            let (mut used, mut count) = (0u32, 0u32);
            if render(0, e, AS_XML, b.len() as u32 * 2, b.as_mut_ptr(), &mut used, &mut count).as_bool() {
                more = f(&String::from_utf16_lossy(&b[..(used as usize / 2).min(b.len())]));
            }
            let _ = close(e);
        }
        let _ = close(all);
        result
    }
}

/// Day of the latest GPU timeout Windows has written down, like 20261229.
pub fn latest() -> Result<Option<u32>> {
    if std::env::var_os("SEGUE_TEST").is_some() {
        return Ok(std::env::var("SEGUE_FAULT").ok().and_then(|v| v.parse().ok()));
    }
    let (mut top, mut seen) = (None, 0);
    read(w!("Application"), "*[System[Provider[@Name='Windows Error Reporting'] and (EventID=1001)] and EventData[Data='LiveKernelEvent']]", |xml| {
        top = top.max(dump_date(xml));
        seen += 1;
        seen < MOST
    })?;
    Ok(top)
}

/// Whether the PC went down without a proper shutdown after `then`, in seconds since 1970.
pub fn died_since(then: u64) -> bool {
    if std::env::var_os("SEGUE_TEST").is_some() {
        return std::env::var_os("SEGUE_DIED").is_some();
    }
    let ago = crate::safety::now().saturating_sub(then);
    let mut hit = false;
    let q = format!("*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=41) and TimeCreated[timediff(@SystemTime) <= {}]]]", ago.saturating_mul(1000));
    match read(w!("System"), &q, |_| {
        hit = true;
        false
    }) {
        Ok(()) => hit,
        Err(e) => {
            // Without the log, a restart since then is all there is to go by.
            crate::log!("cannot read the system log: {e}");
            unsafe { GetTickCount64() / 1000 < ago }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dump_names_the_day_not_the_event() {
        let xml = |code: &str, dump: &str| format!("<Event><TimeCreated SystemTime='2026-12-31T07:46:51Z'/><Data>LiveKernelEvent</Data><Data>{code}</Data><Data>\\\\?\\C:\\WINDOWS\\LiveKernelReports\\WATCHDOG\\{dump}.dmp</Data></Event>");
        assert_eq!(dump_date(&xml("141", "WATCHDOG-20261229-1709")), Some(20261229));
        assert_eq!(dump_date(&xml("117", "WATCHDOG-20250101-0000")), Some(20250101));
        for (c, d) in [("1b8", "WATCHDOG-20261229-1709"), ("141", "AMD_REPORT_UM-20261229-1709"), ("141", "WATCHDOG-2026"), ("141", "WATCHDOG-é2345678")] {
            assert_eq!(dump_date(&xml(c, d)), None, "{c} {d}");
        }
    }

    #[test]
    fn days_apart() {
        assert_eq!(day(19700101), 0);
        assert_eq!(day(20270101) - day(20261229), 3);
        assert_eq!(day(20280301) - day(20280228), 2);
    }

    /// `cargo test --profile quick real_logs -- --ignored --nocapture`: what this PC's logs say. Reads only.
    #[test]
    #[ignore = "reads the event logs"]
    fn real_logs() {
        let t = std::time::Instant::now();
        println!("latest GPU timeout: {:?} in {} ms", latest(), t.elapsed().as_millis());
        let now = crate::safety::now();
        println!("died in the last day: {}, in the last 60 days: {}", died_since(now - 86_400), died_since(now - 60 * 86_400));
    }
}
