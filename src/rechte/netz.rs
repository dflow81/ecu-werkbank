//! Sicherheitsnetz an den Engstellen zum Bus.
//!
//! Jede Anfrage, die ans Auto geht, läuft durch [`netz_pruefen`]:
//! - Anfragen auf der Lese-Liste gehen immer durch.
//! - Alles andere nur, wenn im sendenden Thread eine [`super::Freigabe`] lebt,
//!   deren Aktion diesen Dienst erlaubt (fail-closed).
//! - Gesperrtes wird protokolliert (nicht in der Simulation).
//!
//! Engstellen: `Uds::request`, die Verbindung aus `Backend::open_id`,
//! `Kwp::request`, `Tp20::send` (TP 2.0) und `KwpK::anfrage` (K-Leitung im Tunnel).
//!
//! Rohe CAN-Frames werden hier nicht entschlüsselt (Mehrfach-Frames, TP 2.0,
//! Tunnel). Stattdessen dürfen nur bekannte Stellen Frames direkt schreiben,
//! siehe [`ROHSENDER`] und den Test `rohsender_nur_bekannte`.

use super::freigabe::{aktive, verbindung_ist_sim};
use super::protokoll::{self, Art, Eintrag};
use super::{sitzung, Aktion};
use crate::tr;
use anyhow::Result;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protokoll {
    /// UDS und OBD-II (ISO 15765)
    Uds,
    /// KWP2000 (TP 2.0, K-Leitung)
    Kwp,
}

/// Fehler „vom Sicherheitsnetz gesperrt“.
#[derive(Debug, Clone)]
pub struct Gesperrt(pub String);

impl std::fmt::Display for Gesperrt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Gesperrt {}

pub fn ist_gesperrt(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<Gesperrt>().is_some())
}

/// Ist diese UDS-/OBD-Anfrage nur lesend? Sitzung 0x01/0x03, Fehlerspeicher
/// lesen (0x19), Kennung lesen (0x22), Tester Present (0x3E), OBD-Modi 01–03,
/// 05–07, 09, 0A. OBD 04 (Fehler löschen) und 08 (Steuern) sind schreibend.
pub fn uds_nur_lesen(req: &[u8]) -> bool {
    match req {
        [0x10, 0x01 | 0x03] => true,
        [0x19, ..] if req.len() >= 2 => true,
        [0x22, rest @ ..] => !rest.is_empty() && rest.len().is_multiple_of(2),
        [0x3E, 0x00 | 0x80] => true,
        [0x01 | 0x02 | 0x03 | 0x05 | 0x06 | 0x07 | 0x09 | 0x0A, ..] => true,
        // KWP2000 auf CAN über dieselbe Anfrage (fremde Steuergeräte, fremd.rs):
        // Identifikation und Fehlerspeicher lesen — in UDS nicht belegt
        [0x1A, _] => true,
        [0x18, ..] if req.len() >= 2 => true,
        _ => false,
    }
}

/// Ist diese KWP2000-Anfrage nur lesend? Sitzung 0x89, Identifikation (0x1A),
/// Messwertblock (0x21), Kennung (0x22), Fehlerspeicher und Umgebungsbedingungen
/// (0x12, 0x17, 0x18), Tester Present (0x3E).
pub fn kwp_nur_lesen(req: &[u8]) -> bool {
    match req {
        [0x10, 0x89] => true,
        [0x1A, _] | [0x21, _] | [0x22, _, _] => true,
        [0x12, ..] | [0x17, ..] | [0x18, ..] => req.len() >= 2,
        [0x3E, ..] => true,
        _ => false,
    }
}

/// Wie [`kwp_nur_lesen`], dazu Anpassung *lesen* (wie `kwp::anpassung_lesen`):
/// `31 B8 01 03`, `31 BA 01 03`, `31 B9 01 03 <Kanal>`, Ende `32 B8 01 03`. Mit Wert ist es Schreiben.
fn kwp_lesen_mit_anpassung(req: &[u8]) -> bool {
    kwp_nur_lesen(req) || matches!(req, [0x31 | 0x32, 0xB8, 0x01, 0x03] | [0x31, 0xBA, 0x01, 0x03] | [0x31, 0xB9, 0x01, 0x03, _])
}

