use crate::{
    bio::{Backend, Control, Enrollment, Identification, Progress, Unit, ENROLLABLE},
    labels::Labels,
};
use std::{
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
struct Reader {
    unit: Unit,
    slots: Result<Vec<u8>, String>,
}

enum EnrollStatus {
    Added(u8),
    Existing,
    Failed(String),
}

enum Message {
    Progress(Progress),
    Refresh(Result<Vec<Reader>, String>),
    Enroll {
        unit: Unit,
        name: String,
        status: EnrollStatus,
        readers: Option<Result<Vec<Reader>, String>>,
    },
    Identified {
        result: Result<Identification, String>,
        readers: Option<Result<Vec<Reader>, String>>,
        finished: bool,
    },
    Deleted {
        unit: Unit,
        slot: u8,
        result: Result<(), String>,
        readers: Result<Vec<Reader>, String>,
    },
}

pub struct EnrollmentView {
    pub accepted: usize,
    pub previous_percent: usize,
    pub rejected: bool,
    pub saving: bool,
    pub saved: bool,
    pub changed: Instant,
}

impl EnrollmentView {
    pub fn percent(&self) -> usize {
        if self.saved {
            return 100;
        }
        // WinBio gives no target. Each accepted scan closes a quarter of the remaining gap.
        let remaining = 100.0 * 0.75_f64.powf(self.accepted as f64);
        (100 - remaining.round() as usize).min(99)
    }
}

struct Job {
    worker: Control,
    enrollment: Option<EnrollmentView>,
}

pub struct App {
    pub readers: Vec<String>,
    pub selected: usize,
    pub prints: Vec<(u8, String)>,
    pub matched: Option<u8>,
    pub status: String,
    pub progress: String,
    pub busy: bool,
    pub cancellable: bool,
    pub demo: bool,
    pub updates: crate::update::Updates,

    backend: Arc<dyn Backend>,
    labels: Option<Arc<Mutex<Labels>>>,
    labels_error: Option<String>,
    data: Vec<Reader>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    control: Option<Job>,
}

impl App {
    pub fn new() -> Self {
        let demo = std::env::var("FINGERPRINT_DEMO").is_ok_and(|value| value == "1");
        let backend: Arc<dyn Backend> = if demo {
            Arc::new(crate::bio::Demo::new())
        } else {
            #[cfg(windows)]
            {
                Arc::new(crate::bio::WindowsBio::new())
            }
            #[cfg(not(windows))]
            {
                Arc::new(crate::bio::Demo::new())
            }
        };
        let (labels, labels_error) = match Labels::open(demo) {
            Ok(labels) => (Some(Arc::new(Mutex::new(labels))), None),
            Err(error) => (
                None,
                Some(format!(
                    "Saved names unavailable: {error:#}. Prints are shown by slot number."
                )),
            ),
        };
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            readers: vec![],
            selected: 0,
            prints: vec![],
            matched: None,
            status: String::new(),
            progress: String::new(),
            busy: false,
            cancellable: false,
            demo,
            updates: crate::update::Updates::new(demo),
            backend,
            labels,
            labels_error,
            data: vec![],
            tx,
            rx,
            control: None,
        };
        let loaded = load_readers(app.backend.as_ref());
        let refresh_error = app.install(loaded).err();
        app.status = match (app.labels_error.clone(), refresh_error) {
            (Some(label), Some(error)) => format!("{label} {error}"),
            (Some(error), None) | (None, Some(error)) => error,
            (None, None) => app.reader_summary(),
        };
        app
    }

    pub fn enrollment(&self) -> Option<&EnrollmentView> {
        self.control.as_ref()?.enrollment.as_ref()
    }

    /// Drain completed backend events and progress messages. Returns true when repaint is needed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if self
            .enrollment()
            .is_some_and(|view| view.saved && view.changed.elapsed() >= Duration::from_millis(1200))
        {
            self.control = None;
            changed = true;
        }
        while let Ok(message) = self.rx.try_recv() {
            changed = true;
            self.handle(message);
        }
        let idle = !self.busy && self.enrollment().is_none();
        self.updates.poll(idle) || changed
    }

    pub fn select(&mut self, reader: usize) {
        if reader < self.data.len() && reader != self.selected {
            self.selected = reader;
            self.matched = None;
            self.rebuild_prints();
        }
    }

    pub fn refresh(&mut self) {
        if self.busy {
            self.status = "Please wait for the current operation to finish.".into();
            return;
        }
        let _control = self.begin_job(false);
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        self.status = "Loading readers…".into();
        thread::spawn(move || {
            let result = load_readers(backend.as_ref());
            let _ = tx.send(Message::Refresh(result));
        });
    }

    pub fn test(&mut self, continuous: bool) {
        if self.busy {
            self.status = "Please wait for the current operation to finish.".into();
            return;
        }
        let control = self.begin_job(true).expect("new job control");
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        self.matched = None;
        self.status = if continuous {
            "Touch a reader for each test. Select Cancel to stop.".into()
        } else {
            "Touch a reader to test your fingerprint.".into()
        };
        thread::spawn(move || loop {
            if let Err(error) = control.check() {
                let _ = tx.send(Message::Identified {
                    result: Err(format!("{error:#}")),
                    readers: None,
                    finished: true,
                });
                break;
            }
            let result = backend
                .identify(&control)
                .map_err(|error| format!("{error:#}"));
            let is_match = matches!(result, Ok(Identification::Matched { .. }));
            let readers = is_match.then(|| load_readers(backend.as_ref()));
            let finished = !continuous || result.is_err();
            let _ = tx.send(Message::Identified {
                result,
                readers,
                finished,
            });
            if finished {
                break;
            }
            if let Err(error) = pause(&control, 400) {
                let _ = tx.send(Message::Identified {
                    result: Err(format!("{error:#}")),
                    readers: None,
                    finished: true,
                });
                break;
            }
        });
    }

    pub fn cancel(&mut self) {
        if self.busy && self.cancellable {
            if let Some(control) = &self.control {
                control.worker.cancel();
                self.progress.clear();
                self.status = "Cancelling…".into();
            }
        }
    }

    pub fn add(&mut self, input: String) {
        if self.busy {
            self.status = "Please wait for the current operation to finish.".into();
            return;
        }
        let name = input.trim().to_string();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(|c| c.is_control()) {
            self.status = "Enter a name with 1–80 printable characters.".into();
            return;
        }
        let Some(reader) = self.data.get(self.selected).cloned() else {
            self.status = "Select a reader first.".into();
            return;
        };
        let existing = match &reader.slots {
            Ok(slots) => slots.clone(),
            Err(error) => {
                self.status = format!("Cannot read enrolled slots: {error}");
                return;
            }
        };
        if existing
            .iter()
            .any(|&slot| self.label_name(&reader.unit, slot).to_lowercase() == name.to_lowercase())
        {
            self.status = "That name is already in use on this reader.".into();
            return;
        }
        let Some(slot) = ENROLLABLE.into_iter().find(|slot| !existing.contains(slot)) else {
            self.status = "No free fingerprint slots on this reader.".into();
            return;
        };
        if self.labels.is_none() {
            self.status = self
                .labels_error
                .clone()
                .unwrap_or_else(|| "Saved names are unavailable.".into());
            return;
        }
        if reader.unit.instance.is_empty() {
            self.status =
                "This reader has no stable device ID, so a local name cannot be stored.".into();
            return;
        }
        let control = self.begin_job(true).expect("new job control");
        if let Some(job) = &mut self.control {
            job.enrollment = Some(EnrollmentView {
                accepted: 0,
                previous_percent: 0,
                rejected: false,
                saving: false,
                saved: false,
                changed: Instant::now(),
            });
        }
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let unit = reader.unit.clone();
        self.status = format!("Preparing to enroll {name}…");
        thread::spawn(move || {
            let (status, readers) =
                enroll(backend.as_ref(), &unit, slot, &existing, &name, &control);
            let _ = tx.send(Message::Enroll {
                unit,
                name,
                status,
                readers,
            });
        });
    }

    fn enrolled_unit(&mut self, slot: u8) -> Option<Unit> {
        if self.busy {
            self.status = "Please wait for the current operation to finish.".into();
            return None;
        }
        let Some(reader) = self.data.get(self.selected) else {
            self.status = "Select a reader first.".into();
            return None;
        };
        if !reader
            .slots
            .as_ref()
            .is_ok_and(|slots| slots.contains(&slot))
        {
            self.status = format!("Slot {slot} is not enrolled on this reader.");
            return None;
        }
        Some(reader.unit.clone())
    }

    pub fn rename(&mut self, slot: u8, input: String) {
        let Some(unit) = self.enrolled_unit(slot) else {
            return;
        };
        let trimmed = input.trim();
        match self.set_label(&unit, slot, trimmed) {
            Ok(()) => {
                self.rebuild_prints();
                self.status = if trimmed.is_empty() {
                    format!("Local label reset to Slot {slot}.")
                } else {
                    format!("Renamed slot {slot} to {trimmed}.")
                };
            }
            Err(error) => self.status = error,
        }
    }

    pub fn delete(&mut self, slot: u8) {
        let Some(unit) = self.enrolled_unit(slot) else {
            return;
        };
        if let Err(error) = crate::bio::validate_delete(slot) {
            self.status = format!("{error:#}");
            return;
        }
        let _control = self.begin_job(false);
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        self.status = format!("Deleting slot {slot} from Windows…");
        thread::spawn(move || {
            let result = backend
                .delete(&unit, slot)
                .map_err(|error| format!("{error:#}"));
            let readers = load_readers(backend.as_ref());
            let _ = tx.send(Message::Deleted {
                unit,
                slot,
                result,
                readers,
            });
        });
    }

    fn begin_job(&mut self, cancellable: bool) -> Option<Control> {
        if self.busy {
            return None;
        }
        let tx = self.tx.clone();
        let control = Control::new(move |message| {
            let _ = tx.send(Message::Progress(message));
        });
        self.control = Some(Job {
            worker: control.clone(),
            enrollment: None,
        });
        self.busy = true;
        self.cancellable = cancellable;
        self.progress.clear();
        Some(control)
    }

    fn finish_job(&mut self) {
        self.busy = false;
        self.cancellable = false;
        self.control = None;
        self.progress.clear();
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Progress(event) => {
                let Some(job) = &mut self.control else { return };
                if job.worker.cancelled() || !self.busy {
                    return;
                }
                if let Some(view) = &mut job.enrollment {
                    view.previous_percent = view.percent();
                    view.changed = Instant::now();
                    view.rejected = matches!(event, Progress::Rejected(_));
                }
                self.progress = match (event, &mut job.enrollment) {
                    (Progress::Message(message), _) => message,
                    (Progress::Capture { accepted }, Some(view)) => {
                        view.accepted = accepted;
                        if accepted == 0 {
                            "Touch the reader, then lift your finger.".into()
                        } else {
                            "Lift your finger and touch the reader again.".into()
                        }
                    }
                    (Progress::Rejected(code), Some(_)) => {
                        format!(
                            "Scan rejected: {} ({code}). Lift your finger and try again.",
                            crate::bio::reject_hint(code)
                        )
                    }
                    (Progress::Saving, Some(view)) => {
                        view.accepted += 1;
                        view.saving = true;
                        self.cancellable = false;
                        "Saving fingerprint in Windows…".into()
                    }
                    (_, None) => return,
                };
            }
            Message::Refresh(result) => {
                self.finish_job();
                self.status = match self.install(result) {
                    Ok(()) => self.reader_summary(),
                    Err(error) => error,
                };
            }
            Message::Enroll {
                unit,
                name,
                status,
                readers,
            } => {
                let mut job = self.control.take();
                self.finish_job();
                let refresh_error = readers.and_then(|result| self.install(result).err());
                let status = match status {
                    EnrollStatus::Added(saved) => {
                        let label_result = self.set_label(&unit, saved, &name);
                        if let Some(index) = self.data.iter().position(|reader| reader.unit == unit)
                        {
                            self.selected = index;
                        }
                        self.rebuild_prints();
                        if let Some(view) = job.as_mut().and_then(|job| job.enrollment.as_mut()) {
                            view.previous_percent = view.percent();
                            view.saving = false;
                            view.saved = true;
                            view.changed = Instant::now();
                        }
                        match label_result {
                            Ok(()) => {
                                self.control = job;
                                format!("Added {name} (slot {saved}).")
                            }
                            Err(error) => format!(
                                "Fingerprint saved to slot {saved}, but naming failed: {error}"
                            ),
                        }
                    }
                    EnrollStatus::Existing => {
                        "Windows already has this fingerprint; no new entry or label was created."
                            .into()
                    }
                    EnrollStatus::Failed(error) if error.contains("Operation cancelled") => {
                        "Enrollment cancelled.".into()
                    }
                    EnrollStatus::Failed(error) => error,
                };
                self.report_result(status, refresh_error);
            }
            Message::Identified {
                result,
                readers,
                finished,
            } => {
                if finished {
                    self.finish_job();
                }
                let refresh_error = readers.and_then(|result| self.install(result).err());
                let status = match result {
                    Ok(Identification::Matched { unit, slot }) => {
                        if let Some(index) =
                            self.data.iter().position(|reader| reader.unit.id == unit)
                        {
                            let found = self.data[index].unit.clone();
                            let name = self.label_name(&found, slot);
                            self.selected = index;
                            self.matched = Some(slot);
                            self.rebuild_prints();
                            if name == format!("Slot {slot}") {
                                format!("Identified: {name}")
                            } else {
                                format!("Identified: {name} (slot {slot})")
                            }
                        } else {
                            self.matched = None;
                            format!("Finger detected, but its reader #{unit} is missing from the list. Refresh and try again.")
                        }
                    }
                    Ok(Identification::NoMatch) => {
                        self.matched = None;
                        "Finger detected, but it is not saved on this reader.".into()
                    }
                    Ok(Identification::BadCapture(code)) => {
                        self.matched = None;
                        format!(
                            "Finger detected, but the scan failed: {} ({code}). Lift your finger and try again.",
                            crate::bio::reject_hint(code)
                        )
                    }
                    Ok(Identification::OtherAccount) => {
                        self.matched = None;
                        "Finger detected, but it is saved to another Windows account.".into()
                    }
                    Err(error) if error.contains("Operation cancelled") => {
                        "Identification cancelled.".into()
                    }
                    Err(error) => format!("Identification failed: {error}"),
                };
                self.report_result(status, refresh_error);
            }
            Message::Deleted {
                unit,
                slot,
                result,
                readers,
            } => {
                self.finish_job();
                let name = self.label_name(&unit, slot);
                let refresh_error = self.install(readers).err();
                let status = match result {
                    Ok(()) => {
                        let cleanup = self.remove_label(&unit, slot);
                        self.rebuild_prints();
                        let mut message = format!("Deleted {name} (slot {slot}) from Windows.");
                        if let Err(error) = cleanup {
                            message = format!("{message} Local label cleanup failed: {error}");
                        }
                        message
                    }
                    Err(error) => format!("Deletion failed: {error}"),
                };
                self.report_result(status, refresh_error);
            }
        }
    }

    fn report_result(&mut self, status: String, refresh_error: Option<String>) {
        self.status = match refresh_error {
            Some(error) => format!("{status} Reader refresh failed: {error}"),
            None => status,
        };
    }

    fn install(&mut self, result: Result<Vec<Reader>, String>) -> Result<(), String> {
        let readers = result?;
        let former = self.data.get(self.selected).map(|reader| reader.unit.id);
        self.data = readers;
        self.readers = self
            .data
            .iter()
            .map(|reader| format!("{} · #{}", reader.unit.title(), reader.unit.id))
            .collect();
        self.selected = former
            .and_then(|id| self.data.iter().position(|reader| reader.unit.id == id))
            .unwrap_or(0);
        self.matched = None;
        self.rebuild_prints();
        Ok(())
    }

    fn rebuild_prints(&mut self) {
        self.prints = self
            .data
            .get(self.selected)
            .and_then(|reader| reader.slots.as_ref().ok())
            .map_or_else(Vec::new, |slots| {
                slots
                    .iter()
                    .map(|&slot| (slot, self.label_name(&self.data[self.selected].unit, slot)))
                    .collect()
            });
    }

    fn reader_summary(&self) -> String {
        if self.data.is_empty() {
            "No Windows system-pool fingerprint readers found. Check the driver and ESS compatibility.".into()
        } else if self.data.iter().any(|reader| reader.slots.is_err()) {
            "Some readers could not be read. Select another reader or refresh.".into()
        } else {
            "Ready".into()
        }
    }

    fn label_name(&self, unit: &Unit, slot: u8) -> String {
        self.labels
            .as_ref()
            .and_then(|labels| labels.lock().ok())
            .map_or_else(|| format!("Slot {slot}"), |labels| labels.name(unit, slot))
    }

    fn set_label(&self, unit: &Unit, slot: u8, name: &str) -> Result<(), String> {
        let labels = self.labels.as_ref().ok_or_else(|| {
            self.labels_error
                .clone()
                .unwrap_or_else(|| "Saved names are unavailable.".into())
        })?;
        let mut labels = labels
            .lock()
            .map_err(|_| "Label storage lock failed.".to_string())?;
        labels
            .set(unit, slot, name)
            .map_err(|error| format!("{error:#}"))
    }

    fn remove_label(&self, unit: &Unit, slot: u8) -> Result<(), String> {
        let labels = self
            .labels
            .as_ref()
            .ok_or_else(|| "Saved names are unavailable.".to_string())?;
        let mut labels = labels
            .lock()
            .map_err(|_| "Label storage lock failed.".to_string())?;
        labels
            .remove(unit, slot)
            .map_err(|error| format!("{error:#}"))
    }
}

