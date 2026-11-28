//! CAN-Mitschnitte in andere Formate umwandeln, damit man sie mit gängigen
//! Werkzeugen ansehen kann:
//!
//! - **PCAP** (Linktyp 227 = SocketCAN) — öffnet Wireshark direkt
//! - **ASC** (Vector-ASCII) — lesen viele CAN-Werkzeuge (CANalyzer, SavvyCAN, PCAN-View)
//! - **BLF** (Vector Binary Logging) — Binärformat mit zlib-Kompression, z. B. für
//!   CANalyzer/CANoe, python-can, asammdf
//!
//! Eingabe ist ein Mitschnitt im candump-Format (siehe [`crate::canlog::parse_line`]).

use crate::canlog::{parse_line, Frame};

/// Ausgabeformat nach Dateiendung (.pcap / .asc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pcap,
    Asc,
    Blf,
}

impl Format {
    pub fn aus_pfad(p: &std::path::Path) -> Option<Format> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pcap" => Some(Format::Pcap),
            "asc" => Some(Format::Asc),
            "blf" => Some(Format::Blf),
            _ => None,
        }
    }
}

/// Alle Frames eines candump-Textes (Zeilen ohne Frame werden übersprungen).
pub fn frames(text: &str) -> Vec<Frame> {
    text.lines().filter_map(parse_line).collect()
}

/// Mitschnitt als PCAP (Linktyp 227, SocketCAN-Frames, Zeit in µs).
pub fn pcap(frames: &[Frame]) -> Vec<u8> {
    let mut o = Vec::with_capacity(24 + frames.len() * 32);
    o.extend_from_slice(&0xA1B2_C3D4u32.to_le_bytes()); // Magic, µs-Auflösung
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&4u16.to_le_bytes());
    o.extend_from_slice(&0i32.to_le_bytes()); // Zeitzone
    o.extend_from_slice(&0u32.to_le_bytes()); // Genauigkeit
    o.extend_from_slice(&65535u32.to_le_bytes()); // snaplen
    o.extend_from_slice(&227u32.to_le_bytes()); // LINKTYPE_CAN_SOCKETCAN
    for f in frames {
        let t = f.t.unwrap_or(0.0).max(0.0);
        let s = t.trunc() as u32;
        let us = ((t.fract() * 1e6).round() as u32).min(999_999);
        let n = f.data.len().min(64);
        // struct can_frame: ID (Netzwerk-Byte-Reihenfolge, Bit 31 = 29-Bit-ID), Länge, 3 frei, Daten
        let mut id = f.id;
        if f.extended {
            id |= 0x8000_0000;
        }
        let mut rec = Vec::with_capacity(8 + n.max(8));
        rec.extend_from_slice(&id.to_be_bytes());
        rec.push(n as u8);
        rec.extend_from_slice(&[0, 0, 0]);
        rec.extend_from_slice(&f.data[..n]);
        if n < 8 {
            rec.resize(16, 0);
        }
        o.extend_from_slice(&s.to_le_bytes());
        o.extend_from_slice(&us.to_le_bytes());
        o.extend_from_slice(&(rec.len() as u32).to_le_bytes());
        o.extend_from_slice(&(rec.len() as u32).to_le_bytes());
        o.extend_from_slice(&rec);
    }
    o
}

/// Mitschnitt als Vector-ASC (Zeit relativ zum ersten Frame, Kanal 1).
pub fn asc(frames: &[Frame]) -> String {
    let t0 = frames.iter().find_map(|f| f.t).unwrap_or(0.0);
    let mut o = String::from("date Thu Jan 1 00:00:00.000 am 1970\nbase hex  timestamps absolute\nno internal events logged\n");
    for f in frames {
        let t = f.t.map(|t| t - t0).unwrap_or(0.0);
        let id = if f.extended { format!("{:X}x", f.id) } else { format!("{:X}", f.id) };
        let daten: Vec<String> = f.data.iter().map(|b| format!("{b:02X}")).collect();
        o.push_str(&format!("{t:>11.6} 1  {id:<15} Rx   d {} {}\n", f.data.len(), daten.join(" ")));
    }
    o
}

/// In das gewünschte Format umwandeln.
pub fn umwandeln(text: &str, format: Format) -> Vec<u8> {
    let f = frames(text);
    match format {
        Format::Pcap => pcap(&f),
        Format::Asc => asc(&f).into_bytes(),
        Format::Blf => blf(&f),
    }
}

/// Größe der Dateikopfs einer BLF-Datei (Rest nach den Feldern mit Nullen).
const BLF_KOPF: usize = 144;
/// Objekte werden in Behältern bis zu dieser Größe (unkomprimiert) gepackt.
const BLF_BEHAELTER: usize = 128 * 1024;

