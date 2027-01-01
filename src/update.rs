//! Newer versions. The release page has a list of files with their checksums; its first line names the newest installer.
//! Segue goes online only here: when the user presses the button, or once a day if they switched that on. And once for
//! the depth model (`depth::fetch`), if they want depth in their own pictures.
//! Everything from Windows' web parts is loaded on demand, and never in the tray process.
use crate::{log, safety, settings, win};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows::core::*;
use windows::Foundation::Uri;
use windows::Security::Cryptography::Core::{HashAlgorithmNames, HashAlgorithmProvider};
use windows::Storage::Streams::{Buffer, DataReader, DataWriter, InputStreamOptions};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior};
use windows::Web::Http::{HttpClient, HttpCompletionOption, HttpStatusCode};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::*;

pub const HOME: &str = "https://github.com/Upr1s1ng/segue";
const LIST: &str = "SHA256SUMS.txt";
/// Far more than an installer has.
const MOST: usize = 32 << 20;
const DAY: u64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let v: Vec<u32> = s.split('.').map(|n| n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit()))).collect::<Option<_>>()?;
        v.try_into().ok().map(Self)
    }

    /// Of the program that is running.
    pub fn ours() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self([0; 3]))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// SHA-256 of the installer, in small letters.
    sum: String,
}

impl Release {
    fn file(&self) -> String {
        format!("Segue-{}-Setup.exe", self.version)
    }

    /// From the list of checksums.
    fn parse(list: &str) -> Option<Self> {
        list.lines().find_map(|l| {
            let (sum, name) = l.split_once(char::is_whitespace)?;
            let version = Version::parse(name.trim().trim_start_matches('*').strip_prefix("Segue-")?.strip_suffix("-Setup.exe")?)?;
            let sum = sum.to_ascii_lowercase();
            (sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Self { version, sum })
        })
    }
}

/// How far an update is.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Nobody has looked since the window opened.
    Idle,
    Looking,
    /// Nothing newer than what is running.
    Newest,
    Found(Version),
    /// Percent.
    Loading(u32),
    /// The installer runs. It closes this window.
    Installing,
    /// The uninstaller runs. It closes this window too.
    Removing,
    Failed(&'static str),
}

pub const NO_NET: &str = "Could not reach the download page. Check your internet connection and try again.";
pub const BAD_FILE: &str = "The download was damaged or changed on the way, so it was not installed. Try again.";
pub const BLOCKED: &str = "Windows did not let the installer run. You can get it from the download page instead.";

/// Tests bring a server of their own on this PC.
fn home() -> String {
    std::env::var("SEGUE_UPDATE_URL").ok().filter(|u| (cfg!(test) || std::env::var_os("SEGUE_TEST").is_some()) && u.starts_with("http://127.0.0.1:")).unwrap_or(HOME.into())
}

/// Read a file from the web. None if there is no such file.
pub fn get(url: &str, stop: &AtomicBool, mut far: impl FnMut(u32)) -> Result<Option<Vec<u8>>> {
    let f = HttpBaseProtocolFilter::new()?;
    f.SetAllowUI(false)?;
    f.CacheControl()?.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
    let c = HttpClient::Create(&f)?;
    // GitHub wants a name. This one is the same for everybody.
    c.DefaultRequestHeaders()?.UserAgent()?.TryParseAdd(h!("Segue"))?;
    let r = c.GetWithOptionAsync(&Uri::CreateUri(&HSTRING::from(url))?, HttpCompletionOption::ResponseHeadersRead)?.join()?;
    if r.StatusCode()? == HttpStatusCode::NotFound {
        return Ok(None);
    }
    r.EnsureSuccessStatusCode()?;
    let end = r.RequestMessage()?.RequestUri()?.SchemeName()?;
    if url.starts_with("https:") && end != "https" {
        return Err(Error::new(E_ABORT, "led away from https"));
    }
    let body = r.Content()?;
    let all = body.Headers()?.ContentLength().and_then(|n| n.Value()).unwrap_or(0) as usize;
    let s = body.ReadAsInputStreamAsync()?.join()?;
    let mut v = Vec::with_capacity(all.min(MOST));
    let b = Buffer::Create(1 << 16)?;
    loop {
        let got = s.ReadAsync(&b, 1 << 16, InputStreamOptions::Partial)?.join()?;
        let n = got.Length()? as usize;
        if n == 0 {
            break;
        }
        let at = v.len();
        if stop.load(Relaxed) || at + n > MOST {
            return Err(Error::new(E_ABORT, "stopped"));
        }
        v.resize(at + n, 0);
        DataReader::FromBuffer(&got)?.ReadBytes(&mut v[at..])?;
        if let Some(n) = (100 * v.len()).checked_div(all) {
            far(n.min(100) as u32);
        }
    }
    if all > 0 && v.len() != all {
        return Err(Error::new(E_ABORT, "ended early"));
    }
    Ok(Some(v))
}

