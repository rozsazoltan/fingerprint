use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    thread::{self, JoinHandle},
};
use tempfile::NamedTempFile;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/rozsazoltan/fingerprint/releases/latest";
const ASSET: &str = "fingerprint-windows-x64.exe";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn version(value: &str) -> Option<[u32; 3]> {
    let mut parts = value.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if part != n.to_string() {
            return None;
        }
    }
    (parts.next().is_none()
        && (1000..=9999).contains(&numbers[0])
        && (1..=12).contains(&numbers[1]))
    .then_some(numbers)
}

fn newer(tag: &str) -> Result<bool> {
    let remote = tag
        .strip_prefix('v')
        .and_then(version)
        .context("Invalid tag")?;
    Ok(remote > version(VERSION).context("Invalid app version")?)
}

fn offer(data: &[u8]) -> Result<Option<String>> {
    let release: Release = serde_json::from_slice(data)?;
    if !newer(&release.tag_name)? {
        return Ok(None);
    }
    for name in [ASSET.to_owned(), format!("{ASSET}.sha256")] {
        ensure!(
            release.assets.iter().any(|a| a.name == name),
            "Missing asset"
        );
    }
    Ok(Some(release.tag_name))
}

#[cfg(windows)]
fn today() -> String {
    let mut time = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: GetLocalTime writes one initialized SYSTEMTIME to this valid buffer.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    format!("{}-{}-{}", time.wYear, time.wMonth, time.wDay)
}

// Claim the day before contacting GitHub, even if the request later fails.
fn claim(dir: &Path, day: &str) -> Result<bool> {
    fs::create_dir_all(dir)?;
    let mut file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("update-day"))?;
    file.try_lock()?;
    let mut previous = String::new();
    file.read_to_string(&mut previous)?;
    if previous == day {
        return Ok(false);
    }
    file.set_len(0)?;
    std::io::Seek::rewind(&mut file)?;
    file.write_all(day.as_bytes())?;
    file.sync_all()?;
    Ok(true)
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    #[cfg(windows)]
    let mut curl = {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").context("Missing Windows directory")?;
        let mut cmd = Command::new(PathBuf::from(root).join("System32/curl.exe"));
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        cmd
    };
    #[cfg(not(windows))]
    let mut curl = Command::new("curl");
    let output = curl
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "10",
            "--max-time",
            if url == LATEST { "20" } else { "180" },
            "--max-filesize",
            &limit.to_string(),
            "--user-agent",
            concat!("fingerprint/", env!("CARGO_PKG_VERSION")),
            url,
        ])
        .output()?;
    ensure!(
        output.status.success() && output.stdout.len() as u64 <= limit,
        "Download failed"
    );
    Ok(output.stdout)
}

fn verify(data: &[u8], checksum: &[u8]) -> Result<()> {
    let expected = format!("{:x}  {ASSET}", Sha256::digest(data));
    ensure!(
        std::str::from_utf8(checksum)?.trim_end() == expected,
        "Checksum mismatch"
    );
    Ok(())
}

