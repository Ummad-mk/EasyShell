//! Aggregated battery telemetry for the macOS-style 4-ring Batteries widget:
//! local PC/laptop battery (`power::read`) + paired/connected Bluetooth devices (`bluetooth::read_once` & SetupAPI `btaudio::battery_levels`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Laptop,
    Earbuds,
    Headphones,
    ChargingCase,
    Mouse,
    Keyboard,
    Gamepad,
    Device,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceBattery {
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    pub percent: u8,
    pub charging: bool,
    pub connected: bool,
}

/// Infers device category from Bluetooth/PnP device name for icon rendering.
pub fn classify_kind(name: &str, is_audio: bool) -> DeviceKind {
    let low = name.to_ascii_lowercase();
    if low.contains("case") {
        DeviceKind::ChargingCase
    } else if low.contains("airpods") || low.contains("buds") || low.contains("earbud") || low.contains("pods") || low.contains("wf-") {
        DeviceKind::Earbuds
    } else if low.contains("headphone") || low.contains("headset") || low.contains("wh-") || low.contains("qc") || is_audio {
        DeviceKind::Headphones
    } else if low.contains("mouse") || low.contains("mx master") || low.contains("mx anywhere") || low.contains("trackpad") {
        DeviceKind::Mouse
    } else if low.contains("keyboard") || low.contains("keychron") || low.contains("kbd") {
        DeviceKind::Keyboard
    } else if low.contains("xbox") || low.contains("dualsense") || low.contains("controller") || low.contains("gamepad") {
        DeviceKind::Gamepad
    } else {
        DeviceKind::Device
    }
}

/// Reads current battery levels (host battery first when present, then connected/battery-reporting Bluetooth peripherals).
pub fn read_devices() -> Vec<DeviceBattery> {
    let mut out = Vec::new();
    let host = super::power::read();
    if host.present
        && let Some(pct) = host.percent
    {
        out.push(DeviceBattery {
            key: "host-battery".into(),
            name: "This PC".into(),
            kind: DeviceKind::Laptop,
            percent: pct.min(100),
            charging: host.charging,
            connected: true,
        });
    }

    let bt = super::bluetooth::read_once();
    let needs_fallback = bt.devices.iter().any(|d| d.battery.is_none() && d.address.is_some());
    let raw_levels = if needs_fallback { super::btaudio::battery_levels() } else { Vec::new() };
    let mut seen_addrs: Vec<String> = Vec::new();

    for d in &bt.devices {
        let addr = d.address.clone();
        let pct = d.battery.or_else(|| {
            addr.as_ref().and_then(|a| raw_levels.iter().find(|(ra, _)| ra == a).map(|(_, p)| *p))
        });
        let Some(percent) = pct else { continue };
        if let Some(a) = addr {
            if seen_addrs.contains(&a) {
                continue;
            }
            seen_addrs.push(a);
        }
        out.push(DeviceBattery {
            key: format!("bt-{}", d.address.as_deref().unwrap_or(&d.name)),
            name: d.name.clone(),
            kind: classify_kind(&d.name, d.audio),
            percent: percent.min(100),
            charging: false,
            connected: d.connected,
        });
    }

    // Fallback: include any HID/BLE peripheral SetupAPI battery node not matched to a WinRT listing.
    for (addr, pct) in raw_levels {
        if !seen_addrs.contains(&addr) {
            out.push(DeviceBattery {
                key: format!("bthid-{addr}"),
                name: format!("Bluetooth {}", &addr[addr.len().saturating_sub(4)..]),
                kind: DeviceKind::Device,
                percent: pct.min(100),
                charging: false,
                connected: true,
            });
        }
    }

    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::{DeviceKind, classify_kind};

    #[test]
    fn classifies_common_mac_and_pc_bt_peripherals() {
        assert_eq!(classify_kind("AirPods Pro", true), DeviceKind::Earbuds);
        assert_eq!(classify_kind("AirPods Charging Case", false), DeviceKind::ChargingCase);
        assert_eq!(classify_kind("CMF Headphone Pro", true), DeviceKind::Headphones);
        assert_eq!(classify_kind("MX Master 3S Mouse", false), DeviceKind::Mouse);
        assert_eq!(classify_kind("Keychron K2 Keyboard", false), DeviceKind::Keyboard);
        assert_eq!(classify_kind("Xbox Wireless Controller", false), DeviceKind::Gamepad);
    }
}
