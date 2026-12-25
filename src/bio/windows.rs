//! Native Windows Biometric Framework bindings. No raw samples or private database.
use super::*;
use anyhow::{anyhow, ensure, Context};
use std::{
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    slice,
    sync::atomic::AtomicBool,
    thread,
    time::Duration,
};

const FINGERPRINT: u32 = 8;
const SYSTEM_POOL: u32 = 1;
const DEFAULT_FLAGS: u32 = 0;
const ID_SID: u32 = 3;
const UNKNOWN_ID: u32 = 0x80098003;
const NO_MATCH: u32 = 0x80098005;
const CANCELED: u32 = 0x80098004;
const BAD_CAPTURE: u32 = 0x80098008;
const MORE_DATA: u32 = 0x00090001;

type Handle = *mut c_void;
type HResult = i32;
type SessionHandle = u32;

#[repr(C)]
#[derive(Clone, Copy)]
struct AccountSid {
    size: u32,
    data: [u8; 68],
}

#[repr(C)]
#[derive(Clone, Copy)]
union IdentityValue {
    sid: AccountSid,
    guid: [u32; 4],
    wildcard: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Identity {
    kind: u32,
    value: IdentityValue,
}

impl Identity {
    fn sid(&self) -> Option<&[u8]> {
        if self.kind != ID_SID {
            return None;
        }
        // SAFETY: Type discriminant verified before accessing the SID union arm.
        let sid = unsafe { &self.value.sid };
        if !(8..=68).contains(&sid.size) {
            None
        } else {
            Some(&sid.data[..sid.size as usize])
        }
    }
    fn equals(&self, other: &Self) -> bool {
        matches!((self.sid(), other.sid()), (Some(a), Some(b)) if a == b)
    }
}

#[repr(C)]
struct UnitSchema {
    unit_id: u32,
    pool_type: u32,
    biometric_factor: u32,
    sensor_sub_type: u32,
    capabilities: u32,
    device_instance_id: [u16; 256],
    description: [u16; 256],
    manufacturer: [u16; 256],
    model: [u16; 256],
    serial_number: [u16; 256],
    firmware_major: u32,
    firmware_minor: u32,
}

// SDK ABI sizes: WINBIO_IDENTITY = 76 bytes; WINBIO_UNIT_SCHEMA = 2588 bytes.
const _: [(); 76] = [(); size_of::<Identity>()];
const _: [(); 2588] = [(); size_of::<UnitSchema>()];

#[link(name = "winbio")]
extern "system" {
    fn WinBioEnumBiometricUnits(
        factor: u32,
        units: *mut *mut UnitSchema,
        count: *mut usize,
    ) -> HResult;
    fn WinBioOpenSession(
        factor: u32,
        pool: u32,
        flags: u32,
        units: *const u32,
        count: usize,
        database: *const c_void,
        handle: *mut SessionHandle,
    ) -> HResult;
    fn WinBioCloseSession(handle: SessionHandle) -> HResult;
    fn WinBioFree(buffer: *mut c_void) -> HResult;
    fn WinBioEnumEnrollments(
        handle: SessionHandle,
        unit: u32,
        identity: *const Identity,
        slots: *mut *mut u8,
        count: *mut usize,
    ) -> HResult;
    fn WinBioIdentify(
        handle: SessionHandle,
        unit: *mut u32,
        identity: *mut Identity,
        slot: *mut u8,
        reject: *mut u32,
    ) -> HResult;
    fn WinBioEnrollBegin(handle: SessionHandle, slot: u8, unit: u32) -> HResult;
    fn WinBioEnrollCapture(handle: SessionHandle, reject: *mut u32) -> HResult;
    fn WinBioEnrollCommit(
        handle: SessionHandle,
        identity: *mut Identity,
        is_new: *mut u8,
    ) -> HResult;
    fn WinBioEnrollDiscard(handle: SessionHandle) -> HResult;
    fn WinBioDeleteTemplate(
        handle: SessionHandle,
        unit: u32,
        identity: *const Identity,
        slot: u8,
    ) -> HResult;
    fn WinBioCancel(handle: SessionHandle) -> HResult;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        buffer: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn IsValidSid(sid: *const c_void) -> i32;
    fn GetLengthSid(sid: *const c_void) -> u32;
}

fn status(hr: HResult, operation: &str) -> Result<()> {
    if hr >= 0 {
        return Ok(());
    }
    let code = hr as u32;
    let hint = match code {
        UNKNOWN_ID => "Identity not found",
        CANCELED => "Operation cancelled",
        NO_MATCH => "No matching fingerprint",
        BAD_CAPTURE => "Bad capture",
        0x80070005 => "Access denied; driver, policy or ESS may restrict WinBio",
        0x80098001 => "Unsupported biometric factor",
        0x80098007 => "Enrollment already in progress",
        0x80098010 => "Device busy",
        0x80098018 => "Fingerprint database full",
        0x80098019 => "Fingerprint database locked",
        0x8009801C | 0x8009802B => "Fingerprint already enrolled; try a different finger",
        0x8009801E => "Windows could not save the fingerprint",
        0x8009804B => "Reader rejected the fingerprint subtype",
        0x80098034 => "Sensor unavailable",
        _ => "Windows Biometric Framework error",
    };
    bail!("{operation}: 0x{code:08X} — {hint}")
}

fn native_bool(ok: i32, operation: &str) -> Result<()> {
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error()).context(operation.to_string())
    }
}