/// Erlaubt die Aktion diesen (schreibenden) Dienst?
fn erlaubt(aktion: Aktion, p: Protokoll, req: &[u8], login: bool) -> bool {
    use Aktion::*;
    let Some(&sid) = req.first() else { return false };
    let sub = req.get(1).copied();
    // Login am Steuergerät: eigene Aktion oder ausdrücklich mitgenommen
    if sid == 0x27 {
        return login || aktion == SteuergeraetLogin;
    }
    // Programmierung gehört immer zum Flashen. UDS: Bit 0x80 der Unterfunktion unterdrückt nur
    // die Antwort (`10 82` ist auch die Programmiersitzung). Lösch- und Abhängigkeitsroutine
    // (0xFF00/0xFF01, ISO 14229) sind Teil des Flashens, egal über welchen Weg sie kommen.
    // KWP 0x85 ist die volle Kennung der Programmiersitzung (kein Unterdrück-Bit in KWP).
    let flash_routine = sid == 0x31 && matches!(req.get(2..4), Some([0xFF, 0x00 | 0x01]));
    let flash = match p {
        Protokoll::Uds => {
            matches!(sid, 0x34..=0x37 | 0x3D | 0x28 | 0x85) || (sid == 0x10 && sub.map(|s| s & 0x7F) == Some(0x02)) || flash_routine
        }
        Protokoll::Kwp => matches!(sid, 0x34..=0x37 | 0x3D) || (sid == 0x10 && sub == Some(0x85)),
    };
    if flash {
        // RequestUpload (0x35) samt Datenabruf (0x36) und Ende (0x37) liest nur: Auslesen
        // darf es, wenn das Gerät 0x23 ablehnt. Schreiben (0x34) bleibt beim Flashen.
        // 0x36 nur ohne Nutzlast (`[0x36, Zähler]`, Abruf): mit Datenbytes wäre es Schreiben.
        let upload = p == Protokoll::Uds && (sid == 0x35 || (sid == 0x36 && req.len() == 2) || (sid == 0x37 && req.len() == 1));
        return aktion == Flashen || (upload && aktion == SpeicherLesen);
    }
    match p {
        Protokoll::Uds => match sid {
            0x14 | 0x04 => aktion == FehlerLoeschen,
            0x10 => aktion != FehlerLoeschen && aktion != SpeicherLesen,
            0x2E => matches!(aktion, ServiceReset | Codieren | Anpassen | Flashen),
            0x2F => matches!(aktion, Stellglied | Experte),
            0x31 => matches!(aktion, Stellglied | Grundeinstellung | Experte | Flashen),
            0x23 => aktion == SpeicherLesen,
            0x11 => matches!(aktion, Neustart | Codieren | Anpassen | Flashen),
            _ => false,
        },
        Protokoll::Kwp => match sid {
            0x14 => aktion == FehlerLoeschen,
            0x10 => aktion != FehlerLoeschen && aktion != SpeicherLesen,
            0x3B | 0x2E => matches!(aktion, ServiceReset | Codieren | Anpassen | Flashen),
            0x30 => aktion == Stellglied,
            0x31..=0x33 => matches!(aktion, Stellglied | Grundeinstellung | Codieren | Anpassen),
            0x23 => aktion == SpeicherLesen,
            0x11 => matches!(aktion, Neustart | Codieren),
            _ => false,
        },
    }
}

