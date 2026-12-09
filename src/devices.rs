//! ARMA control interfaces identified by the installer's [Option] settings.
use std::{fmt, io, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Wired,
    Wireless,
}

impl fmt::Display for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Wired => "Wired mouse",
            Self::Wireless => "Wireless receiver",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub connection: Connection,
    pub path: PathBuf,
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {}", self.connection, self.path.display())
    }
}

fn connection(vendor: u32, product: u32) -> Option<Connection> {
    match (vendor, product) {
        (0x3554, 0xf511) => Some(Connection::Wired),
        (0x3554, 0xf512) => Some(Connection::Wireless),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn linux_connection(uevent: &str, interface: &str) -> Option<Connection> {
    if u8::from_str_radix(interface.trim(), 16).ok()? != 1 {
        return None;
    }
    let mut fields = uevent
        .lines()
        .find_map(|s| s.strip_prefix("HID_ID="))?
        .split(':');
    let mut number = || u32::from_str_radix(fields.next()?, 16).ok();
    if number()? != 3 {
        return None;
    }
    let found = connection(number()?, number()?);
    found.filter(|_| fields.next().is_none())
}

#[cfg(target_os = "linux")]
pub fn discover() -> io::Result<Vec<Device>> {
    use std::{fs, path::Path};
    let mut devices = Vec::new();
    for entry in fs::read_dir("/sys/class/hidraw")? {
        let entry = entry?;
        let device = entry.path().join("device");
        let load = || -> io::Result<Option<Connection>> {
            let uevent = fs::read_to_string(device.join("uevent"))?;
            let interface = fs::read_to_string(device.join("../bInterfaceNumber"))?;
            Ok(linux_connection(&uevent, &interface))
        };
        match load() {
            Ok(Some(connection)) => devices.push(Device {
                path: Path::new("/dev").join(entry.file_name()),
                connection,
            }),
            Ok(None) => {}
            // Non-USB HID devices have no USB interface number. Devices can also
            // disappear between listing the directory and reading their attributes.
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    devices.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(devices)
}

#[cfg(any(windows, test))]
fn windows_connection(path: &str) -> Option<Connection> {
    let path = path.to_ascii_lowercase();
    let hardware = path.strip_prefix(r"\\?\hid#")?.split_once('#')?.0;
    let mut fields = hardware.split('&');
    let vendor = u32::from_str_radix(fields.next()?.strip_prefix("vid_")?, 16).ok()?;
    let product = u32::from_str_radix(fields.next()?.strip_prefix("pid_")?, 16).ok()?;
    if !fields.eq(["mi_01", "col05"]) {
        return None;
    }
    connection(vendor, product)
}

#[cfg(windows)]
pub fn discover() -> io::Result<Vec<Device>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[link(name = "cfgmgr32")]
    unsafe extern "system" {
        fn CM_Get_Device_Interface_List_SizeW(
            size: *mut u32,
            class: *const Guid,
            instance: *const u16,
            flags: u32,
        ) -> u32;
        fn CM_Get_Device_Interface_ListW(
            class: *const Guid,
            instance: *const u16,
            buffer: *mut u16,
            size: u32,
            flags: u32,
        ) -> u32;
    }

    const HID_CLASS: Guid = Guid {
        data1: 0x4d1e55b2,
        data2: 0xf16f,
        data3: 0x11cf,
        data4: [0x88, 0xcb, 0, 0x11, 0x11, 0, 0, 0x30],
    };

    let check = |code: u32| match code {
        0 => Ok(()),
        _ => Err(io::Error::other(format!(
            "HID enumeration failed (CONFIGRET {code:#x})"
        ))),
    };
    loop {
        let mut size = 0u32;
        // A null instance and zero flags enumerate all present HID interfaces.
        check(unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut size, &HID_CLASS, ptr::null(), 0)
        })?;
        let mut buffer = vec![0u16; size as usize];
        // The allocated buffer contains exactly 'size' UTF-16 code units.
        let code = unsafe {
            CM_Get_Device_Interface_ListW(&HID_CLASS, ptr::null(), buffer.as_mut_ptr(), size, 0)
        };
        if code == 0x1a {
            continue;
        } // CR_BUFFER_SMALL after hotplug.
        check(code)?;
        let mut devices = Vec::new();
        for item in buffer.split(|&c| c == 0).take_while(|s| !s.is_empty()) {
            let path = OsString::from_wide(item);
            if let Some(connection) = windows_connection(&path.to_string_lossy()) {
                devices.push(Device {
                    connection,
                    path: path.into(),
                });
            }
        }
        devices.sort_by(|left, right| left.path.cmp(&right.path));
        return Ok(devices);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn discover() -> io::Result<Vec<Device>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Device discovery requires Linux or Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn matches_only_arma_control_interface_on_usb() {
        let receiver = "HID_ID=0003:00003554:0000F512\nHID_NAME=Compx KREO ARMA";
        assert_eq!(
            linux_connection(receiver, "01\n"),
            Some(Connection::Wireless)
        );
        assert_eq!(
            linux_connection(&receiver.replace("F512", "F511"), "01"),
            Some(Connection::Wired)
        );
        assert_eq!(linux_connection(receiver, "02"), None);
        assert_eq!(
            linux_connection(&receiver.replace("0003:", "0018:"), "01"),
            None
        );
        assert_eq!(
            linux_connection(&receiver.replace("3554", "0000"), "01"),
            None
        );
    }

    #[test]
    fn matches_only_windows_command_collection() {
        let path = r"\\?\HID#VID_3554&PID_F512&MI_01&Col05#7&0000&0&0004#{guid}";
        assert_eq!(windows_connection(path), Some(Connection::Wireless));
        assert_eq!(
            windows_connection(&path.replace("F512", "F511")),
            Some(Connection::Wired)
        );
        for wrong in ["Col01", "Col06", "Col050"] {
            assert_eq!(windows_connection(&path.replace("Col05", wrong)), None);
        }
    }
}