struct Token(Handle);
impl Drop for Token {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn current_identity() -> Result<Identity> {
    let mut raw = null_mut();
    // TOKEN_QUERY and TokenUser; the token belongs to this process, never another account.
    native_bool(
        unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut raw) },
        "OpenProcessToken",
    )?;
    let token = Token(raw);
    let mut needed = 0u32;
    unsafe {
        GetTokenInformation(token.0, 1, null_mut(), 0, &mut needed);
    }
    ensure!(
        (size_of::<Handle>() as u32..=65536).contains(&needed),
        "Invalid token buffer length"
    );
    // Aligned storage; TOKEN_USER starts with SID_AND_ATTRIBUTES.Sid (a pointer).
    let mut buffer = vec![0usize; (needed as usize + size_of::<usize>() - 1) / size_of::<usize>()];
    native_bool(
        unsafe { GetTokenInformation(token.0, 1, buffer.as_mut_ptr().cast(), needed, &mut needed) },
        "GetTokenInformation",
    )?;
    let sid_ptr = unsafe { *(buffer.as_ptr().cast::<*const c_void>()) };
    ensure!(
        !sid_ptr.is_null() && unsafe { IsValidSid(sid_ptr) } != 0,
        "Invalid process SID"
    );
    let size = unsafe { GetLengthSid(sid_ptr) };
    ensure!((8..=68).contains(&size), "Unsupported SID length");
    let mut sid = AccountSid {
        size,
        data: [0; 68],
    };
    unsafe {
        std::ptr::copy_nonoverlapping(sid_ptr.cast::<u8>(), sid.data.as_mut_ptr(), size as usize);
    }
    Ok(Identity {
        kind: ID_SID,
        value: IdentityValue { sid },
    })
}

fn wide_text(value: &[u16]) -> String {
    let end = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..end])
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

struct NativeBuffer<T>(*mut T);
impl<T> Drop for NativeBuffer<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinBioFree(self.0.cast());
            }
        }
    }
}

struct Session(SessionHandle);
impl Session {
    fn open() -> Result<Self> {
        let mut handle = 0;
        status(
            unsafe {
                WinBioOpenSession(
                    FINGERPRINT,
                    SYSTEM_POOL,
                    DEFAULT_FLAGS,
                    null(),
                    0,
                    null(),
                    &mut handle,
                )
            },
            "WinBioOpenSession",
        )?;
        Ok(Self(handle))
    }
    fn slots(&self, unit: &Unit, identity: &Identity) -> Result<Vec<u8>> {
        let mut p = null_mut();
        let mut count = 0;
        let hr = unsafe { WinBioEnumEnrollments(self.0, unit.id, identity, &mut p, &mut count) };
        let buffer = NativeBuffer(p);
        if hr as u32 == UNKNOWN_ID {
            return Ok(vec![]);
        }
        status(hr, "WinBioEnumEnrollments")?;
        if count == 0 {
            return Ok(vec![]);
        }
        ensure!(
            !buffer.0.is_null() && count <= 256,
            "Invalid enrollment array"
        );
        let mut slots = unsafe { slice::from_raw_parts(buffer.0, count) }.to_vec();
        slots.sort_unstable();
        slots.dedup();
        Ok(slots)
    }
    fn interruptible<F>(&self, control: &Control, operation: F) -> Result<HResult>
    where
        F: FnOnce() -> HResult,
    {
        control.check()?;
        let finished = AtomicBool::new(false);
        let handle = self.0;
        // WinBioCancel accepts the session handle from a separate thread.
        let hr = thread::scope(|scope| {
            scope.spawn(|| {
                while !finished.load(Ordering::Acquire) {
                    if control.cancelled() {
                        unsafe {
                            WinBioCancel(handle);
                        }
                    }
                    thread::sleep(Duration::from_millis(75));
                }
            });
            struct MarkDone<'a>(&'a AtomicBool);
            impl Drop for MarkDone<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            let _guard = MarkDone(&finished);
            operation()
        });
        control.check()?;
        Ok(hr)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            WinBioCloseSession(self.0);
        }
    }
}

struct Transaction<'a> {
    session: &'a Session,
    committed: bool,
}
impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.committed {
            unsafe {
                WinBioEnrollDiscard(self.session.0);
            }
        }
    }
}

pub struct WindowsBio;
impl WindowsBio {
    pub fn new() -> Self {
        Self
    }
    fn check_unit(&self, unit: &Unit) -> Result<()> {
        ensure!(
            self.units()?.iter().any(|u| u == unit),
            "Reader changed or disconnected; refresh first"
        );
        ensure!(unit.id != 0, "Invalid biometric unit");
        Ok(())
    }
}