fn dienst_text(req: &[u8]) -> String {
    req.iter().take(2).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// Darf diese Anfrage jetzt aus diesem Thread gesendet werden?
/// `tx`: Anfrage-ID des Steuergeräts, falls bekannt (fürs Protokoll).
pub fn netz_pruefen(p: Protokoll, req: &[u8], tx: Option<u16>) -> Result<()> {
    let lesen = match p {
        Protokoll::Uds => uds_nur_lesen(req),
        Protokoll::Kwp => kwp_lesen_mit_anpassung(req),
    };
    if lesen {
        return Ok(());
    }
    let sim = verbindung_ist_sim();
    if aktive().iter().any(|a| erlaubt(a.aktion, p, req, a.login) && (a.test || !a.sim || sim)) {
        return Ok(());
    }
    let text = tr!("Gesperrt: Dienst {a} braucht eine Freigabe — nichts gesendet.", a = dienst_text(req));
    if !sim {
        let (name, _, stufe) = sitzung::angemeldet();
        let e = Eintrag {
            id: 0,
            zeit: crate::report::unix_now(),
            anzeige: crate::report::now_local(),
            name,
            stufe,
            aktion: None,
            ziel: tx.map(|t| format!("0x{t:03X}")).unwrap_or_else(|| "?".into()),
            teilenummer: None,
            alt: None,
            neu: None,
            ergebnis: text.clone(),
            art: Art::Gesperrt,
        };
        let _ = protokoll::anhaengen(sitzung::fahrzeug().as_deref(), &e);
    }
    Err(Gesperrt(text).into())
}

/// Stellen, die CAN-Frames direkt schreiben dürfen (lesend nach Bauart oder
/// Transportschicht unterhalb der geprüften Engstellen).
pub const ROHSENDER: &[(&str, &str)] = &[
    ("can.rs", "Socket selbst"),
    ("isotp.rs", "ISO-TP-Schicht unter der geprüften Verbindung aus Backend::open_id"),
    ("tp20.rs", "TP-2.0-Kanalaufbau und Rahmen; Daten laufen durch Tp20::send (geprüft)"),
    ("ktunnel.rs", "Tunnel-Rahmen; KWP-Daten laufen durch KwpK::anfrage (geprüft), KW1281 ist nur lesend"),
    ("replay.rs", "Mitschnitt abspielen, nur auf vcan"),
    ("fremd.rs", "Suche fremder Steuergeräte: nur 3E 00 (Tester Present)"),
    ("uds.rs", "vag_sweep: nur 22 F1 87 (Teilenummer lesen)"),
    ("mockecu.rs", "Test-Steuergerät (antwortet nur)"),
];

/// Zeilen, die CAN-Frames direkt schreiben (für den Architekturtest).
#[cfg(test)]
fn rohes_schreiben(zeile: &str) -> bool {
    let z = zeile.trim_start();
    !z.starts_with("//") && !z.contains("fn write") && ["write_frame(", "io.write(", "bus.write(", "sock.write(", "socket.write("].iter().any(|m| z.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rechte::{protokoll, sitzung::test_sitzung, verbindung_merken, Aktion, Freigabe, Stufe, Ziel};

    #[test]
    fn lesen_ohne_freigabe() {
        verbindung_merken(false);
        for r in [&[0x22, 0xF1, 0x87][..], &[0x19, 0x02, 0xFF], &[0x10, 0x03], &[0x3E, 0x00], &[0x01, 0x00], &[0x09, 0x02]] {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_ok(), "{r:02X?}");
        }
        for r in [&[0x1A, 0x9B][..], &[0x21, 0x01], &[0x18, 0x02, 0xFF, 0x00], &[0x10, 0x89], &[0x31, 0xB9, 0x01, 0x03, 0x02]] {
            assert!(netz_pruefen(Protokoll::Kwp, r, None).is_ok(), "{r:02X?}");
        }
    }

    #[test]
    fn kwp_lesen_ueber_can_ohne_freigabe() {
        // fremde Steuergeräte mit KWP2000 auf CAN laufen über Uds::request (fremd.rs)
        verbindung_merken(false);
        for r in [&[0x1A, 0x9B][..], &[0x1A, 0x90], &[0x18, 0x02, 0xFF, 0x00]] {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_ok(), "{r:02X?}");
        }
    }

    #[test]
    fn schreiben_ohne_freigabe_gesperrt_und_protokolliert() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        verbindung_merken(false);
        let e = netz_pruefen(Protokoll::Uds, &[0x2E, 0x06, 0x00, 0x01], Some(0x714)).unwrap_err();
        assert!(ist_gesperrt(&e), "{e:#}");
        let alle = protokoll::lesen_datei(&p.ohne_fahrzeug()).unwrap();
        assert_eq!(alle.len(), 1);
        assert_eq!(alle[0].art, protokoll::Art::Gesperrt);
        assert_eq!(alle[0].ziel, "0x714");
        assert_eq!(alle[0].aktion, None);
    }

    #[test]
    fn obd_08_und_14_brauchen_freigabe() {
        verbindung_merken(false);
        assert!(netz_pruefen(Protokoll::Uds, &[0x08, 0x01], None).is_err());
        assert!(netz_pruefen(Protokoll::Uds, &[0x04], None).is_err());
        let _f = Freigabe::test(Aktion::FehlerLoeschen);
        assert!(netz_pruefen(Protokoll::Uds, &[0x04], None).is_ok());
        assert!(netz_pruefen(Protokoll::Uds, &[0x14, 0xFF, 0xFF, 0xFF], None).is_ok());
    }

    #[test]
    fn freigabe_falsche_aktion_gesperrt() {
        verbindung_merken(false);
        let _f = Freigabe::test(Aktion::FehlerLoeschen);
        assert!(netz_pruefen(Protokoll::Uds, &[0x2E, 0x06, 0x00, 0x01], None).is_err());
        assert!(netz_pruefen(Protokoll::Kwp, &[0x3B, 0x9A, 0x00], None).is_err());
    }

    #[test]
    fn login_nur_mit_mit_login() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let _p = protokoll::test_ordner();
        verbindung_merken(false);
        let mut f = Freigabe::holen(Aktion::Grundeinstellung, Ziel::neu("0x7E0"), false).unwrap();
        assert!(netz_pruefen(Protokoll::Uds, &[0x31, 0x01, 0x01, 0x02], None).is_ok());
        assert!(netz_pruefen(Protokoll::Uds, &[0x27, 0x03], None).is_err());
        f.mit_login();
        assert!(netz_pruefen(Protokoll::Uds, &[0x27, 0x03], None).is_ok());
        assert!(netz_pruefen(Protokoll::Uds, &[0x27, 0x04, 1, 2, 3, 4], None).is_ok());
    }

    #[test]
    fn flash_dienste_nur_mit_freigabe_flashen() {
        verbindung_merken(false);
        let alle: [&[u8]; 8] = [&[0x34, 0x00, 0x44], &[0x36, 1], &[0x37], &[0x31, 0x01, 0xFF, 0x00], &[0x2E, 0xF1, 0x5A], &[0x28, 0x03, 0x01], &[0x85, 0x02], &[0x10, 0x02]];
        for r in alle {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_err(), "ohne Freigabe: {r:02X?}");
        }
        {
            let _f = Freigabe::test(Aktion::Codieren);
            for r in [&[0x34, 0x00, 0x44][..], &[0x36, 1], &[0x37], &[0x10, 0x02]] {
                assert!(netz_pruefen(Protokoll::Uds, r, None).is_err(), "Codieren: {r:02X?}");
            }
        }
        let _f = Freigabe::test(Aktion::Flashen);
        for r in alle {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_ok(), "Flashen: {r:02X?}");
        }
    }

    #[test]
    fn speicher_lesen_darf_nur_upload_lesen() {
        verbindung_merken(false);
        let _f = Freigabe::test(Aktion::SpeicherLesen);
        for r in [&[0x35, 0x00, 0x44, 0, 0, 0x20, 0, 0, 0, 0, 0x40][..], &[0x36, 1], &[0x37]] {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_ok(), "Upload-Lesepfad: {r:02X?}");
        }
        for r in [&[0x34, 0x00, 0x44][..], &[0x36, 1, 0xAA], &[0x36, 1, 0xAA, 0xBB], &[0x10, 0x02], &[0x3D, 0x14], &[0x28, 0x03, 0x01]] {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_err(), "SpeicherLesen: {r:02X?}");
        }
    }

    #[test]
    fn programmiersitzung_immer_flashen() {
        verbindung_merken(false);
        let _f = Freigabe::test(Aktion::Codieren);
        assert!(netz_pruefen(Protokoll::Uds, &[0x10, 0x02], None).is_err());
        assert!(netz_pruefen(Protokoll::Uds, &[0x34, 0x00, 0x44], None).is_err());
        assert!(netz_pruefen(Protokoll::Uds, &[0x36, 0x01], None).is_err());
        assert!(netz_pruefen(Protokoll::Uds, &[0x3D, 0x14], None).is_err());
        assert!(netz_pruefen(Protokoll::Uds, &[0x10, 0x4F], None).is_ok(), "andere Sitzungen gehören zum Codieren");
        let _g = Freigabe::test(Aktion::Flashen);
        assert!(netz_pruefen(Protokoll::Uds, &[0x10, 0x02], None).is_ok());
    }

    /// `10 82` ist die Programmiersitzung mit unterdrückter Antwort (Bit 0x80) — gehört genauso
    /// zum Flashen. Lösch- und Abhängigkeitsroutine (0xFF00/0xFF01) auch über den allgemeinen
    /// Routinen-Dienst nur mit Freigabe Flashen.
    #[test]
    fn programmiersitzung_und_loeschroutine_nur_flashen() {
        verbindung_merken(false);
        let flash_only: [&[u8]; 6] = [&[0x10, 0x82], &[0x31, 0x01, 0xFF, 0x00], &[0x31, 0x01, 0xFF, 0x00, 0, 0, 0x10, 0, 0, 0, 0x10, 0], &[0x31, 0x01, 0xFF, 0x01], &[0x31, 0x03, 0xFF, 0x00], &[0x31, 0x02, 0xFF, 0x01]];
        for a in [Aktion::Codieren, Aktion::Anpassen, Aktion::Experte, Aktion::Grundeinstellung, Aktion::Stellglied, Aktion::Neustart] {
            let _f = Freigabe::test(a);
            for r in flash_only {
                assert!(netz_pruefen(Protokoll::Uds, r, None).is_err(), "{a:?}: {r:02X?}");
            }
        }
        {
            let _f = Freigabe::test(Aktion::Experte);
            assert!(netz_pruefen(Protokoll::Uds, &[0x31, 0x01, 0x12, 0x34], None).is_ok(), "andere Routinen bleiben frei");
            assert!(netz_pruefen(Protokoll::Uds, &[0x10, 0x83], None).is_ok(), "erweiterte Sitzung mit unterdrückter Antwort");
        }
        let _f = Freigabe::test(Aktion::Flashen);
        for r in flash_only {
            assert!(netz_pruefen(Protokoll::Uds, r, None).is_ok(), "Flashen: {r:02X?}");
        }
    }

    #[test]
    fn kwp_anpassung_lesen_frei_schreiben_nicht() {
        verbindung_merken(false);
        assert!(netz_pruefen(Protokoll::Kwp, &[0x31, 0xB8, 0x01, 0x03], None).is_ok());
        assert!(netz_pruefen(Protokoll::Kwp, &[0x31, 0xBA, 0x01, 0x03], None).is_ok());
        assert!(netz_pruefen(Protokoll::Kwp, &[0x31, 0xB9, 0x01, 0x03, 0x02], None).is_ok());
        assert!(netz_pruefen(Protokoll::Kwp, &[0x31, 0xB9, 0x01, 0x03, 0x00, 0x05], None).is_err());
        assert!(netz_pruefen(Protokoll::Kwp, &[0x32, 0xB8, 0x01, 0x03], None).is_ok(), "Ende der Leseroutine");
        assert!(netz_pruefen(Protokoll::Kwp, &[0x31, 0xB8, 0x01, 0x02], None).is_err(), "Stellglieddiagnose");
    }

    #[test]
    fn sim_freigabe_gilt_nicht_am_echten_auto() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let _p = protokoll::test_ordner();
        let _f = Freigabe::holen(Aktion::Codieren, Ziel::neu("0x714"), true).unwrap();
        verbindung_merken(true);
        assert!(netz_pruefen(Protokoll::Uds, &[0x2E, 0x06, 0x00, 0x01], None).is_ok());
        verbindung_merken(false);
        assert!(netz_pruefen(Protokoll::Uds, &[0x2E, 0x06, 0x00, 0x01], None).is_err());
    }

    #[test]
    fn simulation_gesperrt_ohne_protokoll() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let p = protokoll::test_ordner();
        verbindung_merken(true);
        assert!(netz_pruefen(Protokoll::Uds, &[0x2E, 0x06, 0x00, 0x01], None).is_err());
        assert!(!p.ohne_fahrzeug().exists());
        verbindung_merken(false);
    }

    /// Über die echte UDS-Schicht: ohne Freigabe erreicht nichts den Bus.
    #[test]
    fn uds_schreiben_erreicht_den_bus_nicht() {
        use crate::transport::Transport;
        use std::cell::RefCell;
        struct Mitschrift(RefCell<Vec<Vec<u8>>>);
        impl Transport for Mitschrift {
            fn send(&self, d: &[u8]) -> anyhow::Result<()> {
                self.0.borrow_mut().push(d.to_vec());
                Ok(())
            }
            fn recv(&self) -> anyhow::Result<Vec<u8>> {
                Ok(vec![0x6E, 0x06, 0x00])
            }
        }
        verbindung_merken(false);
        let m = Mitschrift(RefCell::new(Vec::new()));
        let e = crate::uds::Uds::new(&m).write_data_by_id(0x0600, &[1]).unwrap_err();
        assert!(ist_gesperrt(&e), "{e:#}");
        assert!(m.0.borrow().is_empty());
        let _f = Freigabe::test(Aktion::Codieren);
        crate::uds::Uds::new(&m).write_data_by_id(0x0600, &[1]).unwrap();
        assert_eq!(m.0.borrow().len(), 1);
    }

    #[test]
    fn rohsender_erkennung() {
        assert!(rohes_schreiben("        self.io.write(0x740, &d)?;"));
        assert!(rohes_schreiben("s.write_frame(&f)"));
        assert!(!rohes_schreiben("    fn write(&self, id: u16, data: &[u8]) -> Result<()> {"));
        assert!(!rohes_schreiben("// io.write(…) erklärt"));
        assert!(!rohes_schreiben("csv.write(&cols)"));
    }

    /// Nur bekannte Stellen schreiben rohe CAN-Frames. Neue Stellen müssen
    /// eingeordnet werden (über eine geprüfte Engstelle senden oder in ROHSENDER
    /// mit Begründung „lesend nach Bauart“).
    #[test]
    fn rohsender_nur_bekannte() {
        fn dateien(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dateien(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut alle = Vec::new();
        dateien(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut alle);
        assert!(alle.len() > 50);
        let mut fremd = Vec::new();
        for p in alle {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            // diese Datei enthält nur Beispielzeilen für den Test
            if name == "netz.rs" || ROHSENDER.iter().any(|(d, _)| *d == name) {
                continue;
            }
            for (i, z) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
                if rohes_schreiben(z) {
                    fremd.push(format!("{}:{}: {}", p.display(), i + 1, z.trim()));
                }
            }
        }
        assert!(fremd.is_empty(), "Rohe CAN-Sender außerhalb von ROHSENDER:\n{}", fremd.join("\n"));
    }

    /// Die Verbindung aus `Backend::open` prüft auch, wenn jemand direkt `send` ruft.
    #[test]
    fn direktes_senden_ueber_backend_geprueft() {
        let tp = crate::transport::Backend::Demo.open(0x7E0, 0x7E8).unwrap();
        // Demo ist Simulation: auch dort braucht Schreiben eine Freigabe
        assert!(tp.send(&[0x2E, 0xF1, 0x90, 0x41]).is_err());
        assert!(tp.send(&[0x22, 0xF1, 0x90]).is_ok());
    }
}
