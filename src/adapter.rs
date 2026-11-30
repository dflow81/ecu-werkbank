//! Übersicht der angesteckten Adapter: CAN-Schnittstellen, serielle Adapter
//! (KKL/FTDI, ELM327 über USB oder Bluetooth) und Netzwerkkarten für DoIP.
//! Liest nur Systemangaben (/sys, /dev) — es geht nichts auf den Bus.

use crate::limits::Stufe;
use crate::tr;
use std::path::Path;

/// Art des Adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Can,
    Seriell,
    Ethernet,
}

impl Art {
    pub fn name(self) -> String {
        match self {
            Art::Can => tr!("CAN"),
            Art::Seriell => tr!("Seriell"),
            Art::Ethernet => tr!("Ethernet (DoIP)"),
        }
    }
}

/// Ein Adapter mit Zustand und, falls etwas fehlt, einem Hinweis.
#[derive(Debug, Clone)]
pub struct Adapter {
    pub art: Art,
    /// Name im System (can0, /dev/ttyUSB0, enx…)
    pub name: String,
    /// Kurz: Hersteller/Chip, Bitrate, IP-Adresse …
    pub text: String,
    pub stufe: Stufe,
    pub hinweis: Option<String>,
}

fn lesen(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// Hängt das Gerät am USB? (Pfad des Geräts in /sys enthält „usb“)
fn per_usb(sys_geraet: &Path) -> bool {
    std::fs::canonicalize(sys_geraet).is_ok_and(|p| p.to_string_lossy().contains("/usb"))
}

/// Alle Adapter, sortiert nach Art und Name.
pub fn liste() -> Vec<Adapter> {
    let mut v = can();
    v.extend(seriell());
    v.extend(ethernet());
    v
}

fn can() -> Vec<Adapter> {
    crate::connect::can_interfaces()
        .into_iter()
        .map(|(name, an, bitrate)| {
            let virtuell = name.starts_with("vcan");
            let rate = bitrate.map(|b| tr!("{a} kbit/s", a = b / 1000)).unwrap_or_default();
            let zustand = crate::connect::can_state(&name);
            let mut text = if virtuell { tr!("virtuell (ohne Auto)") } else { rate };
            if let Some(z) = &zustand {
                text = format!("{text} · {z}").trim_start_matches(" · ").to_string();
            }
            let (stufe, hinweis) = if !an {
                (Stufe::Warnung, Some(tr!("ausgeschaltet — einschalten: ip link set {a} up type can bitrate 500000", a = name)))
            } else if let Some((s, h)) = zustand
                .as_deref()
                // ERROR-ACTIVE ist der gesunde Zustand; der Hinweis dazu gilt nur nach einer gescheiterten Verbindung
                .filter(|z| *z != "ERROR-ACTIVE")
                .and_then(|z| crate::connect::state_hint(&name, z))
            {
                (s, Some(h))
            } else if virtuell {
                (Stufe::Hinweis, None)
            } else {
                (Stufe::Gut, None)
            };
            Adapter { art: Art::Can, name, text, stufe, hinweis }
        })
        .collect()
}

/// Bekannte USB-Seriell-Chips aus dem Namen unter /dev/serial/by-id.
fn chip(by_id: &str) -> Option<&'static str> {
    let l = by_id.to_ascii_lowercase();
    [("hex-usb", "KKL (HEX-USB)"), ("kkl", "KKL"), ("ftdi", "FTDI"), ("prolific", "Prolific PL2303"), ("cp210", "Silabs CP210x"), ("ch34", "WCH CH340"), ("1a86", "WCH CH340"), ("elm", "ELM327")].into_iter().find(|(k, _)| l.contains(k)).map(|(_, n)| n)
}

