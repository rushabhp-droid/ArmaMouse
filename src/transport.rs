//! Normal mouse configuration reports from the x64 HIDUsb.dll in the installer.
//! ReadFlashData RVA 0x11680, ProtocolDataUpdate 0x7e60, checksum 0x10890.
use crate::devices::Device;
use crate::profile::{
    ButtonAction, LiftOff, Profile, decode_shortcut_consumer_usage, encode_shortcut_consumer_usage,
};
use crate::sensor::{
    DEBOUNCE_MAX_INDEX, REPORT_RATES, ReportRate, decode_dpi, encode_dpi, report_rate_for_config,
    report_rate_for_hz, valid_dpi,
};
use std::io::{self, ErrorKind};
use std::time::{Duration, Instant};

pub type Frame = [u8; 17];
const TIMEOUT: Duration = Duration::from_millis(750);

pub const CMD_ONLINE: u8 = 0x03;
pub const CMD_BATTERY: u8 = 0x04;
pub const CMD_WRITE_FLASH: u8 = 0x07;
pub const CMD_READ_FLASH: u8 = 0x08;
pub const CMD_RESET: u8 = 0x09;
pub const CMD_READ_CONFIG: u8 = 0x0e;
pub const CMD_SET_CONFIG: u8 = 0x0f;
pub const CMD_READ_VERSION: u8 = 0x12;

pub const ADDR_REPORT_RATE: u16 = 0x00;
pub const ADDR_MAX_DPI: u16 = 0x02;
pub const ADDR_CURRENT_DPI: u16 = 0x04;
pub const ADDR_SILENCE_HEIGHT: u16 = 0x0a;
pub const ADDR_DPI_BASE: u16 = 0x0c;
pub const ADDR_KEYS_BASE: u16 = 0x60;
pub const ADDR_DEBOUNCE: u16 = 0xa9;
pub const ADDR_MOTION_SYNC: u16 = 0xab;
pub const ADDR_ANGLE_SNAPPING: u16 = 0xaf;
pub const ADDR_RIPPLE_CONTROL: u16 = 0xb1;
pub const ADDR_SHORTCUT_BASE: u16 = 0x100;
pub const FLASH_DUMP_LEN: usize = 0xd8;

/// Device runtime state queried via short status commands (`0x03`, `0x04`, `0x0e`, `0x12`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceStatus {
    pub online: bool,
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub firmware_version: Option<(u8, u8)>,
    pub hardware_slot: Option<u8>,
}

impl DeviceStatus {
    pub fn firmware_label(&self) -> Option<String> {
        self.firmware_version
            .map(|(major, minor)| format!("v{major}.{minor:02X}"))
    }
}

pub fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0x55u8, |sum, byte| sum.wrapping_sub(*byte))
}

pub fn request(command: u8, address: u16, length: u8) -> Frame {
    let mut frame = [0; 17];
    frame[0] = 8;
    frame[1] = command;
    frame[3..5].copy_from_slice(&address.to_be_bytes());
    frame[5] = length;
    frame[16] = checksum(&frame[..16]);
    frame
}

pub fn write_value_request(address: u16, value: u8) -> Frame {
    write_payload_request(address, &[value]).expect("single-byte payload always fits")
}

/// Builds a `0x07` flash write packet for a payload of up to 9 bytes + trailing checksum.
pub fn write_payload_request(address: u16, payload: &[u8]) -> io::Result<Frame> {
    if payload.is_empty() || payload.len() > 9 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Flash write payload must be 1..=9 bytes",
        ));
    }
    let mut frame = request(CMD_WRITE_FLASH, address, (payload.len() + 1) as u8);
    frame[6..6 + payload.len()].copy_from_slice(payload);
    frame[6 + payload.len()] = checksum(payload);
    frame[16] = checksum(&frame[..16]);
    Ok(frame)
}

/// Builds a `0x07` flash write packet for pre-checksummed blocks (up to 10 bytes, e.g. shortcuts).
pub fn write_raw_request(address: u16, data: &[u8]) -> io::Result<Frame> {
    if data.is_empty() || data.len() > 10 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Raw flash block must be 1..=10 bytes",
        ));
    }
    let mut frame = request(CMD_WRITE_FLASH, address, data.len() as u8);
    frame[6..6 + data.len()].copy_from_slice(data);
    frame[16] = checksum(&frame[..16]);
    Ok(frame)
}