fn load_readers(backend: &dyn Backend) -> Result<Vec<Reader>, String> {
    let units = backend
        .units()
        .map_err(|error| format!("Cannot list readers: {error:#}"))?;
    Ok(units
        .into_iter()
        .map(|unit| {
            let slots = backend.slots(&unit).map_err(|error| format!("{error:#}"));
            Reader { unit, slots }
        })
        .collect())
}

fn enroll(
    backend: &dyn Backend,
    unit: &Unit,
    requested: u8,
    existing: &[u8],
    name: &str,
    control: &Control,
) -> (EnrollStatus, Option<Result<Vec<Reader>, String>>) {
    match backend.enroll(unit, requested, control) {
        Err(error) => (
            EnrollStatus::Failed(format!("Enrollment failed: {error:#}")),
            None,
        ),
        Ok(Enrollment::Existing) => (EnrollStatus::Existing, Some(load_readers(backend))),
        Ok(Enrollment::Created) => {
            let mut last = None;
            for attempt in 0..4 {
                let readers = load_readers(backend);
                let verified = readers.as_ref().ok().and_then(|readers| {
                    let reader = readers.iter().find(|reader| &reader.unit == unit)?;
                    let slots = reader.slots.as_ref().ok()?;
                    if slots.contains(&requested) {
                        return Some(Ok(requested));
                    }
                    let mut added = slots.iter().copied().filter(|slot| !existing.contains(slot));
                    let first = added.next()?;
                    if added.next().is_some() {
                        Some(Err("Enrollment saved, but multiple new slots appeared. Identify the new finger and name it.".into()))
                    } else {
                        Some(Ok(first))
                    }
                });
                match verified {
                    Some(Ok(saved)) => return (EnrollStatus::Added(saved), Some(readers)),
                    Some(Err(error)) => return (EnrollStatus::Failed(error), Some(readers)),
                    None => last = Some(readers),
                }
                if attempt < 3 {
                    thread::sleep(Duration::from_millis(200));
                }
            }
            let detail = last
                .as_ref()
                .and_then(|result| result.as_ref().err())
                .map(|error| format!(" ({error})"))
                .unwrap_or_default();
            (
                EnrollStatus::Failed(format!(
                    "Windows reported success, but {name} could not be verified{detail}. Refresh and identify it before naming."
                )),
                last,
            )
        }
    }
}

