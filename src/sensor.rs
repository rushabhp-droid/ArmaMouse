use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReportRate {
    pub hz: u16,
    pub config_value: u8,
}

impl fmt::Display for ReportRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.hz)
    }
}

impl ReportRate {
    const fn new(hz: u16, config_value: u8) -> Self {
        Self { hz, config_value }
    }

    pub fn interval_ms(self) -> f32 {
        1000.0 / f32::from(self.hz)
    }
}

// Order and values come from sensor.ReportRates in the installer payload.
pub const REPORT_RATES: [ReportRate; 7] = [
    ReportRate::new(125, 8),
    ReportRate::new(250, 4),
    ReportRate::new(500, 2),
    ReportRate::new(1000, 1),
    ReportRate::new(2000, 16),
    ReportRate::new(4000, 32),
    ReportRate::new(8000, 64),
];

/// Maximum debounce table index verified in Kreo ARMA (`0..=11`, default `8`).
pub const DEBOUNCE_MAX_INDEX: u8 = 11;

/// Wire encoding of one DPI stage `(xDPI, yDPI, DPIex)` at flash `0x0c + stage * 4`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DpiEncoding {
    pub x: u8,
    pub y: u8,
    pub ex: u8,
}

/// Returns the matching [`ReportRate`] for a polling frequency in Hz.
pub fn report_rate_for_hz(hz: u16) -> Option<ReportRate> {
    REPORT_RATES.iter().copied().find(|rate| rate.hz == hz)
}

/// Returns the matching [`ReportRate`] for a raw flash `reportRate` byte.
pub fn report_rate_for_config(value: u8) -> Option<ReportRate> {
    REPORT_RATES
        .iter()
        .copied()
        .find(|rate| rate.config_value == value)
}

/// Validates a PAW3395 DPI stage (`50..=26000` step 50 or `26100..=32000` step 100).
pub fn valid_dpi(value: u16) -> bool {
    match value {
        50..=26000 => value.is_multiple_of(50),
        26100..=32000 => value.is_multiple_of(100),
        _ => false,
    }
}

/// Encodes a validated DPI value into PAW3395 flash bytes `(xDPI, yDPI, DPIex)`.
pub fn encode_dpi(dpi: u16) -> Result<DpiEncoding, String> {
    if !valid_dpi(dpi) {
        return Err("Use 50–26000 DPI in steps of 50 or 26100–32000 DPI in steps of 100.".into());
    }
    let (step, high_range_bits) = if dpi > 26000 {
        (100u16, 0x11u8)
    } else {
        (50u16, 0u8)
    };
    let raw = (dpi / step) - 1;
    let hi = ((raw >> 8) as u8) & 0x03;
    let ex = high_range_bits | (hi << 6) | (hi << 2);
    let low = (raw & 0xff) as u8;
    Ok(DpiEncoding { x: low, y: low, ex })
}

/// Decodes PAW3395 flash bytes `(xDPI, _yDPI, DPIex)` into DPI.
pub fn decode_dpi(x: u8, _y: u8, ex: u8) -> u16 {
    let raw = u16::from(x) | ((u16::from(ex) & 0xc0) << 2);
    let base_step = if (ex & 0x22) > 0 { 100u16 } else { 50u16 };
    let mut dpi = (raw + 1) * base_step;
    if (ex & 0x11) > 0 {
        dpi *= 2;
    }
    dpi
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_are_derived_from_frequency_including_high_rates() {
        for (rate, expected) in REPORT_RATES.iter().zip([8., 4., 2., 1., 0.5, 0.25, 0.125]) {
            assert_eq!(rate.interval_ms(), expected);
        }
    }

    #[test]
    fn dpi_encoding_roundtrips_all_valid_steps() {
        for dpi in (50..=26000).step_by(50).chain((26100..=32000).step_by(100)) {
            let encoded = encode_dpi(dpi).expect("valid DPI should encode");
            assert_eq!(decode_dpi(encoded.x, encoded.y, encoded.ex), dpi);
        }
        assert!(encode_dpi(26050).is_err());
        assert!(encode_dpi(32100).is_err());
    }

    #[test]
    fn dpi_encoding_matches_reference_binary_vectors() {
        // Verified against Kreo ARMA Sensor::WriteDPI (0x1400140d0) and HexToDpi:
        // 800 DPI -> raw 15 (0x0f), ex 0x00
        assert_eq!(
            encode_dpi(800).unwrap(),
            DpiEncoding {
                x: 0x0f,
                y: 0x0f,
                ex: 0x00
            }
        );
        // 26000 DPI -> raw 519 (0x207), ex 0x88
        assert_eq!(
            encode_dpi(26000).unwrap(),
            DpiEncoding {
                x: 0x07,
                y: 0x07,
                ex: 0x88
            }
        );
        // 30000 DPI -> raw 299 (0x12b), ex 0x55
        assert_eq!(
            encode_dpi(30000).unwrap(),
            DpiEncoding {
                x: 0x2b,
                y: 0x2b,
                ex: 0x55
            }
        );
    }
}