pub fn set_config_slot_request(slot: u8) -> io::Result<Frame> {
    if slot >= 4 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Hardware profile slot must be 0..=3",
        ));
    }
    let mut frame = request(CMD_SET_CONFIG, 0, 1);
    frame[6] = slot;
    frame[16] = checksum(&frame[..16]);
    Ok(frame)
}

pub trait Reports {
    fn send(&mut self, frame: &Frame, deadline: Instant) -> io::Result<()>;
    fn receive(&mut self, deadline: Instant) -> io::Result<Frame>;
}

fn reply_matches_request(request: &Frame, reply: &Frame) -> bool {
    if reply[0] != 8 || reply[1] != request[1] {
        return false;
    }
    match request[1] {
        CMD_WRITE_FLASH => reply == request,
        CMD_READ_FLASH => reply[3..5] == request[3..5],
        _ => true,
    }
}

pub fn exchange(port: &mut impl Reports, frame: Frame) -> io::Result<Frame> {
    let deadline = Instant::now() + TIMEOUT;
    port.send(&frame, deadline)?;
    loop {
        remaining(deadline)?;
        let reply = port.receive(deadline)?;
        if reply_matches_request(&frame, &reply) {
            if checksum(&reply[..16]) != reply[16] {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Invalid mouse report checksum",
                ));
            }
            return Ok(reply);
        }
    }
}

fn read_flash_block(port: &mut impl Reports, address: u16, length: u8) -> io::Result<[u8; 10]> {
    if length == 0 || length > 10 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Flash read block must be 1..=10 bytes",
        ));
    }
    let reply = exchange(port, request(CMD_READ_FLASH, address, length))?;
    let mut block = [0u8; 10];
    block[..usize::from(length)].copy_from_slice(&reply[6..6 + usize::from(length)]);
    Ok(block)
}

fn read_payload<const N: usize>(port: &mut impl Reports, address: u16) -> io::Result<[u8; N]> {
    const { assert!(N >= 1 && N <= 9) };
    let block = read_flash_block(port, address, (N + 1) as u8)?;
    if block[N] != checksum(&block[..N]) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Invalid mouse setting checksum",
        ));
    }
    let mut out = [0u8; N];
    out.copy_from_slice(&block[..N]);
    Ok(out)
}

fn read_value(port: &mut impl Reports, address: u16) -> io::Result<u8> {
    Ok(read_payload::<1>(port, address)?[0])
}

fn set_payload<const N: usize>(
    port: &mut impl Reports,
    address: u16,
    target: [u8; N],
) -> io::Result<()> {
    if read_payload::<N>(port, address)? == target {
        return Ok(());
    }
    exchange(port, write_payload_request(address, &target)?)?;
    if read_payload::<N>(port, address)? != target {
        return Err(io::Error::other(
            "The mouse returned a different value after applying this setting",
        ));
    }
    Ok(())
}

fn set_value(port: &mut impl Reports, address: u16, target: u8) -> io::Result<()> {
    set_payload::<1>(port, address, [target])
}

fn set_raw_block(port: &mut impl Reports, address: u16, target: &[u8]) -> io::Result<()> {
    let len = target.len();
    if len == 0 || len > 10 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Raw flash block must be 1..=10 bytes",
        ));
    }
    let existing = read_flash_block(port, address, len as u8)?;
    if &existing[..len] == target {
        return Ok(());
    }
    exchange(port, write_raw_request(address, target)?)?;
    let verify = read_flash_block(port, address, len as u8)?;
    if &verify[..len] != target {
        return Err(io::Error::other(
            "The mouse returned different bytes after writing flash block",
        ));
    }
    Ok(())
}