impl Backend for WindowsBio {
    fn units(&self) -> Result<Vec<Unit>> {
        let mut p = null_mut();
        let mut count = 0;
        let hr = unsafe { WinBioEnumBiometricUnits(FINGERPRINT, &mut p, &mut count) };
        let buffer = NativeBuffer(p);
        status(hr, "WinBioEnumBiometricUnits")?;
        if count == 0 {
            return Ok(vec![]);
        }
        ensure!(
            !buffer.0.is_null() && count <= 1024,
            "Invalid biometric unit array"
        );
        let mut units: Vec<Unit> = unsafe { slice::from_raw_parts(buffer.0, count) }
            .iter()
            .filter(|s| s.pool_type == SYSTEM_POOL && s.unit_id != 0)
            .map(|s| Unit {
                id: s.unit_id,
                instance: wide_text(&s.device_instance_id),
                description: wide_text(&s.description),
                manufacturer: wide_text(&s.manufacturer),
                model: wide_text(&s.model),
                firmware: format!("{}.{}", s.firmware_major, s.firmware_minor),
            })
            .collect();
        units.sort_by_key(|u| u.id);
        Ok(units)
    }

    fn slots(&self, unit: &Unit) -> Result<Vec<u8>> {
        self.check_unit(unit)?;
        Session::open()?.slots(unit, &current_identity()?)
    }

    fn identify(&self, control: &Control) -> Result<Identification> {
        let identity = current_identity()?;
        let session = Session::open()?;
        let mut found: Identity = unsafe { zeroed() };
        let mut unit = 0;
        let mut slot = 0;
        let mut reject = 0;
        control.report("Touch the fingerprint reader. Press Esc to cancel.");
        let hr = session.interruptible(control, || unsafe {
            WinBioIdentify(session.0, &mut unit, &mut found, &mut slot, &mut reject)
        })?;
        match hr as u32 {
            UNKNOWN_ID | NO_MATCH => Ok(Identification::NoMatch),
            BAD_CAPTURE => Ok(Identification::BadCapture(reject)),
            _ => {
                status(hr, "WinBioIdentify")?;
                if !identity.equals(&found) {
                    return Ok(Identification::OtherAccount);
                }
                Ok(Identification::Matched { unit, slot })
            }
        }
    }

    fn enroll(&self, unit: &Unit, slot: u8, control: &Control) -> Result<Enrollment> {
        validate_enroll(slot)?;
        self.check_unit(unit)?;
        let session = Session::open()?;
        let identity = current_identity()?;
        ensure!(
            !session.slots(unit, &identity)?.contains(&slot),
            "Slot already enrolled; choose a different slot"
        );
        control.check()?;
        status(
            unsafe { WinBioEnrollBegin(session.0, slot, unit.id) },
            "WinBioEnrollBegin",
        )?;
        let mut transaction = Transaction {
            session: &session,
            committed: false,
        };
        let mut accepted = 0;
        loop {
            control.report(format!(
                "Touch sensor, then lift finger. Accepted samples: {accepted}. Esc cancels."
            ));
            let mut reject = 0;
            let hr = session.interruptible(control, || unsafe {
                WinBioEnrollCapture(session.0, &mut reject)
            })?;
            match hr as u32 {
                MORE_DATA => {
                    accepted += 1;
                }
                BAD_CAPTURE => {
                    control.report(format!(
                        "Bad capture ({reject}): {}. Retry.",
                        reject_hint(reject)
                    ));
                    // Leave the hint visible briefly, without preventing cancellation.
                    for _ in 0..8 {
                        control.check()?;
                        thread::sleep(Duration::from_millis(100));
                    }
                }
                0 => break,
                _ => {
                    status(hr, "WinBioEnrollCapture")?;
                    return Err(anyhow!("Unexpected enrollment status 0x{:08X}", hr as u32));
                }
            }
        }
        control.check()?;
        control.report("Saving enrollment in Windows. Commit cannot be interrupted.");
        let mut saved: Identity = unsafe { zeroed() };
        let mut is_new = 0u8;
        status(
            unsafe { WinBioEnrollCommit(session.0, &mut saved, &mut is_new) },
            "WinBioEnrollCommit",
        )?;
        transaction.committed = true;
        ensure!(
            identity.equals(&saved),
            "Windows returned a different enrollment identity; refresh and review"
        );
        Ok(if is_new != 0 {
            Enrollment::Created
        } else {
            Enrollment::Existing
        })
    }

    fn delete(&self, unit: &Unit, slot: u8) -> Result<()> {
        validate_delete(slot)?;
        self.check_unit(unit)?;
        let session = Session::open()?;
        let identity = current_identity()?;
        ensure!(
            session.slots(unit, &identity)?.contains(&slot),
            "Selected slot no longer exists; refresh first"
        );
        status(
            unsafe { WinBioDeleteTemplate(session.0, unit.id, &identity, slot) },
            "WinBioDeleteTemplate",
        )?;
        // Never retry or fall back to wildcard deletion.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_process_has_a_valid_winbio_identity() {
        let identity = current_identity().expect("process SID");
        assert_eq!(identity.kind, ID_SID);
        assert!(identity.sid().is_some());
        assert!(identity.equals(&identity));
    }
}