fn seriell() -> Vec<Adapter> {
    // feste Namen: /dev/serial/by-id/usb-FTDI_…  →  ../../ttyUSB0
    let mut fest: Vec<(String, String)> = Vec::new();
    for e in std::fs::read_dir("/dev/serial/by-id").into_iter().flatten().flatten() {
        if let Ok(ziel) = std::fs::canonicalize(e.path()) {
            fest.push((ziel.to_string_lossy().to_string(), e.path().to_string_lossy().to_string()));
        }
    }
    let mut out = Vec::new();
    let mut namen: Vec<String> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("ttyUSB") || n.starts_with("ttyACM") || n.starts_with("rfcomm"))
        .collect();
    namen.sort();
    for n in namen {
        let pfad = format!("/dev/{n}");
        let by_id = fest.iter().find(|(z, _)| *z == pfad).map(|(_, b)| b.clone());
        let mut teile = Vec::new();
        if n.starts_with("rfcomm") {
            teile.push(tr!("Bluetooth"));
        }
        if let Some(c) = by_id.as_deref().and_then(chip) {
            teile.push(c.to_string());
        }
        if let Some(b) = &by_id {
            teile.push(tr!("fester Name: {a}", a = b));
        }
        let zugriff = std::fs::OpenOptions::new().read(true).write(true).open(&pfad).is_ok();
        let (stufe, hinweis) = if zugriff {
            (Stufe::Gut, by_id.is_none().then(|| tr!("Name kann sich nach dem Umstecken ändern")).filter(|_| !n.starts_with("rfcomm")))
        } else {
            (Stufe::Warnung, Some(tr!("Keine Berechtigung. Einmalig:  sudo usermod -aG dialout $USER  — danach ab- und wieder anmelden.")))
        };
        out.push(Adapter { art: Art::Seriell, name: pfad, text: teile.join(" · "), stufe, hinweis });
    }
    out
}

/// IPv4-Adressen je Netzwerkkarte.
fn ipv4_adressen() -> Vec<(String, std::net::Ipv4Addr)> {
    // ohne Unix (Windows): keine Abfrage der Netzwerkkarten, die Liste bleibt leer
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut v = Vec::new();
    #[cfg(unix)]
    // SAFETY: wie in autoerkennung::rundruf_adressen — Liste bis freeifaddrs gültig.
    unsafe {
        let mut liste: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut liste) == 0 {
            let mut p = liste;
            while !p.is_null() {
                let e = &*p;
                p = e.ifa_next;
                if e.ifa_addr.is_null() || i32::from((*e.ifa_addr).sa_family) != libc::AF_INET {
                    continue;
                }
                let a = &*(e.ifa_addr as *const libc::sockaddr_in);
                let name = std::ffi::CStr::from_ptr(e.ifa_name).to_string_lossy().to_string();
                v.push((name, std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr))));
            }
            libc::freeifaddrs(liste);
        }
    }
    v
}

fn ethernet() -> Vec<Adapter> {
    let ips = ipv4_adressen();
    let mut out = Vec::new();
    let mut namen: Vec<String> = std::fs::read_dir("/sys/class/net").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    namen.sort();
    for n in namen {
        let basis = Path::new("/sys/class/net").join(&n);
        // nur kabelgebundenes Ethernet mit echtem Gerät (keine Brücken, kein WLAN, kein Docker)
        if lesen(basis.join("type")).as_deref() != Some("1") || basis.join("wireless").exists() || !basis.join("device").exists() {
            continue;
        }
        let usb = per_usb(&basis.join("device"));
        let kabel = lesen(basis.join("carrier")).as_deref() == Some("1");
        let eigene: Vec<String> = ips.iter().filter(|(k, _)| *k == n).map(|(_, a)| a.to_string()).collect();
        let mut teile = vec![if usb { tr!("USB") } else { tr!("eingebaut") }];
        teile.push(if kabel { tr!("Kabel steckt") } else { tr!("kein Kabel / keine Gegenstelle") });
        if !eigene.is_empty() {
            teile.push(eigene.join(", "));
        }
        let (stufe, hinweis) = match (kabel, eigene.is_empty()) {
            (true, false) => (Stufe::Gut, None),
            (true, true) => (Stufe::Warnung, Some(tr!("Keine IP-Adresse — in den Netzwerkeinstellungen für diese Karte „Nur Link-Local“ wählen."))),
            (false, _) if usb => (Stufe::Hinweis, Some(tr!("Für DoIP: OBD-Ethernet-Kabel stecken und Zündung an."))),
            (false, _) => (Stufe::Hinweis, None),
        };
        out.push(Adapter { art: Art::Ethernet, name: n, text: teile.join(" · "), stufe, hinweis });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_werden_erkannt() {
        assert_eq!(chip("usb-FTDI_FT232R_USB_UART_A50285BI-if00-port0"), Some("FTDI"));
        assert_eq!(chip("usb-1a86_USB2.0-Serial-if00-port0"), Some("WCH CH340"));
        assert_eq!(chip("usb-Hersteller_HEX-USB_000001-if00-port0"), Some("KKL (HEX-USB)"));
        assert_eq!(chip("usb-Unbekannt_Gerät"), None);
    }

    #[test]
    fn liste_laeuft_ohne_adapter() {
        // darf auf jedem Rechner laufen, ohne etwas zu senden
        for a in liste() {
            assert!(!a.name.is_empty());
            assert_ne!(a.name, "lo");
        }
    }
}