fn pause(control: &Control, millis: u64) -> anyhow::Result<()> {
    let mut remaining = millis;
    while remaining > 0 {
        control.check()?;
        let step = remaining.min(50);
        thread::sleep(Duration::from_millis(step));
        remaining -= step;
    }
    control.check()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_idle(app: &mut App) -> bool {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            app.poll();
            if !app.busy {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn demo() -> App {
        let backend: Arc<dyn Backend> = Arc::new(crate::bio::Demo::new());
        let (tx, rx) = mpsc::channel();
        let mut app = App {
            readers: vec![],
            selected: 0,
            prints: vec![],
            matched: None,
            status: String::new(),
            progress: String::new(),
            busy: false,
            cancellable: false,
            demo: true,
            updates: crate::update::Updates::new(true),
            backend,
            labels: Some(Arc::new(Mutex::new(Labels::open(true).unwrap()))),
            labels_error: None,
            data: vec![],
            tx,
            rx,
            control: None,
        };
        let loaded = load_readers(app.backend.as_ref());
        app.install(loaded).unwrap();
        app
    }

    #[test]
    fn manage_demo_reader_through_background_jobs() {
        let mut app = demo();
        assert_eq!(app.readers.len(), 1);
        assert_eq!(
            app.prints.iter().map(|(slot, _)| *slot).collect::<Vec<_>>(),
            vec![2, 6, 8]
        );

        app.rename(2, "Work finger".into());
        assert_eq!(app.prints[0].1, "Work finger");
        app.rename(2, "".into());
        assert_eq!(app.prints[0].1, "Slot 2");

        app.add("".into());
        assert!(!app.busy);
        app.add("left thumb".into());
        assert!(!app.busy);
        assert!(app.status.contains("already in use"));

        app.add("Work".into());
        assert!(app.busy && app.cancellable);
        assert!(wait_idle(&mut app), "enrollment should finish");
        assert_eq!(app.status, "Added Work (slot 245).");
        assert_eq!(app.prints.last(), Some(&(245, "Work".into())));

        app.test(false);
        assert!(wait_idle(&mut app), "identification should finish");
        assert_eq!(app.matched, Some(2));
        assert!(app.status.contains("Identified: Slot 2"));
        assert!(!app.cancellable);

        app.test(true);
        thread::sleep(Duration::from_millis(80));
        app.cancel();
        assert!(wait_idle(&mut app), "continuous identification should stop");
        assert_eq!(app.status, "Identification cancelled.");
        assert!(!app.busy);

        app.delete(2);
        assert!(wait_idle(&mut app), "deletion should finish");
        assert_eq!(app.status, "Deleted Slot 2 (slot 2) from Windows.");
        assert!(!app.prints.iter().any(|(slot, _)| *slot == 2));
    }

    #[test]
    fn cancelled_enrollment_leaves_labels_untouched() {
        let mut app = demo();
        app.add("Temporary".into());
        assert!(app.busy);
        thread::sleep(Duration::from_millis(80));
        app.cancel();
        assert!(wait_idle(&mut app), "cancelled enrollment should finish");
        assert_eq!(app.status, "Enrollment cancelled.");
        assert!(app.prints.iter().all(|(_, name)| name != "Temporary"));
    }
}
