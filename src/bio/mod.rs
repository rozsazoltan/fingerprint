use anyhow::{bail, Result};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

mod demo;
pub use demo::Demo;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::WindowsBio;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unit {
    pub id: u32,
    pub instance: String,
    pub description: String,
    pub manufacturer: String,
    pub model: String,
    pub firmware: String,
}

impl Unit {
    pub fn title(&self) -> String {
        if self.description.is_empty() {
            if self.model.is_empty() {
                format!("Reader {}", self.id)
            } else {
                self.model.clone()
            }
        } else {
            self.description.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identification {
    Matched { unit: u32, slot: u8 },
    NoMatch,
    BadCapture(u32),
    OtherAccount,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Enrollment {
    Created,
    Existing,
}

pub enum Progress {
    Message(String),
    Capture { accepted: usize },
    Rejected(u32),
    Saving,
}

#[derive(Clone)]
pub struct Control {
    cancel: Arc<AtomicBool>,
    progress: Arc<dyn Fn(Progress) + Send + Sync>,
}

impl Control {
    pub fn new(progress: impl Fn(Progress) + Send + Sync + 'static) -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(progress),
        }
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.cancelled() {
            bail!("Operation cancelled");
        }
        Ok(())
    }
    pub fn report(&self, progress: Progress) {
        (self.progress)(progress);
    }
}

pub trait Backend: Send + Sync {
    fn units(&self) -> Result<Vec<Unit>>;
    fn slots(&self, unit: &Unit) -> Result<Vec<u8>>;
    fn identify(&self, control: &Control) -> Result<Identification>;
    fn enroll(&self, unit: &Unit, slot: u8, control: &Control) -> Result<Enrollment>;
    fn delete(&self, unit: &Unit, slot: u8) -> Result<()>;
}

// WINBIO_FINGER_UNSPECIFIED_POS_01 through _10: Add does not ask which finger is scanned.
pub const ENROLLABLE: std::ops::RangeInclusive<u8> = 245..=254;

pub fn reject_hint(code: u32) -> &'static str {
    match code {
        1 => "too high",
        2 => "too low",
        3 => "too far left",
        4 => "too far right",
        5 => "too fast",
        6 => "too slow",
        7 => "poor quality",
        8 => "skewed",
        9 => "too short",
        10 => "merge failure",
        _ => "unknown reason",
    }
}

pub fn validate_delete(slot: u8) -> Result<()> {
    // Never pass NO_INFORMATION or ANY to WinBioDeleteTemplate.
    if slot == 0 || slot == 255 {
        bail!("Unsafe or non-addressable subtype: {slot}");
    }
    Ok(())
}

pub fn validate_enroll(slot: u8) -> Result<()> {
    if !ENROLLABLE.contains(&slot) {
        bail!("Enrollment requires a finger slot from 245 to 254");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_wildcards() {
        assert!(validate_delete(0).is_err());
        assert!(validate_delete(255).is_err());
        assert!(validate_delete(2).is_ok());
    }
    #[test]
    fn enrollment_uses_unspecified_finger_positions() {
        assert!(validate_enroll(1).is_err());
        assert!(validate_enroll(244).is_err());
        assert!(validate_enroll(245).is_ok());
        assert!(validate_enroll(254).is_ok());
        assert!(validate_enroll(255).is_err());
    }
}