/// Reads bytes `0x00..0xd8` of device configuration flash in 10-byte chunks (`ReadAllFlashData`).
pub fn read_all_flash_on(port: &mut impl Reports) -> io::Result<[u8; FLASH_DUMP_LEN]> {
    let mut dump = [0u8; FLASH_DUMP_LEN];
    let mut offset = 0usize;
    while offset < FLASH_DUMP_LEN {
        let chunk = (FLASH_DUMP_LEN - offset).min(10);
        let block = read_flash_block(port, offset as u16, chunk as u8)?;
        dump[offset..offset + chunk].copy_from_slice(&block[..chunk]);
        offset += chunk;
    }
    Ok(dump)
}

fn flash_checked<const N: usize>(flash: &[u8; FLASH_DUMP_LEN], address: u16) -> Option<[u8; N]> {
    let start = usize::from(address);
    let end = start + N;
    let csum = *flash.get(end)?;
    let slice = flash.get(start..end)?;
    if checksum(slice) != csum {
        return None;
    }
    let mut out = [0u8; N];
    out.copy_from_slice(slice);
    Some(out)
}

/// Decodes a full `Profile` from the mouse using any [`Reports`] transport.
pub fn read_profile_on(port: &mut impl Reports) -> io::Result<Profile> {
    let flash = read_all_flash_on(port)?;
    let mut profile = Profile {
        rate_hz: flash_checked::<1>(&flash, ADDR_REPORT_RATE)
            .and_then(|v| report_rate_for_config(v[0]).map(|r| r.hz)),
        active_stage: flash_checked::<1>(&flash, ADDR_CURRENT_DPI)
            .map(|v| usize::from(v[0]))
            .filter(|&stage| stage < 6),
        lift_off: flash_checked::<1>(&flash, ADDR_SILENCE_HEIGHT)
            .and_then(|v| LiftOff::from_flash_value(v[0])),
        debounce: flash_checked::<1>(&flash, ADDR_DEBOUNCE)
            .map(|v| v[0])
            .filter(|&v| v <= DEBOUNCE_MAX_INDEX),
        motion_sync: flash_checked::<1>(&flash, ADDR_MOTION_SYNC).map(|v| v[0] != 0),
        angle_snapping: flash_checked::<1>(&flash, ADDR_ANGLE_SNAPPING).map(|v| v[0] != 0),
        ripple_control: flash_checked::<1>(&flash, ADDR_RIPPLE_CONTROL).map(|v| v[0] != 0),
        ..Profile::default()
    };

    for (i, slot) in profile.dpi.iter_mut().enumerate() {
        let addr = ADDR_DPI_BASE + (i as u16) * 4;
        if let Some([x, y, ex]) = flash_checked::<3>(&flash, addr) {
            let decoded = decode_dpi(x, y, ex);
            if valid_dpi(decoded) {
                *slot = decoded;
            }
        }
    }

    for (i, action) in profile.buttons.iter_mut().enumerate() {
        let addr = ADDR_KEYS_BASE + (i as u16) * 4;
        if let Some([key_type, param1, param2]) = flash_checked::<3>(&flash, addr) {
            let media_usage = if key_type == 0x05 {
                let sc_addr = ADDR_SHORTCUT_BASE + (i as u16) * 0x20;
                read_flash_block(port, sc_addr, 8)
                    .ok()
                    .and_then(|blk| decode_shortcut_consumer_usage(&blk[..8]))
            } else {
                None
            };
            *action = ButtonAction::from_hardware_binding(key_type, param1, param2, media_usage);
        }
    }

    Ok(profile)
}