/// SHA-256 in small letters.
pub fn sum(bytes: &[u8]) -> Result<String> {
    let w = DataWriter::new()?;
    w.WriteBytes(bytes)?;
    let h = HashAlgorithmProvider::OpenAlgorithm(&HashAlgorithmNames::Sha256()?)?.HashData(&w.DetachBuffer()?)?;
    let mut v = vec![0; h.Length()? as usize];
    DataReader::FromBuffer(&h)?.ReadBytes(&mut v)?;
    Ok(v.iter().map(|b| format!("{b:02x}")).collect())
}

/// The newest release, if there is one at all.
fn newest(stop: &AtomicBool) -> Result<Option<Release>> {
    let list = get(&format!("{}/releases/latest/download/{LIST}", home()), stop, |_| ())?;
    let found = list.and_then(|l| Release::parse(&String::from_utf8_lossy(&l)));
    log!("update: newest is {}, this is {}", found.as_ref().map_or("not published".into(), |r| r.version.to_string()), Version::ours());
    State::change(|s| (s.checked, s.version) = (safety::now(), found.as_ref().map(|r| r.version)));
    Ok(found)
}

/// The installer of an update that is through.
pub fn tidy() {
    for f in std::fs::read_dir(log::dir()).into_iter().flatten().flatten() {
        let ours = f.file_name().to_str().and_then(|n| n.strip_prefix("Segue-")?.strip_suffix("-Setup.exe")).and_then(Version::parse).is_some();
        if ours {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Look, and with `install` also fetch and start the installer. Blocks, so it belongs on a thread of its own.
fn work(install: bool, stop: &AtomicBool, say: &dyn Fn(Step)) -> Step {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let failed = |why: &'static str, e: &dyn std::fmt::Display| {
        log!("update: {e}");
        Step::Failed(why)
    };
    let r = match newest(stop) {
        Ok(Some(r)) if r.version > Version::ours() => r,
        Ok(_) => return Step::Newest,
        Err(e) => return failed(NO_NET, &e),
    };
    if !install {
        return Step::Found(r.version);
    }
    say(Step::Loading(0));
    let last = std::cell::Cell::new(0);
    let far = |n| {
        if n != last.replace(n) {
            say(Step::Loading(n));
        }
    };
    let bytes = match get(&format!("{}/releases/download/v{}/{}", home(), r.version, r.file()), stop, far) {
        Ok(Some(b)) => b,
        Ok(None) => return failed(NO_NET, &"the installer is missing"),
        Err(e) => return failed(NO_NET, &e),
    };
    match sum(&bytes) {
        Ok(s) if s == r.sum => {}
        Ok(s) => return failed(BAD_FILE, &format!("checksum {s} instead of {}", r.sum)),
        Err(e) => return failed(BAD_FILE, &e),
    }
    let to = log::dir().join(r.file());
    if let Err(e) = std::fs::create_dir_all(log::dir()).and_then(|_| std::fs::write(&to, bytes)) {
        return failed(BLOCKED, &e);
    }
    if stop.load(Relaxed) {
        return Step::Idle;
    }
    say(Step::Installing);
    match run(&to) {
        Ok(()) => Step::Installing,
        Err(e) => failed(BLOCKED, &e),
    }
}

/// It closes Segue, takes its place and starts it again, so usually nobody is left to see the end of this.
fn run(setup: &Path) -> std::io::Result<()> {
    log!("update: starting {}", setup.display());
    let r = std::process::Command::new(setup).args(["/S", "/UPDATE"]).status()?;
    if r.success() { Ok(()) } else { Err(std::io::Error::other(format!("the installer ended with {r}"))) }
}

/// `work` on a thread. Every step goes to `say`, the last one too. Setting the answer to true stops it.
pub fn start(install: bool, say: impl Fn(Step) + Send + 'static) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    std::thread::spawn(move || {
        let end = work(install, &s, &say);
        say(end);
    });
    stop
}

