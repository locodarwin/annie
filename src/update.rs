//! Newer versions of annie: whether there is one, and putting it in this one's place. This
//! is all that annie ever asks of the network, and only if the user wants it to. The
//! system's own `curl` does the asking.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use gpui::{App, Global};

use crate::lang::say;
use crate::state;

const PLACE: &str = "https://github.com/locodarwin/annie/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const FILE: &str = match cfg!(windows) {
    true => "annie.exe",
    false => "annie-x86_64.AppImage",
};
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What every window shows of it.
#[derive(Clone, Default, PartialEq)]
pub enum News {
    #[default]
    None,
    Found(String),
    Getting(String),
}

impl Global for News {}

pub fn tell(news: News, cx: &mut App) {
    cx.set_global(news);
    cx.refresh_windows();
}

/// Where releases are. A build for trying things can look elsewhere.
fn place() -> String {
    let other = cfg!(debug_assertions).then(|| std::env::var("ANNIE_UPDATES").ok());
    other.flatten().unwrap_or(PLACE.to_owned())
}

pub fn page(version: &str) -> String {
    format!("{}/tag/v{version}", place())
}

fn curl(arguments: &[&str]) -> Result<String, String> {
    // By its whole path, so that no other curl is taken for it.
    let program = match std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        Some(root) => PathBuf::from(root).join(r"System32\curl.exe"),
        None => "curl".into(),
    };
    let mut command = Command::new(program);
    // Nothing of the user's own settings for curl.
    command.args(["-q", "-sS", "--connect-timeout", "15"]);
    if !cfg!(debug_assertions) {
        command.args(["--proto", "=https", "--proto-redir", "=https"]);
    }
    command.args(arguments);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    let out = command.output().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => say!("This needs curl, which isn't installed").to_owned(),
        _ => say!("curl can't be started: {error}", error),
    })?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => {
            let said = String::from_utf8_lossy(&out.stderr);
            let said = said.lines().next().unwrap_or("");
            Err(say!("New versions can't be looked up: {said}", said))
        }
    }
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// The version of the newest release, if it is newer than this one.
pub fn look() -> Result<Option<String>, String> {
    let newest = format!("{}/latest", place());
    // It leads to the page of a release, whose name ends in the version.
    let asked = ["--max-time", "30", "-I", "-o", NOWHERE, "-w"];
    let asked = [&asked[..], &["%{http_code} %{redirect_url}", &newest]].concat();
    let said = curl(&asked)?;
    let (code, to) = said.trim().split_once(' ').unwrap_or((said.trim(), ""));
    if !code.starts_with('3') {
        return Err(match code {
            "404" => say!("There are no releases of annie to be seen yet").into(),
            code => say!(
                "New versions can't be looked up: the answer was {code}",
                code
            ),
        });
    }
    let Some((_, version)) = to.rsplit_once("/tag/v") else {
        return Ok(None);
    };
    let newer = numbers(version) > numbers(VERSION);
    Ok(newer.then(|| version.to_owned()))
}

const NOWHERE: &str = match cfg!(windows) {
    true => "NUL",
    false => "/dev/null",
};

/// Whether it is time to look again, which is once a day. If so, that counts as done.
pub fn due() -> bool {
    let Some(mark) = state::folder().map(|f| f.join("looked-for-updates")) else {
        return false;
    };
    let last = std::fs::metadata(&mark).and_then(|m| m.modified()).ok();
    let since = last.and_then(|last| SystemTime::now().duration_since(last).ok());
    if since.is_some_and(|since| since < DAY) {
        return false;
    }
    let folder = mark.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder.is_ok() && std::fs::write(&mark, "").is_ok()
}

/// The file that annie is, if it is one that a release has too.
fn own_file() -> Option<PathBuf> {
    match cfg!(windows) {
        true => std::env::current_exe().ok(),
        // Installed by the system or built here, it isn't annie's to replace.
        false => std::env::var_os("APPIMAGE").map(PathBuf::from),
    }
}

pub fn is_able() -> bool {
    own_file().is_some()
}

fn beside(file: &Path, ending: &str) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(format!(".{name}.{ending}"))
}