/// Unix-Zeit (s) → SYSTEMTIME (Jahr, Monat, Wochentag, Tag, Stunde, Minute,
/// Sekunde, Millisekunde) in UTC; ohne gültige Zeit alles 0.
fn systemzeit(t: Option<f64>) -> [u16; 8] {
    let Some(t) = t.filter(|t| *t >= 631_152_000.0) else { return [0; 8] };
    let ms_ges = (t * 1000.0).round() as i64;
    let (tage, rest_ms) = (ms_ges.div_euclid(86_400_000), ms_ges.rem_euclid(86_400_000));
    // Tage seit 1970 → Datum (Algorithmus „civil_from_days“ nach H. Hinnant)
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let tag = doy - (153 * mp + 2) / 5 + 1;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 };
    let jahr = yoe + era * 400 + i64::from(monat <= 2);
    let wochentag = (tage + 4).rem_euclid(7); // 1.1.1970 war ein Donnerstag
    let s = rest_ms / 1000;
    [jahr as u16, monat as u16, wochentag as u16, tag as u16, (s / 3600) as u16, (s / 60 % 60) as u16, (s % 60) as u16, (rest_ms % 1000) as u16]
}

/// DLC-Code zu einer Datenlänge (CAN FD: 12 → 9 … 64 → 15).
fn dlc(n: usize) -> u8 {
    match n {
        0..=8 => n as u8,
        9..=12 => 9,
        13..=16 => 10,
        17..=20 => 11,
        21..=24 => 12,
        25..=32 => 13,
        33..=48 => 14,
        _ => 15,
    }
}