/// What is remembered in `update.txt`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Seconds since 1970.
    checked: u64,
    version: Option<Version>,
    /// The user has had a notification about this one.
    told: Option<Version>,
}

impl State {
    fn parse(text: &str) -> Self {
        let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim() == k).map_or("", |(_, v)| v.trim());
        Self { checked: get("checked").parse().unwrap_or(0), version: Version::parse(get("version")), told: Version::parse(get("told")) }
    }

    fn text(&self) -> String {
        let v = |v: Option<Version>| v.map(|v| v.to_string()).unwrap_or_default();
        format!("checked={}\nversion={}\ntold={}\n", self.checked, v(self.version), v(self.told))
    }

    fn file() -> PathBuf {
        log::dir().join("update.txt")
    }

    pub fn get() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn change(f: impl FnOnce(&mut Self)) {
        settings::alone(|| {
            let mut s = Self::get();
            f(&mut s);
            settings::save(&Self::file(), &s.text());
        });
    }

    /// Found earlier and still newer than what is running.
    pub fn waiting(&self) -> Option<Version> {
        self.version.filter(|v| *v > Version::ours())
    }

    /// A day has passed. A clock set back does not stop us for long.
    pub fn due(&self, now: u64) -> bool {
        now < self.checked || now - self.checked >= DAY
    }
}

/// Entry point of the short-lived process that looks once a day.
pub fn look() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    if let Err(e) = newest(&AtomicBool::new(false)) {
        log!("update: {e}");
        // Not again at every unlock while there is no internet.
        State::change(|s| s.checked = safety::now());
    }
    Ok(())
}

/// The version the user should hear about now. Only once each.
pub fn news() -> Option<Version> {
    let s = State::get();
    let v = s.waiting().filter(|v| s.told != Some(*v))?;
    State::change(|s| s.told = Some(v));
    Some(v)
}

