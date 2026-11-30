//! Automatisch herausfinden, wie das angesteckte Auto erreichbar ist:
//! über einen CAN-Adapter (SocketCAN) oder über DoIP (Ethernet).
//!
//! Beide Suchen laufen gleichzeitig und fragen nur lesend:
//! - **CAN:** jede eingeschaltete CAN-Schnittstelle wie bei der
//!   Fahrzeug-Erkennung ([`crate::erkennung::suchen`]): Kombi nach der
//!   Fahrgestellnummer, sonst OBD Mode 09.
//! - **DoIP:** UDP-Rundruf „Vehicle Identification Request“ an Port 13400,
//!   über die Rundruf-Adresse jeder Netzwerkkarte (sonst ginge er nur über
//!   die Karte mit der Standardroute hinaus, nicht über den USB-Ethernet-Adapter).
//!
//! Antworten beide, ist es dasselbe Auto (DoIP und CAN liegen auf
//! verschiedenen Pins der OBD-Buchse). Dann wird DoIP vorgeschlagen: Neuere
//! Autos erlauben darüber den Zugriff auf alle Steuergeräte. Es spricht danach
//! trotzdem immer nur eine Verbindung mit dem Auto.

use crate::transport::Backend;
use crate::tr;
use std::time::Duration;

/// Wie lange auf DoIP-Antworten gewartet wird (Gateways antworten in < 0,5 s).
const DOIP_WARTEN: Duration = Duration::from_millis(1200);
/// Kürzer für die laufende Erkennung in der Oberfläche (alle paar Sekunden).
pub const DOIP_WARTEN_KURZ: Duration = Duration::from_millis(700);

/// Ein gefundener Zugang zum Auto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zugang {
    /// CAN-Schnittstelle (z. B. "can0")
    Can { iface: String },
    /// DoIP-Gateway: IP-Adresse und logische Adresse
    Doip { adresse: String, logisch: u16 },
}

/// Ein Fund mit Fahrgestellnummer (falls lesbar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Treffer {
    pub zugang: Zugang,
    pub vin: Option<String>,
}

impl Treffer {
    /// Transport-Name und Wert für Schnittstelle/Port (wie in CLI und Oberfläche).
    pub fn backend(&self) -> Backend {
        match &self.zugang {
            Zugang::Can { iface } => Backend::SocketCan { iface: iface.clone() },
            Zugang::Doip { adresse, .. } => Backend::Doip { addr: adresse.clone() },
        }
    }

    pub fn text(&self) -> String {
        let vin = self.vin.as_deref().map(|v| format!(", VIN {v}")).unwrap_or_default();
        match &self.zugang {
            Zugang::Can { iface } => tr!("CAN über {a}{v}", a = iface, v = vin),
            Zugang::Doip { adresse, logisch } => tr!("DoIP über {a} (Gateway 0x{l}){v}", a = adresse, l = format!("{logisch:04X}"), v = vin),
        }
    }
}

/// Ergebnis der Suche: Funde und Hinweise (z. B. „can0 ist ausgeschaltet“).
#[derive(Debug, Clone, Default)]
pub struct Ergebnis {
    pub treffer: Vec<Treffer>,
    pub hinweise: Vec<String>,
}

impl Ergebnis {
    /// Der vorgeschlagene Zugang: DoIP vor CAN, sonst der erste Fund.
    pub fn vorschlag(&self) -> Option<&Treffer> {
        self.treffer.iter().find(|t| matches!(t.zugang, Zugang::Doip { .. })).or_else(|| self.treffer.first())
    }
}

/// Rundruf-Adressen aller IPv4-Netzwerkkarten (ohne Loopback), dazu immer
/// 255.255.255.255. Bei Karten ohne Adresse (Kabel ab) gibt es keine.
#[cfg_attr(not(unix), allow(clippy::vec_init_then_push))]
pub fn rundruf_adressen() -> Vec<String> {
    let mut v = Vec::new();
    #[cfg(unix)]
    // SAFETY: getifaddrs liefert eine verkettete Liste, die bis freeifaddrs
    // gültig bleibt; es werden nur Zeiger gelesen, die nicht null sind.
    unsafe {
        let mut liste: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut liste) == 0 {
            let mut p = liste;
            while !p.is_null() {
                let e = &*p;
                p = e.ifa_next;
                if e.ifa_addr.is_null() || e.ifa_netmask.is_null() || e.ifa_flags & libc::IFF_LOOPBACK as libc::c_uint != 0 || e.ifa_flags & libc::IFF_UP as libc::c_uint == 0 {
                    continue;
                }
                if i32::from((*e.ifa_addr).sa_family) != libc::AF_INET {
                    continue;
                }
                let a = &*(e.ifa_addr as *const libc::sockaddr_in);
                let m = &*(e.ifa_netmask as *const libc::sockaddr_in);
                let rundruf = std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr) | !u32::from_be(m.sin_addr.s_addr));
                let s = rundruf.to_string();
                if !v.contains(&s) {
                    v.push(s);
                }
            }
            libc::freeifaddrs(liste);
        }
    }
    v.push("255.255.255.255".to_string());
    v
}