/// Applies all populated fields in `profile` to the mouse and verifies readback.
pub fn apply_profile_on(port: &mut impl Reports, profile: &Profile) -> io::Result<()> {
    if let Some(hz) = profile.rate_hz {
        let rate = report_rate_for_hz(hz)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Unknown polling rate"))?;
        set_value(port, ADDR_REPORT_RATE, rate.config_value)?;
    }

    for (i, &dpi) in profile.dpi.iter().enumerate() {
        let enc = encode_dpi(dpi).map_err(|msg| io::Error::new(ErrorKind::InvalidInput, msg))?;
        let addr = ADDR_DPI_BASE + (i as u16) * 4;
        set_payload(port, addr, [enc.x, enc.y, enc.ex])?;
    }

    let current_max = read_value(port, ADDR_MAX_DPI)?;
    if current_max < 6 {
        set_value(port, ADDR_MAX_DPI, 6)?;
    }

    if let Some(stage) = profile.active_stage {
        if stage >= profile.dpi.len() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Active DPI stage is out of range",
            ));
        }
        // Always write currentDPI after stage table updates so the sensor reloads the active DPI.
        exchange(port, write_value_request(ADDR_CURRENT_DPI, stage as u8))?;
        if read_value(port, ADDR_CURRENT_DPI)? != stage as u8 {
            return Err(io::Error::other(
                "The mouse returned a different active DPI stage after applying",
            ));
        }
    }

    if let Some(lod) = profile.lift_off {
        set_value(port, ADDR_SILENCE_HEIGHT, lod.flash_value())?;
    }
    if let Some(debounce) = profile.debounce {
        if debounce > DEBOUNCE_MAX_INDEX {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Debounce setting is out of range",
            ));
        }
        set_value(port, ADDR_DEBOUNCE, debounce)?;
    }
    if let Some(enabled) = profile.motion_sync {
        set_value(port, ADDR_MOTION_SYNC, u8::from(enabled))?;
    }
    if let Some(enabled) = profile.angle_snapping {
        set_value(port, ADDR_ANGLE_SNAPPING, u8::from(enabled))?;
    }
    if let Some(enabled) = profile.ripple_control {
        set_value(port, ADDR_RIPPLE_CONTROL, u8::from(enabled))?;
    }

    for (i, &action) in profile.buttons.iter().enumerate() {
        if let Some(kb) = action.to_hardware_binding() {
            if let Some(usage) = kb.media_usage {
                let sc_addr = ADDR_SHORTCUT_BASE + (i as u16) * 0x20;
                let encoded = encode_shortcut_consumer_usage(usage);
                set_raw_block(port, sc_addr, &encoded)?;
            }
            let addr = ADDR_KEYS_BASE + (i as u16) * 4;
            set_payload(port, addr, [kb.key_type, kb.param1, kb.param2])?;
        }
    }

    Ok(())
}

/// Verifies that the target mouse is awake/online (`CMD_ONLINE` byte 6 != 0).
pub fn ensure_online_on(port: &mut impl Reports) -> io::Result<()> {
    let online_reply = exchange(port, request(CMD_ONLINE, 0, 0))?;
    if online_reply[6] == 0 {
        return Err(io::Error::new(
            ErrorKind::NotConnected,
            "Mouse is offline or asleep. Move or click the mouse (or connect it via USB), then try again",
        ));
    }
    Ok(())
}

/// Queries online state, battery level, active slot, and firmware version over [`Reports`].
pub fn read_status_on(port: &mut impl Reports) -> io::Result<DeviceStatus> {
    let online_reply = exchange(port, request(CMD_ONLINE, 0, 0))?;
    let online = online_reply[6] != 0;
    if !online {
        return Ok(DeviceStatus {
            online: false,
            ..DeviceStatus::default()
        });
    }

    let battery_reply = exchange(port, request(CMD_BATTERY, 0, 0))?;
    let battery_percent = (battery_reply[6] <= 100).then_some(battery_reply[6]);
    let charging = battery_reply[7] != 0;

    let config_reply = exchange(port, request(CMD_READ_CONFIG, 0, 0))?;
    let hardware_slot = (config_reply[6] < 4).then_some(config_reply[6]);

    let version_reply = exchange(port, request(CMD_READ_VERSION, 0, 0))?;
    let firmware_version = Some((version_reply[6], version_reply[7]));

    Ok(DeviceStatus {
        online,
        battery_percent,
        charging,
        firmware_version,
        hardware_slot,
    })
}

pub fn set_config_slot_on(port: &mut impl Reports, slot: u8) -> io::Result<()> {
    exchange(port, set_config_slot_request(slot)?)?;
    Ok(())
}

pub fn reset_defaults_on(port: &mut impl Reports) -> io::Result<()> {
    exchange(port, request(CMD_RESET, 0, 0))?;
    Ok(())
}

pub fn read_rate(device: &Device) -> io::Result<ReportRate> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    let code = read_value(&mut port, ADDR_REPORT_RATE)?;
    report_rate_for_config(code).ok_or_else(|| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("Unknown polling rate code {code}"),
        )
    })
}

