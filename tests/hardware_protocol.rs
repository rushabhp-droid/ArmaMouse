use armamouse::profile::{ButtonAction, LiftOff, Profile, Workspace};
use armamouse::sensor::encode_dpi;
use armamouse::transport::{
    ADDR_ANGLE_SNAPPING, ADDR_CURRENT_DPI, ADDR_DEBOUNCE, ADDR_DPI_BASE, ADDR_KEYS_BASE,
    ADDR_MAX_DPI, ADDR_MOTION_SYNC, ADDR_REPORT_RATE, ADDR_RIPPLE_CONTROL, ADDR_SILENCE_HEIGHT,
    CMD_BATTERY, CMD_ONLINE, CMD_READ_CONFIG, CMD_READ_FLASH, CMD_READ_VERSION, CMD_RESET,
    CMD_SET_CONFIG, CMD_WRITE_FLASH, Frame, Reports, apply_profile_on, checksum, read_profile_on,
    read_status_on, set_config_slot_on,
};
use std::collections::VecDeque;
use std::io;
use std::time::Instant;

struct VirtualMouse {
    slots: [[u8; 0x300]; 4],
    active_slot: u8,
    pending: VecDeque<Frame>,
}

impl VirtualMouse {
    fn new() -> Self {
        let mut mouse = Self {
            slots: [[0xff; 0x300]; 4],
            active_slot: 0,
            pending: VecDeque::new(),
        };
        for slot in 0..4u8 {
            mouse.active_slot = slot;
            mouse.seed_defaults(slot);
        }
        mouse.active_slot = 0;
        mouse
    }

    fn seed_checked(&mut self, addr: u16, payload: &[u8]) {
        let flash = &mut self.slots[usize::from(self.active_slot)];
        let a = usize::from(addr);
        flash[a..a + payload.len()].copy_from_slice(payload);
        flash[a + payload.len()] = checksum(payload);
    }

    fn seed_defaults(&mut self, slot: u8) {
        self.seed_checked(ADDR_REPORT_RATE, &[1]); // 1000 Hz
        self.seed_checked(ADDR_MAX_DPI, &[6]);
        self.seed_checked(ADDR_CURRENT_DPI, &[slot]);
        self.seed_checked(ADDR_SILENCE_HEIGHT, &[1]); // 1 mm
        self.seed_checked(ADDR_DEBOUNCE, &[8]);
        self.seed_checked(ADDR_MOTION_SYNC, &[0]);
        self.seed_checked(ADDR_ANGLE_SNAPPING, &[0]);
        self.seed_checked(ADDR_RIPPLE_CONTROL, &[0]);
        for (i, dpi) in [800u16, 1200, 2400, 10000, 16000, 26000]
            .into_iter()
            .enumerate()
        {
            let enc = encode_dpi(dpi).unwrap();
            self.seed_checked(ADDR_DPI_BASE + (i as u16) * 4, &[enc.x, enc.y, enc.ex]);
        }
        self.seed_checked(ADDR_KEYS_BASE, &[0x01, 0x01, 0x00]);
        self.seed_checked(ADDR_KEYS_BASE + 4, &[0x01, 0x02, 0x00]);
        self.seed_checked(ADDR_KEYS_BASE + 8, &[0x01, 0x04, 0x00]);
        self.seed_checked(ADDR_KEYS_BASE + 12, &[0x01, 0x08, 0x00]);
        self.seed_checked(ADDR_KEYS_BASE + 16, &[0x01, 0x10, 0x00]);
        self.seed_checked(ADDR_KEYS_BASE + 20, &[0x02, 0x01, 0x00]);
    }
}

impl Reports for VirtualMouse {
    fn send(&mut self, frame: &Frame, _: Instant) -> io::Result<()> {
        let addr = u16::from_be_bytes([frame[3], frame[4]]) as usize;
        let len = usize::from(frame[5]);
        let mut reply = [0u8; 17];
        reply[0] = 8;
        reply[1] = frame[1];
        match frame[1] {
            CMD_ONLINE => reply[6] = 1,
            CMD_BATTERY => {
                reply[6] = 92;
                reply[7] = 1;
            }
            CMD_READ_CONFIG => reply[6] = self.active_slot,
            CMD_SET_CONFIG => {
                self.active_slot = frame[6];
                reply[6] = self.active_slot;
            }
            CMD_READ_VERSION => {
                reply[6] = 1;
                reply[7] = 0x12;
            }
            CMD_RESET => {
                let s = self.active_slot;
                self.slots[usize::from(s)].fill(0xff);
                self.seed_defaults(s);
            }
            CMD_READ_FLASH => {
                let flash = &self.slots[usize::from(self.active_slot)];
                reply[3..5].copy_from_slice(&frame[3..5]);
                reply[5] = frame[5];
                let count = if len == 1 { 2 } else { len };
                reply[6..6 + count].copy_from_slice(&flash[addr..addr + count]);
            }
            CMD_WRITE_FLASH => {
                let flash = &mut self.slots[usize::from(self.active_slot)];
                flash[addr..addr + len].copy_from_slice(&frame[6..6 + len]);
                reply = *frame;
            }
            _ => {}
        }
        reply[16] = checksum(&reply[..16]);
        self.pending.push_back(reply);
        Ok(())
    }

    fn receive(&mut self, _: Instant) -> io::Result<Frame> {
        self.pending
            .pop_front()
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

#[test]
fn workspace_profile_roundtrips_through_flash_and_hardware_slots() {
    let mut mouse = VirtualMouse::new();
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("profiles.json");

    let mut ws = Workspace::default();
    let mut custom = Profile {
        rate_hz: Some(8000),
        active_stage: Some(5),
        lift_off: Some(LiftOff::Low),
        debounce: Some(3),
        motion_sync: Some(true),
        angle_snapping: Some(true),
        ripple_control: Some(false),
        ..Profile::default()
    };
    custom.set_dpi(5, 31000).unwrap();
    custom.bind(4, ButtonAction::PlayPause).unwrap();
    ws.profiles[1] = custom.clone();
    ws.active = 1;
    ws.save(&store).unwrap();

    let reloaded = Workspace::load(&store).unwrap();
    set_config_slot_on(&mut mouse, 1).unwrap();
    apply_profile_on(&mut mouse, &reloaded.profiles[reloaded.active]).unwrap();

    let status = read_status_on(&mut mouse).unwrap();
    assert!(status.online);
    assert!(status.charging);
    assert_eq!(status.battery_percent, Some(92));
    assert_eq!(status.hardware_slot, Some(1));
    assert_eq!(status.firmware_label().as_deref(), Some("v1.12"));

    let on_device = read_profile_on(&mut mouse).unwrap();
    assert_eq!(on_device.rate_hz, Some(8000));
    assert_eq!(on_device.dpi[5], 31000);
    assert_eq!(on_device.active_stage, Some(5));
    assert_eq!(on_device.lift_off, Some(LiftOff::Low));
    assert_eq!(on_device.debounce, Some(3));
    assert_eq!(on_device.motion_sync, Some(true));
    assert_eq!(on_device.angle_snapping, Some(true));
    assert_eq!(on_device.ripple_control, Some(false));
    assert_eq!(on_device.buttons[4], ButtonAction::PlayPause);

    // Switching back to slot 0 still retains slot 0's separate configuration.
    set_config_slot_on(&mut mouse, 0).unwrap();
    let slot0 = read_profile_on(&mut mouse).unwrap();
    assert_eq!(slot0.rate_hz, Some(1000));
    assert_eq!(slot0.active_stage, Some(0));
}