fn download(tag: &str) -> Result<NamedTempFile> {
    ensure!(newer(tag)?, "Invalid update");
    let url = format!("https://github.com/rozsazoltan/fingerprint/releases/download/{tag}/{ASSET}");
    let exe = std::env::current_exe()?;
    let mut staged = NamedTempFile::new_in(exe.parent().context("Missing app directory")?)?;
    let checksum = fetch(&format!("{url}.sha256"), 1024)?;
    let data = fetch(&url, 128 * 1024 * 1024)?;
    verify(&data, &checksum)?;
    staged.write_all(&data)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn replace(
    exe: &Path,
    staged: NamedTempFile,
    launch: impl FnOnce() -> std::io::Result<()>,
) -> Result<()> {
    // Windows allows renaming a running executable, but not overwriting it.
    let backup = tempfile::Builder::new()
        .prefix("fingerprint-backup-")
        .tempdir_in(exe.parent().context("Missing app directory")?)?;
    let old = backup.path().join("fingerprint.exe");
    fs::rename(exe, &old)?;
    // Never let temporary directory cleanup remove the only working copy.
    let dir = backup.keep();
    if let Err(error) = staged.into_temp_path().persist_noclobber(exe) {
        if !exe.try_exists()? {
            fs::rename(&old, exe)?;
            let _ = fs::remove_dir(dir);
        }
        return Err(error.error.into());
    }
    if let Err(error) = launch() {
        fs::rename(&old, exe)?;
        let _ = fs::remove_dir(dir);
        return Err(error.into());
    }
    Ok(())
}

enum Outcome {
    Checked(Option<String>),
    Downloaded(NamedTempFile),
}

pub struct Updates {
    remaining: u8,
    message: String,
    tag: Option<String>,
    worker: Option<JoinHandle<Result<Outcome>>>,
    ready: Option<NamedTempFile>,
    dir: Option<PathBuf>,
}

impl Updates {
    pub fn new(demo: bool) -> Self {
        let mut state = Self {
            remaining: 2,
            message: format!("v{VERSION}"),
            tag: None,
            worker: None,
            ready: None,
            dir: None,
        };
        #[cfg(windows)]
        if !demo && cfg!(target_arch = "x86_64") {
            if let Some(base) = std::env::var_os("LOCALAPPDATA") {
                let dir = PathBuf::from(base).join("fingerprint");
                state.tag = fs::read_to_string(dir.join("update-tag"))
                    .ok()
                    .filter(|tag| newer(tag).unwrap_or(false));
                let auto = claim(&dir, &today());
                state.dir = Some(dir);
                match auto {
                    Ok(true) => state.start_check(),
                    Ok(false) => (),
                    Err(_) => state.message = "Automatic check skipped".into(),
                }
            }
        }
        if demo {
            state.message = "Demo · offline".into();
        }
        state
    }

    pub fn status(&self) -> String {
        match &self.tag {
            Some(tag) => format!("{tag} available · {}", self.message),
            None => self.message.clone(),
        }
    }

    pub fn remaining(&self) -> u8 {
        self.remaining
    }
    pub fn working(&self) -> bool {
        self.worker.is_some() || self.ready.is_some()
    }
    pub fn available(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    fn start_check(&mut self) {
        self.message = "Checking…".into();
        self.worker = Some(thread::spawn(|| {
            Ok(Outcome::Checked(offer(&fetch(LATEST, 1024 * 1024)?)?))
        }));
    }

    pub fn check(&mut self) {
        if self.working() || self.remaining == 0 {
            return;
        }
        self.remaining -= 1;
        if self.dir.is_some() {
            self.start_check();
        } else {
            self.message = "Offline".into();
        }
    }

    pub fn install(&mut self) {
        if self.working() {
            return;
        }
        if let Some(tag) = self.tag.clone() {
            self.message = "Downloading…".into();
            self.worker = Some(thread::spawn(move || {
                download(&tag).map(Outcome::Downloaded)
            }));
        }
    }

    pub fn poll(&mut self, idle: bool) -> bool {
        let finished = self.worker.as_ref().is_some_and(|job| job.is_finished());
        if finished {
            match self.worker.take().unwrap().join().ok().and_then(Result::ok) {
                Some(Outcome::Checked(tag)) => {
                    self.tag = tag;
                    if let Some(dir) = &self.dir {
                        let _ = fs::write(
                            dir.join("update-tag"),
                            self.tag.as_deref().unwrap_or_default(),
                        );
                    }
                    self.message = if self.tag.is_some() {
                        format!("v{VERSION}")
                    } else {
                        format!("v{VERSION} · Up to date")
                    };
                }
                Some(Outcome::Downloaded(file)) => {
                    self.ready = Some(file);
                    self.message = "Waiting for reader…".into();
                }
                None => self.message = "Update request failed".into(),
            }
        }
        if idle {
            if let Some(file) = self.ready.take() {
                let result = std::env::current_exe()
                    .map_err(anyhow::Error::from)
                    .and_then(|exe| replace(&exe, file, || Command::new(&exe).spawn().map(|_| ())));
                if result.is_ok() {
                    std::process::exit(0);
                }
                self.message = "Install failed".into();
                return true;
            }
        }
        finished
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_claim_per_local_day_even_after_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(claim(dir.path(), "2026-12-31")?);
        // No API response is needed to consume the automatic attempt.
        assert!(!claim(dir.path(), "2026-12-31")?);
        assert!(claim(dir.path(), "2027-1-1")?);
        assert!(!claim(dir.path(), "2027-1-1")?);
        Ok(())
    }

    #[test]
    fn manual_quota_resets_only_on_launch() {
        let mut updates = Updates::new(true);
        updates.worker = Some(thread::spawn(|| anyhow::bail!("offline")));
        updates.check();
        assert_eq!(updates.remaining(), 2);
        while !updates.poll(true) {
            thread::yield_now();
        }
        assert_eq!(updates.remaining(), 2);
        updates.check();
        assert_eq!(updates.remaining(), 1);
        updates.check();
        updates.check();
        assert_eq!(updates.remaining(), 0);
        assert_eq!(Updates::new(true).remaining(), 2);
    }

    #[test]
    fn only_new_complete_releases_are_offered() -> Result<()> {
        assert!(version("2026.10.0") > version("2026.9.9"));
        assert!(version("2026.1.10") > version("2026.1.9"));
        assert!(!newer(&format!("v{VERSION}"))?);
        assert!(!newer("v2000.1.0")?);
        for tag in ["v2027.13.0", "v2027.1.1-beta", "v2027.1.0/other", "bad"] {
            assert!(newer(tag).is_err());
        }
        let release = br#"{"tag_name":"v9999.1.0","assets":[{"name":"fingerprint-windows-x64.exe"},{"name":"fingerprint-windows-x64.exe.sha256"}]}"#;
        assert_eq!(offer(release)?.as_deref(), Some("v9999.1.0"));
        assert!(offer(br#"{"tag_name":"v9999.1.0","assets":[]}"#).is_err());
        Ok(())
    }

    #[test]
    fn rejects_corruption_and_wrong_filename() {
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let checksum = format!("{hash}  {ASSET}\r\n");
        assert!(verify(b"abc", checksum.as_bytes()).is_ok());
        assert!(verify(b"bad", checksum.as_bytes()).is_err());
        assert!(verify(b"abc", format!("{hash}  wrong.exe").as_bytes()).is_err());
    }

    #[test]
    #[cfg(windows)]
    fn replace_running_copy_and_launch_new_exe() -> Result<()> {
        use std::process::Stdio;
        const CHILD: &str = "FINGERPRINT_TEST_WAIT_FOR_EOF";
        if std::env::var_os(CHILD).is_some() {
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("running copy.exe");
        fs::copy(std::env::current_exe()?, &exe)?;
        let staged = NamedTempFile::new_in(dir.path())?;
        fs::copy(&exe, staged.path())?;
        let mut running = Command::new(&exe)
            .args([
                "--exact",
                "update::tests::replace_running_copy_and_launch_new_exe",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let result = replace(&exe, staged, || {
            assert!(Command::new(&exe).arg("--list").output()?.status.success());
            Ok(())
        });
        assert!(running.try_wait()?.is_none());
        assert!(running.wait()?.success());
        result
    }

    #[test]
    fn replace_restores_original_on_launch_error() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("portable app.exe");
        fs::write(&exe, b"old")?;
        let mut staged = NamedTempFile::new_in(dir.path())?;
        staged.write_all(b"new")?;
        let result = replace(&exe, staged, || {
            assert_eq!(fs::read(&exe)?, b"new");
            Err(std::io::Error::other("launch failed"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(exe)?, b"old");
        Ok(())
    }
}