pub fn apply_rate(device: &Device, rate: ReportRate) -> io::Result<ReportRate> {
    if !REPORT_RATES.contains(&rate) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Unknown polling rate",
        ));
    }
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    set_value(&mut port, ADDR_REPORT_RATE, rate.config_value)?;
    Ok(rate)
}

pub fn apply_dpi_stage_on(port: &mut impl Reports, stage: usize, dpi: u16) -> io::Result<()> {
    if stage >= 6 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "DPI stage must be 0..=5",
        ));
    }
    let enc = encode_dpi(dpi).map_err(|msg| io::Error::new(ErrorKind::InvalidInput, msg))?;
    let current_max = read_value(port, ADDR_MAX_DPI)?;
    if current_max <= stage as u8 {
        set_value(port, ADDR_MAX_DPI, 6)?;
    }
    let addr = ADDR_DPI_BASE + (stage as u16) * 4;
    set_payload(port, addr, [enc.x, enc.y, enc.ex])?;
    exchange(port, write_value_request(ADDR_CURRENT_DPI, stage as u8))?;
    if read_value(port, ADDR_CURRENT_DPI)? != stage as u8 {
        return Err(io::Error::other(
            "The mouse returned a different active DPI stage after applying",
        ));
    }
    Ok(())
}

pub fn apply_dpi_stage(device: &Device, stage: usize, dpi: u16) -> io::Result<()> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    apply_dpi_stage_on(&mut port, stage, dpi)
}

pub fn read_profile(device: &Device) -> io::Result<Profile> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    read_profile_on(&mut port)
}

pub fn apply_profile(device: &Device, profile: &Profile) -> io::Result<()> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    apply_profile_on(&mut port, profile)
}

pub fn read_status(device: &Device) -> io::Result<DeviceStatus> {
    read_status_on(&mut os::open(device)?)
}

pub fn set_config_slot(device: &Device, slot: u8) -> io::Result<()> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    set_config_slot_on(&mut port, slot)
}