/// DoIP-Gateways suchen (über alle Karten).
pub fn doip_suchen(ziele: &[String], warten: Duration) -> Vec<Treffer> {
    crate::doip::suchen_mehrere(ziele, warten)
        .unwrap_or_default()
        .into_iter()
        .map(|f| Treffer {
            vin: (f.vin.len() == 17 && f.vin.chars().all(|c| c.is_ascii_alphanumeric())).then(|| f.vin.clone()),
            zugang: Zugang::Doip { adresse: f.adresse, logisch: f.logisch },
        })
        .collect()
}

/// Welche CAN-Schnittstelle die laufende Erkennung fragen soll: die gewählte,
/// wenn sie da und eingeschaltet ist, sonst die erste echte eingeschaltete
/// (z. B. wenn der Adapter nach dem Umstecken `can1` heißt).
pub fn can_schnittstelle(gewaehlt: Option<&str>) -> Option<String> {
    let alle = crate::connect::can_interfaces();
    if let Some(g) = gewaehlt {
        if alle.iter().any(|(n, an, _)| n == g && *an) {
            return Some(g.to_string());
        }
    }
    alle.into_iter().find(|(n, an, _)| *an && !n.starts_with("vcan")).map(|(n, ..)| n)
}

/// CAN-Schnittstellen abfragen. Virtuelle (vcan) zählen nicht als Auto.
fn can_suchen(hinweise: &mut Vec<String>) -> Vec<Treffer> {
    let mut out = Vec::new();
    for (iface, an, _) in crate::connect::can_interfaces() {
        if iface.starts_with("vcan") {
            continue;
        }
        if !an {
            hinweise.push(tr!("{a} ist ausgeschaltet — erst einschalten (ip link set {a} up type can bitrate 500000)", a = iface));
            continue;
        }
        let be = Backend::SocketCan { iface: iface.clone() };
        if let Some(f) = crate::erkennung::suchen(&be) {
            out.push(Treffer { zugang: Zugang::Can { iface }, vin: f.vin });
        }
    }
    out
}

/// Beide Suchen gleichzeitig (nur lesen). Dauert etwa 1–2 Sekunden.
pub fn erkennen() -> Ergebnis {
    let ziele = rundruf_adressen();
    let (doip, (can, mut hinweise)) = std::thread::scope(|s| {
        let d = s.spawn(|| doip_suchen(&ziele, DOIP_WARTEN));
        let mut h = Vec::new();
        let c = can_suchen(&mut h);
        (d.join().unwrap_or_default(), (c, h))
    });
    let mut treffer = doip;
    treffer.extend(can);
    if treffer.is_empty() {
        if !crate::can::VERFUEGBAR || crate::connect::can_interfaces().iter().all(|(n, ..)| n.starts_with("vcan")) {
            hinweise.push(tr!("Kein CAN-Adapter gefunden."));
        }
        if ziele.len() <= 1 {
            hinweise.push(tr!("Keine Netzwerkkarte mit IP-Adresse — für DoIP beim USB-Ethernet-Adapter „Nur Link-Local“ einstellen."));
        }
        hinweise.push(tr!("Kein Auto antwortet — Zündung an und Kabel richtig gesteckt?"));
    }
    Ergebnis { treffer, hinweise }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    /// Simuliertes Gateway: antwortet auf die Fahrzeug-Anfrage mit VIN.
    fn gateway() -> String {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let adr = s.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            if let Ok((_, von)) = s.recv_from(&mut buf) {
                let mut nutz = b"WVWZZZTEST0000001".to_vec();
                nutz.extend_from_slice(&0x1010u16.to_be_bytes());
                nutz.extend_from_slice(&[0; 13]);
                let _ = s.send_to(&crate::doip::nachricht(crate::doip::typ::FAHRZEUG_ANTWORT, &nutz), von);
            }
        });
        adr
    }

    #[test]
    fn doip_gateway_wird_gefunden() {
        // ein unerreichbares Ziel darf die Suche nicht abbrechen
        let t = doip_suchen(&["127.0.0.1:1".into(), gateway()], Duration::from_millis(600));
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].vin.as_deref(), Some("WVWZZZTEST0000001"));
        assert_eq!(t[0].zugang, Zugang::Doip { adresse: "127.0.0.1".into(), logisch: 0x1010 });
        assert!(matches!(t[0].backend(), Backend::Doip { ref addr } if addr == "127.0.0.1"));
    }

    #[test]
    fn doip_wird_vor_can_vorgeschlagen() {
        let can = Treffer { zugang: Zugang::Can { iface: "can0".into() }, vin: None };
        let doip = Treffer { zugang: Zugang::Doip { adresse: "169.254.1.10".into(), logisch: 0x1010 }, vin: None };
        let e = Ergebnis { treffer: vec![can.clone(), doip.clone()], hinweise: vec![] };
        assert_eq!(e.vorschlag(), Some(&doip));
        let e = Ergebnis { treffer: vec![can.clone()], hinweise: vec![] };
        assert_eq!(e.vorschlag(), Some(&can));
        assert_eq!(Ergebnis::default().vorschlag(), None);
    }

    #[test]
    fn rundruf_hat_immer_die_allgemeine_adresse() {
        let a = rundruf_adressen();
        assert_eq!(a.last().map(String::as_str), Some("255.255.255.255"));
        assert!(!a.iter().any(|x| x.starts_with("127.")), "Loopback nicht dabei: {a:?}");
    }
}
