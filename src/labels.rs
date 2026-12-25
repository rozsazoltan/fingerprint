use crate::bio::Unit;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
struct Data {
    labels: BTreeMap<String, BTreeMap<u8, String>>,
}

pub struct Labels {
    path: Option<PathBuf>,
    data: Data,
}

impl Labels {
    pub fn open(demo: bool) -> Result<Self> {
        if demo {
            let mut data = Data::default();
            data.labels.insert(
                "DEMO-READER".into(),
                [(2, "Right index".into()), (6, "Left thumb".into())]
                    .into_iter()
                    .collect(),
            );
            return Ok(Self { path: None, data });
        }
        let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not available")?;
        let path = PathBuf::from(base).join("fingerprint").join("labels.json");
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .context("Cannot parse labels.json; file not overwritten")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e).context("Cannot read labels.json"),
        };
        Ok(Self {
            path: Some(path),
            data,
        })
    }

    pub fn get(&self, unit: &Unit, slot: u8) -> Option<&str> {
        self.data
            .labels
            .get(&unit.instance)?
            .get(&slot)
            .map(|s| s.as_str())
    }

    pub fn name(&self, unit: &Unit, slot: u8) -> String {
        self.get(unit, slot)
            .map(safe_label)
            .unwrap_or_else(|| format!("Slot {slot}"))
    }

    pub fn set(&mut self, unit: &Unit, slot: u8, label: &str) -> Result<()> {
        ensure!(
            !unit.instance.is_empty(),
            "Reader has no stable device instance ID; labels unavailable"
        );
        let label = label.trim();
        ensure!(
            label.chars().count() <= 80 && !label.chars().any(|c| c.is_control()),
            "Label must contain at most 80 printable characters"
        );
        let mut data = self.data.clone();
        let labels = data.labels.entry(unit.instance.clone()).or_default();
        if label.is_empty() {
            labels.remove(&slot);
        } else {
            labels.insert(slot, label.to_string());
        }
        if let Some(path) = self.path.as_ref() {
            let parent = path.parent().context("Invalid label file path")?;
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer_pretty(&mut file, &data)?;
            file.write_all(b"\n")?;
            file.as_file().sync_all()?;
            file.persist(path).context("Cannot save labels.json")?;
        }
        self.data = data;
        Ok(())
    }

    pub fn remove(&mut self, unit: &Unit, slot: u8) -> Result<()> {
        if self.get(unit, slot).is_some() {
            self.set(unit, slot, "")?;
        }
        Ok(())
    }
}

fn safe_label(label: &str) -> String {
    label.chars().filter(|c| !c.is_control()).take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unit() -> Unit {
        Unit {
            id: 1,
            instance: "DEMO-READER".into(),
            description: "".into(),
            manufacturer: "".into(),
            model: "".into(),
            firmware: "".into(),
        }
    }
    #[test]
    fn rename_and_clear_without_os() {
        let mut labels = Labels::open(true).unwrap();
        let u = unit();
        labels.set(&u, 2, "Work finger").unwrap();
        assert_eq!(labels.name(&u, 2), "Work finger");
        assert!(labels.set(&u, 2, "\x1b[2J").is_err());
        labels.remove(&u, 2).unwrap();
        assert_eq!(labels.name(&u, 2), "Slot 2");
    }
}