pub fn reset_defaults(device: &Device) -> io::Result<()> {
    let mut port = os::open(device)?;
    ensure_online_on(&mut port)?;
    reset_defaults_on(&mut port)
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|t| !t.is_zero())
        .ok_or_else(|| io::Error::new(ErrorKind::TimedOut, "Timed out waiting for the mouse"))
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::thread;

    pub(super) fn wrap_open_error(device: &Device, err: io::Error) -> io::Error {
        if err.kind() == ErrorKind::PermissionDenied {
            io::Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "{err}. Install udev/70-armamouse.rules to /etc/udev/rules.d/ and reload udev to grant access to {}",
                    device.path.display()
                ),
            )
        } else {
            err
        }
    }

    pub(super) fn open(device: &Device) -> io::Result<File> {
        // O_NONBLOCK keeps hardware I/O and unplug handling within the deadline.
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0o4000)
            .open(&device.path)
            .map_err(|err| wrap_open_error(device, err))
    }

    fn until<T>(deadline: Instant, mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        loop {
            let wait = remaining(deadline)?;
            match attempt() {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(wait.min(Duration::from_millis(3)))
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }

    impl Reports for File {
        fn send(&mut self, frame: &Frame, deadline: Instant) -> io::Result<()> {
            if until(deadline, || self.write(frame))? == frame.len() {
                Ok(())
            } else {
                Err(io::Error::new(
                    ErrorKind::WriteZero,
                    "Incomplete HID report write",
                ))
            }
        }
        fn receive(&mut self, deadline: Instant) -> io::Result<Frame> {
            let mut frame = [0; 17];
            loop {
                let n = until(deadline, || self.read(&mut frame))?;
                if n == 0 {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "Mouse disconnected",
                    ));
                }
                if frame[0] != 8 {
                    continue;
                }
                if n != frame.len() {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "Incomplete mouse reply",
                    ));
                }
                return Ok(frame);
            }
        }
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::ptr;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offsets: [u32; 2],
        event: RawHandle,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(
            attributes: *const c_void,
            manual: i32,
            initial: i32,
            name: *const u16,
        ) -> RawHandle;
        fn ReadFile(
            file: RawHandle,
            data: *mut u8,
            size: u32,
            count: *mut u32,
            op: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            file: RawHandle,
            data: *const u8,
            size: u32,
            count: *mut u32,
            op: *mut Overlapped,
        ) -> i32;
        fn WaitForSingleObject(handle: RawHandle, millis: u32) -> u32;
        fn GetOverlappedResult(
            file: RawHandle,
            op: *mut Overlapped,
            count: *mut u32,
            wait: i32,
        ) -> i32;
        fn CancelIoEx(file: RawHandle, op: *mut Overlapped) -> i32;
    }

    pub(super) fn open(device: &Device) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0x4000_0000)
            .open(&device.path)
    }

    fn transfer(file: &File, frame: &mut Frame, write: bool, deadline: Instant) -> io::Result<()> {
        let wait = remaining(deadline)?.as_millis().max(1) as u32;
        // The event, operation and buffer outlive the pending request, including cancellation.
        unsafe {
            let handle = CreateEventW(ptr::null(), 1, 0, ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let event = OwnedHandle::from_raw_handle(handle);
            let mut op = Overlapped {
                internal: 0,
                internal_high: 0,
                offsets: [0; 2],
                event: event.as_raw_handle(),
            };
            let handle = file.as_raw_handle();
            let mut count = 0;
            let started = if write {
                WriteFile(handle, frame.as_ptr(), 17, &mut count, &mut op)
            } else {
                ReadFile(handle, frame.as_mut_ptr(), 17, &mut count, &mut op)
            };
            if started == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(997) {
                    return Err(error);
                }
                let status = WaitForSingleObject(event.as_raw_handle(), wait);
                if status != 0 {
                    let error = if status == 258 {
                        io::Error::new(ErrorKind::TimedOut, "Mouse response timed out")
                    } else {
                        io::Error::last_os_error()
                    };
                    CancelIoEx(handle, &mut op);
                    GetOverlappedResult(handle, &mut op, &mut count, 1);
                    return Err(error);
                }
            }
            if GetOverlappedResult(handle, &mut op, &mut count, 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            if count != 17 {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "Incomplete mouse report",
                ));
            }
        }
        Ok(())
    }

    impl Reports for File {
        fn send(&mut self, frame: &Frame, deadline: Instant) -> io::Result<()> {
            let mut outgoing = *frame;
            transfer(self, &mut outgoing, true, deadline)
        }
        fn receive(&mut self, deadline: Instant) -> io::Result<Frame> {
            let mut frame = [0; 17];
            transfer(self, &mut frame, false, deadline)?;
            Ok(frame)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod os {
    use super::*;
    pub(super) struct Unsupported;
    fn unsupported() -> io::Error {
        io::Error::new(
            ErrorKind::Unsupported,
            "Mouse USB access requires Windows or Linux",
        )
    }
    pub(super) fn open(_: &Device) -> io::Result<Unsupported> {
        Err(unsupported())
    }
    impl Reports for Unsupported {
        fn send(&mut self, _: &Frame, _: Instant) -> io::Result<()> {
            Err(unsupported())
        }
        fn receive(&mut self, _: Instant) -> io::Result<Frame> {
            Err(unsupported())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    #[derive(Default)]
    struct Mock {
        sent: Vec<Frame>,
        incoming: VecDeque<Frame>,
    }
    impl Reports for Mock {
        fn send(&mut self, f: &Frame, _: Instant) -> io::Result<()> {
            self.sent.push(*f);
            Ok(())
        }
        fn receive(&mut self, _: Instant) -> io::Result<Frame> {
            self.incoming
                .pop_front()
                .ok_or_else(|| io::ErrorKind::TimedOut.into())
        }
    }
    fn reply(code: u8) -> Frame {
        let mut f = write_value_request(0, code);
        f[1] = 8;
        f[16] = checksum(&f[..16]);
        f
    }
    #[test]
    fn rate_packets_match_dll_layout() {
        assert_eq!(
            request(8, 0, 1),
            [8, 8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x44]
        );
        assert_eq!(
            write_value_request(0, 4),
            [8, 7, 0, 0, 0, 2, 4, 0x51, 0, 0, 0, 0, 0, 0, 0, 0, 0xef]
        );
    }
    #[test]
    fn writes_only_after_a_valid_read_and_requires_readback() {
        let mut mock = Mock::default();
        mock.incoming
            .extend([reply(1), write_value_request(0, 4), reply(1)]);
        assert!(set_value(&mut mock, 0, 4).is_err());
        assert_eq!(
            mock.sent,
            [
                request(8, 0, 2),
                write_value_request(0, 4),
                request(8, 0, 2)
            ]
        );
        let mut damaged = reply(1);
        damaged[7] ^= 1;
        damaged[16] = checksum(&damaged[..16]);
        mock.incoming.push_back(damaged);
        mock.sent.clear();
        assert!(set_value(&mut mock, 0, 4).is_err());
        assert_eq!(mock.sent.len(), 1);
    }

    struct FlashSim {
        flash: [u8; 0x300],
        online: bool,
        battery: u8,
        charging: bool,
        version: (u8, u8),
        slot: u8,
        resets: usize,
        pending: VecDeque<Frame>,
    }

    impl FlashSim {
        fn new() -> Self {
            Self {
                flash: [0xff; 0x300],
                online: true,
                battery: 85,
                charging: false,
                version: (1, 0x05),
                slot: 0,
                resets: 0,
                pending: VecDeque::new(),
            }
        }

        fn write_checked(&mut self, addr: u16, data: &[u8]) {
            let a = usize::from(addr);
            self.flash[a..a + data.len()].copy_from_slice(data);
            self.flash[a + data.len()] = checksum(data);
        }
    }

    impl Reports for FlashSim {
        fn send(&mut self, frame: &Frame, _: Instant) -> io::Result<()> {
            let addr = u16::from_be_bytes([frame[3], frame[4]]) as usize;
            let len = usize::from(frame[5]);
            let mut resp = [0u8; 17];
            resp[0] = 8;
            resp[1] = frame[1];
            match frame[1] {
                CMD_ONLINE => resp[6] = u8::from(self.online),
                CMD_BATTERY => {
                    resp[6] = self.battery;
                    resp[7] = u8::from(self.charging);
                }
                CMD_READ_CONFIG => resp[6] = self.slot,
                CMD_SET_CONFIG => {
                    self.slot = frame[6];
                    resp[6] = self.slot;
                }
                CMD_READ_VERSION => {
                    resp[6] = self.version.0;
                    resp[7] = self.version.1;
                }
                CMD_RESET => {
                    self.resets += 1;
                }
                CMD_READ_FLASH => {
                    resp[3..5].copy_from_slice(&frame[3..5]);
                    resp[5] = frame[5];
                    let copy_len = if len == 1 { 2 } else { len };
                    resp[6..6 + copy_len].copy_from_slice(&self.flash[addr..addr + copy_len]);
                }
                CMD_WRITE_FLASH => {
                    self.flash[addr..addr + len].copy_from_slice(&frame[6..6 + len]);
                    resp = *frame;
                }
                _ => {}
            }
            resp[16] = checksum(&resp[..16]);
            self.pending.push_back(resp);
            Ok(())
        }

        fn receive(&mut self, _: Instant) -> io::Result<Frame> {
            self.pending
                .pop_front()
                .ok_or_else(|| io::ErrorKind::TimedOut.into())
        }
    }

    #[test]
    fn reads_and_applies_full_profile_and_status_against_flash_simulator() {
        let mut sim = FlashSim::new();
        sim.write_checked(ADDR_REPORT_RATE, &[4]); // 250 Hz
        sim.write_checked(ADDR_MAX_DPI, &[6]);
        sim.write_checked(ADDR_CURRENT_DPI, &[2]);
        sim.write_checked(ADDR_SILENCE_HEIGHT, &[3]); // 0.7 mm
        sim.write_checked(ADDR_DEBOUNCE, &[8]);
        sim.write_checked(ADDR_MOTION_SYNC, &[1]);
        sim.write_checked(ADDR_ANGLE_SNAPPING, &[0]);
        sim.write_checked(ADDR_RIPPLE_CONTROL, &[1]);
        for (i, dpi) in [800u16, 1200, 2400, 10000, 16000, 30000]
            .into_iter()
            .enumerate()
        {
            let enc = encode_dpi(dpi).unwrap();
            sim.write_checked(ADDR_DPI_BASE + (i as u16) * 4, &[enc.x, enc.y, enc.ex]);
        }
        sim.write_checked(ADDR_KEYS_BASE, &[0x01, 0x01, 0x00]); // LeftClick
        sim.write_checked(ADDR_KEYS_BASE + 4, &[0x01, 0x02, 0x00]); // RightClick
        sim.write_checked(ADDR_KEYS_BASE + 8, &[0x01, 0x04, 0x00]); // WheelClick
        sim.write_checked(ADDR_KEYS_BASE + 12, &[0x01, 0x08, 0x00]); // Back
        sim.write_checked(ADDR_KEYS_BASE + 16, &[0x05, 0x00, 0x00]); // Media
        let mute_sc = encode_shortcut_consumer_usage(0x00e2);
        sim.flash[0x100 + 4 * 0x20..0x100 + 4 * 0x20 + 8].copy_from_slice(&mute_sc);
        sim.write_checked(ADDR_KEYS_BASE + 20, &[0x02, 0x01, 0x00]); // DpiCycle

        let status = read_status_on(&mut sim).unwrap();
        assert_eq!(
            status,
            DeviceStatus {
                online: true,
                battery_percent: Some(85),
                charging: false,
                firmware_version: Some((1, 0x05)),
                hardware_slot: Some(0),
            }
        );
        assert_eq!(status.firmware_label().as_deref(), Some("v1.05"));

        let loaded = read_profile_on(&mut sim).unwrap();
        assert_eq!(loaded.rate_hz, Some(250));
        assert_eq!(loaded.active_stage, Some(2));
        assert_eq!(loaded.lift_off, Some(LiftOff::Low));
        assert_eq!(loaded.debounce, Some(8));
        assert_eq!(loaded.motion_sync, Some(true));
        assert_eq!(loaded.angle_snapping, Some(false));
        assert_eq!(loaded.ripple_control, Some(true));
        assert_eq!(loaded.dpi, [800, 1200, 2400, 10000, 16000, 30000]);
        assert_eq!(
            loaded.buttons,
            [
                ButtonAction::LeftClick,
                ButtonAction::RightClick,
                ButtonAction::WheelClick,
                ButtonAction::Back,
                ButtonAction::Mute,
                ButtonAction::DpiCycle,
            ]
        );

        let mut target = loaded.clone();
        target.rate_hz = Some(4000);
        target.active_stage = Some(4);
        target.set_dpi(5, 32000).unwrap();
        target.lift_off = Some(LiftOff::High);
        target.set_debounce(Some(4)).unwrap();
        target.motion_sync = Some(false);
        target.angle_snapping = Some(true);
        target.ripple_control = Some(false);
        target.bind(4, ButtonAction::VolumeUp).unwrap();

        apply_profile_on(&mut sim, &target).unwrap();
        assert_eq!(read_profile_on(&mut sim).unwrap(), target);

        set_config_slot_on(&mut sim, 2).unwrap();
        assert_eq!(read_status_on(&mut sim).unwrap().hardware_slot, Some(2));

        reset_defaults_on(&mut sim).unwrap();
        assert_eq!(sim.resets, 1);

        apply_dpi_stage_on(&mut sim, 3, 28000).unwrap();
        let after_dpi = read_profile_on(&mut sim).unwrap();
        assert_eq!(after_dpi.active_stage, Some(3));
        assert_eq!(after_dpi.dpi[3], 28000);

        sim.online = false;
        let offline_status = read_status_on(&mut sim).unwrap();
        assert!(!offline_status.online);
        assert_eq!(offline_status.battery_percent, None);
        assert_eq!(
            ensure_online_on(&mut sim).unwrap_err().kind(),
            ErrorKind::NotConnected
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_permission_denied_mentions_udev_rules() {
        let dev = Device {
            connection: crate::devices::Connection::Wireless,
            path: "/dev/hidraw1".into(),
        };
        let err = os::wrap_open_error(&dev, io::Error::from(ErrorKind::PermissionDenied));
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("70-armamouse.rules"));
    }
}
