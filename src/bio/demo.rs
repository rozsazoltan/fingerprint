use super::*;
use anyhow::{anyhow, ensure};
use std::{sync::Mutex, thread, time::Duration};

pub struct Demo {
    slots: Mutex<Vec<u8>>,
}

impl Demo {
    pub fn new() -> Self {
        Self {
            slots: Mutex::new(vec![2, 6, 8]),
        }
    }
    fn unit() -> Unit {
        Unit {
            id: 1,
            instance: "DEMO-READER".to_string(),
            description: "Virtual fingerprint reader".to_string(),
            manufacturer: "Demo".to_string(),
            model: "Simulation".to_string(),
            firmware: "1.0".to_string(),
        }
    }
    fn wait(control: &Control) -> Result<()> {
        for _ in 0..10 {
            control.check()?;
            thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    }
    fn check_unit(unit: &Unit) -> Result<()> {
        ensure!(*unit == Self::unit(), "Reader changed");
        Ok(())
    }
}

impl Backend for Demo {
    fn units(&self) -> Result<Vec<Unit>> {
        Ok(vec![Self::unit()])
    }
    fn slots(&self, unit: &Unit) -> Result<Vec<u8>> {
        Self::check_unit(unit)?;
        Ok(self
            .slots
            .lock()
            .map_err(|_| anyhow!("Demo lock poisoned"))?
            .clone())
    }
    fn identify(&self, control: &Control) -> Result<Identification> {
        control.report(Progress::Message(
            "DEMO: Simulating fingerprint capture...".into(),
        ));
        Self::wait(control)?;
        let slots = self.slots(&Self::unit())?;
        Ok(slots
            .first()
            .map_or(Identification::NoMatch, |&slot| Identification::Matched {
                unit: 1,
                slot,
            }))
    }
    fn enroll(&self, unit: &Unit, slot: u8, control: &Control) -> Result<Enrollment> {
        Self::check_unit(unit)?;
        validate_enroll(slot)?;
        ensure!(!self.slots(unit)?.contains(&slot), "Slot already enrolled");
        for accepted in 0..4 {
            control.report(Progress::Capture { accepted });
            Self::wait(control)?;
            if accepted == 1 {
                control.report(Progress::Rejected(7));
                Self::wait(control)?;
                control.report(Progress::Capture { accepted });
                Self::wait(control)?;
            }
        }
        control.check()?;
        control.report(Progress::Saving);
        let mut slots = self
            .slots
            .lock()
            .map_err(|_| anyhow!("Demo lock poisoned"))?;
        ensure!(!slots.contains(&slot), "Slot already enrolled");
        slots.push(slot);
        slots.sort_unstable();
        Ok(Enrollment::Created)
    }
    fn delete(&self, unit: &Unit, slot: u8) -> Result<()> {
        Self::check_unit(unit)?;
        validate_delete(slot)?;
        let mut slots = self
            .slots
            .lock()
            .map_err(|_| anyhow!("Demo lock poisoned"))?;
        let index = slots
            .iter()
            .position(|&s| s == slot)
            .ok_or_else(|| anyhow!("Slot not enrolled"))?;
        slots.remove(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deletion_only_removes_one() {
        let backend = Demo::new();
        let unit = Demo::unit();
        assert!(backend.delete(&unit, 255).is_err());
        backend.delete(&unit, 2).unwrap();
        assert_eq!(backend.slots(&unit).unwrap(), vec![6, 8]);
    }
    #[test]
    fn cancelled_enrollment_does_not_change_slots() {
        let backend = Demo::new();
        let control = Control::new(|_| {});
        control.cancel();
        assert!(backend.enroll(&Demo::unit(), 245, &control).is_err());
        assert_eq!(backend.slots(&Demo::unit()).unwrap(), vec![2, 6, 8]);
    }
}
