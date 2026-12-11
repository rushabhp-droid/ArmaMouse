//! Desktop notification delivery via `notify-send` with `gdbus` D-Bus fallback.
use std::io;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }

    const fn freedesktop_level(self) -> &'static str {
        match self {
            Self::Low => "0",
            Self::Normal => "1",
            Self::Critical => "2",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub urgency: Urgency,
    pub summary: String,
    pub body: String,
}

pub trait Notifier {
    fn send(&mut self, notification: &Notification) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub struct DesktopNotifier;

impl Notifier for DesktopNotifier {
    fn send(&mut self, notification: &Notification) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            match Command::new("notify-send")
                .args([
                    "-a",
                    "ArmaMouse",
                    "-i",
                    "armamouse",
                    "-u",
                    notification.urgency.as_str(),
                    &notification.summary,
                    &notification.body,
                ])
                .status()
            {
                Ok(status) if status.success() => return Ok(()),
                Ok(status) => {
                    return Err(io::Error::other(format!(
                        "notify-send exited with status {status}"
                    )));
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }

            let hints = format!(
                "{{\"urgency\": <byte {}>}}",
                notification.urgency.freedesktop_level()
            );
            let status = Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    "org.freedesktop.Notifications",
                    "--object-path",
                    "/org/freedesktop/Notifications",
                    "--method",
                    "org.freedesktop.Notifications.Notify",
                    "ArmaMouse",
                    "0",
                    "armamouse",
                    &notification.summary,
                    &notification.body,
                    "[]",
                    &hints,
                    "-1",
                ])
                .status()?;
            if !status.success() {
                return Err(io::Error::other(format!(
                    "gdbus notification call exited with status {status}"
                )));
            }
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = notification;
            Ok(())
        }
    }
}