/// Gets that version and puts it in this one's place. This one runs on until it ends.
pub fn take(version: &str) -> Result<(), String> {
    let own = own_file().ok_or(say!("This annie isn't one that can replace itself"))?;
    let (new, old) = (beside(&own, "new"), beside(&own, "old"));
    let done = (|| {
        let from = format!("{}/download/v{version}", place());
        let sums = curl(&["-fL", "--max-time", "60", &format!("{from}/SHA256SUMS")])?;
        let sum = sums.lines().find_map(|line| {
            let (sum, name) = line.split_once(char::is_whitespace)?;
            (name.trim_start_matches([' ', '*']) == FILE).then_some(sum)
        });
        let sum = sum.ok_or(say!("The release doesn't say what its file has to be like"))?;
        let to = new.to_string_lossy();
        let file = format!("{from}/{FILE}");
        curl(&["-fL", "--max-time", "900", "-o", &to, &file])?;
        let failed = |e: std::io::Error| say!("The new version can't be put in place: {e}", e);
        let data = std::fs::read(&new).map_err(failed)?;
        if hash(&data) != sum.to_lowercase() {
            return Err(
                say!("What came isn't what the release has. Nothing was changed").to_owned(),
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&new, mode).map_err(failed)?;
        }
        // Windows lets a program that runs be renamed, but not replaced.
        if cfg!(windows) {
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&own, &old).map_err(failed)?;
        }
        std::fs::rename(&new, &own).map_err(|error| {
            if cfg!(windows) {
                let _ = std::fs::rename(&old, &own);
            }
            failed(error)
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Removes the version from before the last update, which could not go while it ran.
pub fn tidy() {
    if cfg!(windows)
        && let Some(own) = own_file()
    {
        let _ = std::fs::remove_file(beside(&own, "old"));
    }
}

/// SHA-256, in letters.
fn hash(data: &[u8]) -> String {
    // The first bits of the roots of the first primes, as the standard has them.
    fn root(prime: u32, power: f64) -> u32 {
        let root = (prime as f64).powf(power);
        ((root - root.floor()) * 4_294_967_296.) as u32
    }
    let primes: Vec<u32> = (2u32..)
        .filter(|n| (2..*n).take_while(|d| d * d <= *n).all(|d| n % d != 0))
        .take(64)
        .collect();
    let keys: Vec<u32> = primes.iter().map(|p| root(*p, 1. / 3.)).collect();
    let mut state: Vec<u32> = primes[..8].iter().map(|p| root(*p, 0.5)).collect();
    let whole = data.len() / 64 * 64;
    let mut rest = data[whole..].to_vec();
    rest.push(0x80);
    while rest.len() % 64 != 56 {
        rest.push(0);
    }
    rest.extend((data.len() as u64 * 8).to_be_bytes());
    for block in data[..whole].chunks(64).chain(rest.chunks(64)) {
        let mut w = [0u32; 64];
        for (w, bytes) in w.iter_mut().zip(block.chunks(4)) {
            *w = bytes.iter().fold(0, |all, b| all << 8 | *b as u32);
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w[i] = w[i - 16]
                .wrapping_add(a)
                .wrapping_add(w[i - 7])
                .wrapping_add(b);
        }
        let mut s: [u32; 8] = std::array::from_fn(|i| state[i]);
        for i in 0..64 {
            let e = s[4].rotate_right(6) ^ s[4].rotate_right(11) ^ s[4].rotate_right(25);
            let choice = (s[4] & s[5]) ^ (!s[4] & s[6]);
            let one = s[7]
                .wrapping_add(e)
                .wrapping_add(choice)
                .wrapping_add(keys[i])
                .wrapping_add(w[i]);
            let a = s[0].rotate_right(2) ^ s[0].rotate_right(13) ^ s[0].rotate_right(22);
            let most = (s[0] & s[1]) ^ (s[0] & s[2]) ^ (s[1] & s[2]);
            s.rotate_right(1);
            s[4] = s[4].wrapping_add(one);
            s[0] = one.wrapping_add(a.wrapping_add(most));
        }
        for (all, s) in state.iter_mut().zip(s) {
            *all = all.wrapping_add(s);
        }
    }
    state.iter().map(|part| format!("{part:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_hash() {
        let known = [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ];
        for (text, sum) in known {
            assert_eq!(hash(text.as_bytes()), sum);
        }
        assert!(numbers("0.10.0") > numbers("0.9.12") && numbers("1.0").is_none());
    }
}