/// Mitschnitt als BLF: Dateikopf, dann zlib-gepackte Behälter (LOG_CONTAINER)
/// mit CAN- bzw. CAN-FD-Botschaften (Kanal 1, empfangen, Zeit in ns ab dem
/// ersten Frame).
pub fn blf(frames: &[Frame]) -> Vec<u8> {
    let start = frames.iter().find_map(|f| f.t);
    // Startzeit auf ms gekürzt (so steht sie im Kopf), Objektzeiten relativ dazu
    let start_ms = start.map(|t| (t * 1000.0).floor() / 1000.0).unwrap_or(0.0);
    let ende = frames.iter().rev().find_map(|f| f.t);
    let mut objekte = Vec::new();
    for f in frames {
        let ns = f.t.map(|t| ((t - start_ms) * 1e9).round().max(0.0) as u64).unwrap_or(0);
        let mut id = f.id;
        if f.extended {
            id |= 0x8000_0000;
        }
        let (typ, daten) = if f.data.len() <= 8 {
            // CAN_MESSAGE: Kanal, Flags, DLC, ID, 8 Datenbytes
            let mut d = Vec::with_capacity(16);
            d.extend_from_slice(&1u16.to_le_bytes());
            d.push(0);
            d.push(f.data.len() as u8);
            d.extend_from_slice(&id.to_le_bytes());
            let mut b = f.data.clone();
            b.resize(8, 0);
            d.extend_from_slice(&b);
            (1u32, d)
        } else {
            // CAN_FD_MESSAGE: Kanal, Flags, DLC, ID, Rahmenlänge, Bits, FD-Flags (EDL), gültige Bytes, 64 Daten
            let n = f.data.len().min(64);
            let mut d = Vec::with_capacity(84);
            d.extend_from_slice(&1u16.to_le_bytes());
            d.push(0);
            d.push(dlc(n));
            d.extend_from_slice(&id.to_le_bytes());
            d.extend_from_slice(&0u32.to_le_bytes());
            d.push(0);
            d.push(0x01);
            d.push(n as u8);
            d.extend_from_slice(&[0; 5]);
            let mut b = f.data[..n].to_vec();
            b.resize(64, 0);
            d.extend_from_slice(&b);
            (100u32, d)
        };
        // Objektkopf (Basis + Version 1): „LOBJ“, Kopfgröße, Version, Objektgröße, Typ;
        // Flags (Zeit in ns), Client, Objektversion, Zeit
        let groesse = 32 + daten.len();
        objekte.extend_from_slice(b"LOBJ");
        objekte.extend_from_slice(&32u16.to_le_bytes());
        objekte.extend_from_slice(&1u16.to_le_bytes());
        objekte.extend_from_slice(&(groesse as u32).to_le_bytes());
        objekte.extend_from_slice(&typ.to_le_bytes());
        objekte.extend_from_slice(&2u32.to_le_bytes());
        objekte.extend_from_slice(&0u16.to_le_bytes());
        objekte.extend_from_slice(&0u16.to_le_bytes());
        objekte.extend_from_slice(&ns.to_le_bytes());
        objekte.extend_from_slice(&daten);
        objekte.resize(objekte.len() + daten.len() % 4, 0);
    }
    let mut koerper = Vec::new();
    let mut unkomprimiert = BLF_KOPF as u64;
    for stueck in objekte.chunks(BLF_BEHAELTER) {
        let gepackt = miniz_oxide::deflate::compress_to_vec_zlib(stueck, 6);
        let groesse = 16 + 16 + gepackt.len();
        koerper.extend_from_slice(b"LOBJ");
        koerper.extend_from_slice(&16u16.to_le_bytes());
        koerper.extend_from_slice(&1u16.to_le_bytes());
        koerper.extend_from_slice(&(groesse as u32).to_le_bytes());
        koerper.extend_from_slice(&10u32.to_le_bytes()); // LOG_CONTAINER
        koerper.extend_from_slice(&2u16.to_le_bytes()); // zlib
        koerper.extend_from_slice(&[0; 6]);
        koerper.extend_from_slice(&(stueck.len() as u32).to_le_bytes());
        koerper.extend_from_slice(&[0; 4]);
        koerper.extend_from_slice(&gepackt);
        koerper.resize(koerper.len() + groesse % 4, 0);
        unkomprimiert += 32 + stueck.len() as u64;
    }
    let mut o = Vec::with_capacity(BLF_KOPF + koerper.len());
    o.extend_from_slice(b"LOGG");
    o.extend_from_slice(&(BLF_KOPF as u32).to_le_bytes());
    // Anwendung (0 = unbekannt), deren Version, BLF-Version 2.6.8.1
    o.extend_from_slice(&[0, 0, 0, 0, 2, 6, 8, 1]);
    o.extend_from_slice(&((BLF_KOPF + koerper.len()) as u64).to_le_bytes());
    o.extend_from_slice(&unkomprimiert.to_le_bytes());
    o.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    o.extend_from_slice(&0u32.to_le_bytes());
    for w in systemzeit(start.map(|_| start_ms)).iter().chain(systemzeit(ende).iter()) {
        o.extend_from_slice(&w.to_le_bytes());
    }
    o.resize(BLF_KOPF, 0);
    o.extend_from_slice(&koerper);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "(1000.500000) can0 7E0#0210010000000000\n(1000.750000) can0 18DAF110#0322F19000\n";

    #[test]
    fn pcap_aufbau() {
        let p = umwandeln(LOG, Format::Pcap);
        assert_eq!(&p[..4], &[0xD4, 0xC3, 0xB2, 0xA1]);
        assert_eq!(u32::from_le_bytes(p[20..24].try_into().unwrap()), 227);
        // erster Datensatz: 1000 s, 500000 µs, 16 Byte
        assert_eq!(u32::from_le_bytes(p[24..28].try_into().unwrap()), 1000);
        assert_eq!(u32::from_le_bytes(p[28..32].try_into().unwrap()), 500_000);
        assert_eq!(&p[40..45], &[0x00, 0x00, 0x07, 0xE0, 8]);
        // zweiter: 29-Bit-ID mit Kennzeichen, Länge 5
        let r2 = 24 + 16 + 16 + 16;
        assert_eq!(&p[r2..r2 + 5], &[0x98, 0xDA, 0xF1, 0x10, 5]);
        assert_eq!(p.len(), r2 + 16);
    }

    #[test]
    fn blf_aufbau() {
        let b = umwandeln(LOG, Format::Blf);
        assert_eq!(&b[..4], b"LOGG");
        assert_eq!(u64::from_le_bytes(b[16..24].try_into().unwrap()) as usize, b.len(), "Dateigröße im Kopf");
        assert_eq!(u32::from_le_bytes(b[32..36].try_into().unwrap()), 2, "2 Objekte");
        assert_eq!(&b[144..148], b"LOBJ");
        assert_eq!(u32::from_le_bytes(b[156..160].try_into().unwrap()), 10, "Behälter");
        // entpacken: erste Botschaft 0x7E0, zweite 29 Bit mit Kennzeichen, Zeit 0,25 s
        let n = u32::from_le_bytes(b[152..156].try_into().unwrap()) as usize;
        let inhalt = miniz_oxide::inflate::decompress_to_vec_zlib(&b[176..144 + n]).unwrap();
        assert_eq!(&inhalt[..4], b"LOBJ");
        assert_eq!(u32::from_le_bytes(inhalt[36..40].try_into().unwrap()), 0x7E0);
        assert_eq!(u32::from_le_bytes(inhalt[48 + 36..48 + 40].try_into().unwrap()), 0x98DA_F110);
        assert_eq!(u64::from_le_bytes(inhalt[48 + 24..48 + 32].try_into().unwrap()), 250_000_000);
        assert_eq!(dlc(64), 15);
        // 1.1.1970 Donnerstag, 1.3.2024 Freitag
        assert_eq!(systemzeit(Some(1_709_251_200.5)), [2024, 3, 5, 1, 0, 0, 0, 500]);
    }

    #[test]
    fn asc_aufbau() {
        let a = asc(&frames(LOG));
        let z: Vec<&str> = a.lines().collect();
        assert!(z[3].starts_with("   0.000000 1  7E0"), "{}", z[3]);
        assert!(z[3].ends_with("d 8 02 10 01 00 00 00 00 00"));
        assert!(z[4].contains("18DAF110x") && z[4].starts_with("   0.250000"));
    }
}