/// Open one of our own pages in the browser.
pub fn browse(page: &str) {
    win::open(&format!("{HOME}{page}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::Mutex;

    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"; // of "abc"

    #[test]
    fn versions_compare_as_numbers() {
        let v = |s| Version::parse(s);
        assert!(v("0.10.0") > v("0.9.9") && v("1.0.0") > v("0.99.99"));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "+1.2.3", "1..2", "v1.2.3", "1.2.3-beta"] {
            assert_eq!(v(bad), None, "{bad}");
        }
        assert_eq!(Version::ours().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_list_names_the_installer() {
        let r = Release::parse(&format!("{SUM}  segue.exe\r\n{}  Segue-1.2.3-Setup.exe\r\n", SUM.to_uppercase())).unwrap();
        assert_eq!((r.version, r.sum.as_str(), r.file().as_str()), (Version([1, 2, 3]), SUM, "Segue-1.2.3-Setup.exe"));
        for bad in ["", "<html>", "abc  Segue-1.2.3-Setup.exe", &format!("{SUM}  Segue-..\\..\\x-Setup.exe"), &format!("{SUM}  Other-1.2.3-Setup.exe")] {
            assert_eq!(Release::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn remembers_and_tells_once() {
        let s = State { checked: 5, version: Some(Version([99, 0, 0])), told: None };
        assert_eq!(State::parse(&s.text()), s);
        assert_eq!((s.waiting(), State::default().waiting()), (Some(Version([99, 0, 0])), None));
        assert_eq!(State { version: Some(Version::ours()), ..s.clone() }.waiting(), None, "installed by now");
        assert!(!s.due(6) && s.due(5 + DAY) && s.due(4) && State::default().due(safety::now()));
        assert_eq!(State::parse("checked=soon\nversion=new"), State::default());
    }

    /// Serves these pages until the test ends. Counts what was asked for.
    fn serve(pages: Vec<(String, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (url, seen) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(vec![])));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let path = String::from_utf8_lossy(&b[..n]).split_whitespace().nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(path.clone());
                let (code, body) = pages.iter().find(|p| p.0 == path).map_or(("404 Not Found", &b""[..]), |p| ("200 OK", &p.1[..]));
                let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
            }
        });
        (url, seen)
    }

    /// One after the other in one test, because the address is in the environment.
    #[test]
    fn looks_loads_and_refuses_what_was_changed() {
        let _one = log::ONE.lock().unwrap_or_else(|e| e.into_inner());
        tidy();
        let go = |install, pages: Vec<(&str, Vec<u8>)>| {
            let (url, seen) = serve(pages.into_iter().map(|(p, b)| (p.to_string(), b)).collect());
            std::env::set_var("SEGUE_UPDATE_URL", url);
            let steps = Mutex::new(vec![]);
            let end = work(install, &AtomicBool::new(false), &|s| steps.lock().unwrap().push(s));
            let seen = seen.lock().unwrap().clone();
            (end, steps.into_inner().unwrap(), seen)
        };
        let (list, setup) = ("/releases/latest/download/SHA256SUMS.txt", "/releases/download/v99.1.2/Segue-99.1.2-Setup.exe");
        let new = |sum: &str| format!("{sum}  Segue-99.1.2-Setup.exe\n").into_bytes();

        assert_eq!(go(true, vec![]).0, Step::Newest, "nothing published yet");
        assert_eq!(go(true, vec![(list, format!("{SUM}  Segue-0.1.0-Setup.exe\n").into_bytes())]).0, Step::Newest, "never back to an older one");
        let (end, _, seen) = go(false, vec![(list, new(SUM))]);
        assert_eq!((end, seen), (Step::Found(Version([99, 1, 2])), vec![list.to_string()]), "looking loads nothing else");
        assert_eq!(State::get().waiting(), Some(Version([99, 1, 2])));
        assert_eq!((news(), news()), (Some(Version([99, 1, 2])), None));

        let (end, _, seen) = go(true, vec![(list, new(SUM)), (setup, b"abd".to_vec())]);
        assert_eq!((end, seen.len()), (Step::Failed(BAD_FILE), 2));
        let there = log::dir().join("Segue-99.1.2-Setup.exe");
        assert!(!there.exists(), "never written, let alone run");
        assert_eq!(go(true, vec![(list, new(SUM))]).0, Step::Failed(NO_NET));
        // The right sum, but not a program, so Windows will not start it.
        let (end, steps, _) = go(true, vec![(list, new(SUM)), (setup, b"abc".to_vec())]);
        assert_eq!(end, Step::Failed(BLOCKED));
        assert_eq!(steps, [Step::Loading(0), Step::Loading(100), Step::Installing]);
        assert_eq!(std::fs::read(&there).unwrap(), b"abc");
        tidy();
        assert!(!there.exists());

        std::env::set_var("SEGUE_UPDATE_URL", "http://127.0.0.1:9");
        assert_eq!(work(false, &AtomicBool::new(false), &|_| ()), Step::Failed(NO_NET));
        std::env::set_var("SEGUE_UPDATE_URL", "http://example.com");
        assert_eq!(home(), HOME, "only this PC may stand in");
        std::env::remove_var("SEGUE_UPDATE_URL");
        let _ = std::fs::remove_file(State::file());
    }

    /// The real page. Reads one small file.
    #[test]
    #[ignore = "goes online"]
    fn online() {
        let _one = log::ONE.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        println!("{:?}", newest(&AtomicBool::new(false)).unwrap());
        // Through GitHub's own redirect to another server.
        let r = get("https://github.com/cli/cli/releases/download/v2.60.0/gh_2.60.0_checksums.txt", &AtomicBool::new(false), |_| ()).unwrap().unwrap();
        assert!(r.len() > 1000);
        let _ = std::fs::remove_file(State::file());
    }
}
