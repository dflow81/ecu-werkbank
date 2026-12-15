//! Prüfsummen-Algorithmen-Kern: reine Byte-Mathematik ohne Datei- oder
//! Fahrzeugzugriff (der kommt erst in späteren Bausteinen hinzu).
//!
//! Unterstützt generische, parametrisierte CRC16/CRC32 (nach dem bekannten
//! „Rocksoft"-Modell: Polynom, Startwert, Ein-/Ausgangs-Reflektion, XorOut)
//! sowie einfache additive und XOR-Summen. Die CRC-Parameter kommen von
//! außen (z. B. aus einem Profil) — hier sind keine Geräte- oder
//! Marken-spezifischen Werte eingebaut.

use anyhow::{bail, Result};

/// Ein Prüfsummen-Algorithmus mit seinen Parametern.
///
/// CRC16/CRC32 folgen dem gängigen parametrisierten CRC-Modell: `poly` ist
/// das Generator-Polynom, `init` der Startwert des Register, `refin`/`refout`
/// steuern, ob Eingangs-Bytes bzw. das Endergebnis bitweise gespiegelt
/// werden, und `xorout` wird am Ende auf das Ergebnis XOR-verknüpft.
#[derive(Debug, Clone, PartialEq)]
pub enum Algorithmus {
    Crc16 {
        poly: u16,
        init: u16,
        refin: bool,
        refout: bool,
        xorout: u16,
    },
    Crc32 {
        poly: u32,
        init: u32,
        refin: bool,
        refout: bool,
        xorout: u32,
    },
    /// Summe aller Bytes, auf `breite` Bit gekürzt (umlaufend/wrap-around).
    Additiv {
        breite: u8,
    },
    /// XOR aller Bytes (Ergebnisbreite immer 8 Bit).
    Xor,
}

/// Berechnet die Prüfsumme von `bytes` nach `algo`. Reine Funktion; setzt
/// voraus, dass eine mitgegebene [`Algorithmus::Additiv`]-Breite bereits
/// geprüft ist (8/16/32 — das stellt `plugins::pruefsumme_profil` beim Laden
/// sicher), siehe [`maske_fuer_breite`].
pub fn berechnen(algo: &Algorithmus, bytes: &[u8]) -> u64 {
    match *algo {
        Algorithmus::Crc16 { poly, init, refin, refout, xorout } => {
            crc_generisch(bytes, 16, poly as u64, init as u64, refin, refout, xorout as u64)
        }
        Algorithmus::Crc32 { poly, init, refin, refout, xorout } => {
            crc_generisch(bytes, 32, poly as u64, init as u64, refin, refout, xorout as u64)
        }
        Algorithmus::Additiv { breite } => {
            let summe: u64 = bytes.iter().map(|&b| b as u64).sum();
            maske_fuer_breite(breite) & summe
        }
        Algorithmus::Xor => bytes.iter().fold(0u8, |acc, &b| acc ^ b) as u64,
    }
}

/// Bitmaske für eine Additiv-Breite. Nur 8/16/32 sind gültig (passend zu den
/// üblichen Byte-Bild-Wortbreiten); jede andere Breite ist ein Lade-Zeit-
/// Fehler (siehe `plugins::pruefsumme_profil`) und erreicht diese Funktion
/// nie — kein stiller Fallback mehr auf 32 Bit.
fn maske_fuer_breite(breite: u8) -> u64 {
    match breite {
        8 => 0xFF,
        16 => 0xFFFF,
        32 => 0xFFFF_FFFF,
        _ => unreachable!("Additiv-Breite {breite} ist ungültig — muss bereits beim Laden abgelehnt worden sein"),
    }
}

/// Spiegelt die unteren `bits` Bits von `wert` (für refin/refout).
fn reflektiere(wert: u64, bits: u32) -> u64 {
    let mut ergebnis = 0u64;
    let mut v = wert;
    for _ in 0..bits {
        ergebnis = (ergebnis << 1) | (v & 1);
        v >>= 1;
    }
    ergebnis
}

/// Generische Bit-für-Bit-CRC nach dem Rocksoft-Modell. `width` ist 16 oder
/// 32. Bit-für-Bit statt Tabelle — für Byte-Bild-Größen (BIN-Dateien) schnell
/// genug und ohne Tabellen-Generierung einfacher nachvollziehbar/testbar.
fn crc_generisch(
    bytes: &[u8],
    width: u32,
    poly: u64,
    init: u64,
    refin: bool,
    refout: bool,
    xorout: u64,
) -> u64 {
    let top_bit = 1u64 << (width - 1);
    let maske = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };

    let mut register = init & maske;

    for &byte in bytes {
        let eingang = if refin { reflektiere(byte as u64, 8) } else { byte as u64 };
        register ^= eingang << (width - 8);
        for _ in 0..8 {
            if register & top_bit != 0 {
                register = ((register << 1) ^ poly) & maske;
            } else {
                register = (register << 1) & maske;
            }
        }
    }

    if refout {
        register = reflektiere(register, width);
    }

    (register ^ xorout) & maske
}

/// Beschreibung einer Prüfsumme in einer Datei: welche Bereiche eingehen,
/// mit welchem Algorithmus, und wo das Ergebnis in welcher Breite/Byte-
/// Reihenfolge abgelegt ist.
///
/// `bereiche`: Liste von (von, bis) mit ausschließlichem Ende (gleiche
/// Konvention wie `Block::ende()`/`loeschen` in `src/flash/plan.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Profil {
    pub name: String,
    pub bereiche: Vec<(u32, u32)>,
    pub algorithmus: Algorithmus,
    pub summe_bei: u32,
    pub breite: u8,
    pub big_endian: bool,
}

/// Ergebnis einer Prüfsummen-Kontrolle.
#[derive(Debug, Clone, PartialEq)]
pub struct Befund {
    pub ok: bool,
    pub erwartet: u64,
    pub gefunden: u64,
}

/// Erste Adresse hinter dem Prüfsummen-Feld (bei `summe_bei`, `breite` Bit breit).
fn summenfeld_ende(p: &Profil) -> u64 {
    p.summe_bei as u64 + (p.breite as u64 / 8)
}

/// Sammelt die Bytes aller `bereiche` in Reihenfolge, lässt dabei aber die
/// Bytes des Summenfelds selbst aus — auch wenn ein `bereiche`-Eintrag sie
/// überlappt. Konvention: Die Prüfsumme ist nie Teil ihrer eigenen Eingabe.
fn gesammelte_bytes(bild: &[u8], p: &Profil) -> Result<Vec<u8>> {
    let summe_von = p.summe_bei as u64;
    let summe_bis = summenfeld_ende(p);
    let mut ausgabe = Vec::new();
    for &(von, bis) in &p.bereiche {
        if bis < von {
            bail!("Prüfsumme-Bereich 0x{von:X}..0x{bis:X} ist ungültig (Ende vor Anfang).");
        }
        if bis as usize > bild.len() {
            bail!(
                "Prüfsumme-Bereich 0x{von:X}..0x{bis:X} liegt außerhalb der Datei (Länge 0x{len:X}).",
                len = bild.len()
            );
        }
        for i in (von as u64)..(bis as u64) {
            if i >= summe_von && i < summe_bis {
                // Summenbytes sind nie Teil ihrer eigenen Berechnung.
                continue;
            }
            ausgabe.push(bild[i as usize]);
        }
    }
    Ok(ausgabe)
}

/// Liest den gespeicherten Prüfsummen-Wert bei `summe_bei` (`breite` Bit,
/// Byte-Reihenfolge nach `big_endian`).
fn lese_wert(bild: &[u8], p: &Profil) -> Result<u64> {
    let von = p.summe_bei as usize;
    let anzahl = p.breite as usize / 8;
    let bis = von + anzahl;
    if bis > bild.len() {
        bail!(
            "Prüfsumme-Feld bei 0x{von:X} ({breite} Bit) liegt außerhalb der Datei (Länge 0x{len:X}).",
            breite = p.breite,
            len = bild.len()
        );
    }
    let bytes = &bild[von..bis];
    let mut wert = 0u64;
    if p.big_endian {
        for &b in bytes {
            wert = (wert << 8) | b as u64;
        }
    } else {
        for &b in bytes.iter().rev() {
            wert = (wert << 8) | b as u64;
        }
    }
    Ok(wert)
}

/// Schreibt `wert` an `summe_bei` (`breite` Bit, Byte-Reihenfolge nach `big_endian`).
fn schreibe_wert(bild: &mut [u8], p: &Profil, wert: u64) -> Result<()> {
    let von = p.summe_bei as usize;
    let anzahl = p.breite as usize / 8;
    let bis = von + anzahl;
    if bis > bild.len() {
        bail!(
            "Prüfsumme-Feld bei 0x{von:X} ({breite} Bit) liegt außerhalb der Datei (Länge 0x{len:X}).",
            breite = p.breite,
            len = bild.len()
        );
    }
    for k in 0..anzahl {
        let shift = if p.big_endian { 8 * (anzahl - 1 - k) } else { 8 * k };
        bild[von + k] = ((wert >> shift) & 0xFF) as u8;
    }
    Ok(())
}

/// Prüft die Prüfsumme in `bild` nach `p`: liest den gespeicherten Wert und
/// vergleicht ihn mit dem über die eingeschlossenen Bytes berechneten.
pub fn pruefen(bild: &[u8], p: &Profil) -> Result<Befund> {
    let eingabe = gesammelte_bytes(bild, p)?;
    let erwartet = berechnen(&p.algorithmus, &eingabe);
    let gefunden = lese_wert(bild, p)?;
    Ok(Befund { ok: erwartet == gefunden, erwartet, gefunden })
}

/// Korrigiert die Prüfsumme in `bild` nach `p`, falls sie falsch ist.
/// Gibt zurück, ob etwas geändert wurde.
///
/// Liest das Feld nach dem Schreiben zur Sicherheit noch einmal: weicht es
/// vom erwarteten Wert ab, meldet die Funktion einen Fehler statt `Ok(true)`
/// — „korrigiert“ ist so nur möglich, wenn das Schreiben tatsächlich
/// angekommen ist.
pub fn korrigieren(bild: &mut [u8], p: &Profil) -> Result<bool> {
    let eingabe = gesammelte_bytes(bild, p)?;
    let erwartet = berechnen(&p.algorithmus, &eingabe);
    let gefunden = lese_wert(bild, p)?;
    if erwartet == gefunden {
        return Ok(false);
    }
    schreibe_wert(bild, p, erwartet)?;
    let nachher = lese_wert(bild, p)?;
    if nachher != erwartet {
        bail!(
            "Prüfsumme „{name}“: nach dem Schreiben steht 0x{nachher:X} im Feld, erwartet war 0x{erwartet:X}.",
            name = p.name
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_arc_bekannter_vektor() {
        let algo = Algorithmus::Crc16 {
            poly: 0x8005,
            init: 0x0000,
            refin: true,
            refout: true,
            xorout: 0x0000,
        };
        assert_eq!(berechnen(&algo, b"123456789"), 0xBB3D);
    }

    #[test]
    fn crc32_iso_hdlc_bekannter_vektor() {
        let algo = Algorithmus::Crc32 {
            poly: 0x04C1_1DB7,
            init: 0xFFFF_FFFF,
            refin: true,
            refout: true,
            xorout: 0xFFFF_FFFF,
        };
        assert_eq!(berechnen(&algo, b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn additiv_und_xor_einfach() {
        // Handrechnung über {0x01, 0x02, 0x03, 0x04}:
        // Summe = 0x0A (10), XOR = 0x01 ^ 0x02 ^ 0x03 ^ 0x04 = 0x04
        let bytes = [0x01u8, 0x02, 0x03, 0x04];

        let additiv8 = Algorithmus::Additiv { breite: 8 };
        assert_eq!(berechnen(&additiv8, &bytes), 0x0A);

        let additiv16 = Algorithmus::Additiv { breite: 16 };
        assert_eq!(berechnen(&additiv16, &bytes), 0x0A);

        // Überlauf-Fall: Summe über 8 Bit hinaus, bei breite=8 wird gekürzt.
        let bytes_ueberlauf = [0xFFu8, 0xFF, 0x02];
        // Summe = 0x200 (512), bei 8 Bit maskiert: 0x200 & 0xFF = 0x00
        assert_eq!(berechnen(&additiv8, &bytes_ueberlauf), 0x00);
        // bei 16 Bit passt die Summe unverändert hinein
        let additiv16b = Algorithmus::Additiv { breite: 16 };
        assert_eq!(berechnen(&additiv16b, &bytes_ueberlauf), 0x200);

        assert_eq!(berechnen(&Algorithmus::Xor, &bytes), 0x04);
    }

    /// Einfaches Profil: XOR über [0,4), Summe als 1 Byte bei Index 4.
    fn xor_profil(bereiche: Vec<(u32, u32)>, summe_bei: u32) -> Profil {
        Profil {
            name: "test".to_string(),
            bereiche,
            algorithmus: Algorithmus::Xor,
            summe_bei,
            breite: 8,
            big_endian: false,
        }
    }

    #[test]
    fn pruefen_erkennt_falsche_summe() {
        // XOR über [0x01,0x02,0x03,0x04] = 0x04, aber gespeichert ist 0x00.
        let bild = vec![0x01u8, 0x02, 0x03, 0x04, 0x00];
        let p = xor_profil(vec![(0, 4)], 4);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert!(!befund.ok);
        assert_eq!(befund.erwartet, 0x04);
        assert_eq!(befund.gefunden, 0x00);
    }

    #[test]
    fn pruefen_erkennt_richtige_summe() {
        let bild = vec![0x01u8, 0x02, 0x03, 0x04, 0x04];
        let p = xor_profil(vec![(0, 4)], 4);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert!(befund.ok);
        assert_eq!(befund.erwartet, 0x04);
        assert_eq!(befund.gefunden, 0x04);
    }

    #[test]
    fn korrigieren_schreibt_richtige_summe_und_meldet_aenderung() {
        let mut bild = vec![0x01u8, 0x02, 0x03, 0x04, 0x00];
        let p = xor_profil(vec![(0, 4)], 4);

        let geaendert = korrigieren(&mut bild, &p).expect("korrigieren darf hier nicht scheitern");
        assert!(geaendert);
        assert_eq!(bild, vec![0x01, 0x02, 0x03, 0x04, 0x04]);
    }

    #[test]
    fn korrigieren_auf_bereits_korrekter_datei_aendert_nichts() {
        let mut bild = vec![0x01u8, 0x02, 0x03, 0x04, 0x04];
        let p = xor_profil(vec![(0, 4)], 4);

        let geaendert = korrigieren(&mut bild, &p).expect("korrigieren darf hier nicht scheitern");
        assert!(!geaendert);
        assert_eq!(bild, vec![0x01, 0x02, 0x03, 0x04, 0x04]);
    }

    #[test]
    fn bereich_ausserhalb_der_datei_gibt_fehler() {
        let bild = vec![0x01u8, 0x02, 0x03]; // Länge 3
        let p = xor_profil(vec![(0, 5)], 3); // Bereich endet bei 5, Datei nur 3 Bytes lang

        assert!(pruefen(&bild, &p).is_err());

        let mut bild_mut = bild.clone();
        assert!(korrigieren(&mut bild_mut, &p).is_err());
    }

    #[test]
    fn mehrere_bereiche_mit_luecke_fliessen_beide_ein() {
        // Bereiche [0,2) und [5,8) fließen ein, die Lücke [2,5) (mit
        // abweichenden Werten 0xFF) wird übersprungen.
        // XOR über 0x01,0x02 (aus [0,2)) und 0x06,0x07,0x08 (aus [5,8)):
        // 0x01^0x02^0x06^0x07^0x08 = 0x0A
        let bild = vec![0x01u8, 0x02, 0xFF, 0xFF, 0xFF, 0x06, 0x07, 0x08, 0x0A];
        let p = xor_profil(vec![(0, 2), (5, 8)], 8);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert_eq!(befund.erwartet, 0x0A);
        assert!(befund.ok);
    }

    #[test]
    fn ueberlappender_bereich_schliesst_eigene_summenbytes_aus() {
        // Additiv über [0,6), Summenfeld (1 Byte) liegt bei Index 3 und wird
        // vom Bereich [0,6) mit überlappt. Die Summenbytes selbst dürfen
        // nicht in die Berechnung eingehen.
        // Eingeschlossen: 0x01,0x02,0x03,0x05,0x06 = Summe 0x11 (17).
        let bild = vec![0x01u8, 0x02, 0x03, 0x11, 0x05, 0x06];
        let p = Profil {
            name: "test".to_string(),
            bereiche: vec![(0, 6)],
            algorithmus: Algorithmus::Additiv { breite: 8 },
            summe_bei: 3,
            breite: 8,
            big_endian: false,
        };

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        // Würde die Implementierung das Summenbyte selbst mit einspeisen,
        // ergäbe sich 0x11 + 0x11 = 0x22 statt 0x11 — und ok wäre falsch.
        assert_eq!(befund.erwartet, 0x11);
        assert!(befund.ok);
    }

    /// CRC-16/ARC-Profil über die 9 ASCII-Bytes "123456789" (bekannter
    /// Testvektor, siehe `crc16_arc_bekannter_vektor`: Ergebnis 0xBB3D),
    /// Summenfeld (2 Byte) direkt dahinter bei Index 9.
    fn crc16_profil(summe_bei: u32, big_endian: bool) -> Profil {
        Profil {
            name: "test".to_string(),
            bereiche: vec![(0, 9)],
            algorithmus: Algorithmus::Crc16 { poly: 0x8005, init: 0x0000, refin: true, refout: true, xorout: 0x0000 },
            summe_bei,
            breite: 16,
            big_endian,
        }
    }

    #[test]
    fn rundlauf_16_bit_big_endian_schreibt_hochbyte_zuerst() {
        let mut bild = b"123456789".to_vec();
        bild.extend_from_slice(&[0x00, 0x00]); // Platzhalter fürs Summenfeld
        let p = crc16_profil(9, true);

        let geaendert = korrigieren(&mut bild, &p).expect("korrigieren darf hier nicht scheitern");
        assert!(geaendert);
        // 0xBB3D big-endian: Hochbyte (0xBB) zuerst, dann Tiefbyte (0x3D).
        assert_eq!(bild[9], 0xBB);
        assert_eq!(bild[10], 0x3D);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert!(befund.ok);
        assert_eq!(befund.erwartet, 0xBB3D);
        assert_eq!(befund.gefunden, 0xBB3D);
    }

    #[test]
    fn rundlauf_16_bit_little_endian_schreibt_tiefbyte_zuerst() {
        let mut bild = b"123456789".to_vec();
        bild.extend_from_slice(&[0x00, 0x00]);
        let p = crc16_profil(9, false);

        let geaendert = korrigieren(&mut bild, &p).expect("korrigieren darf hier nicht scheitern");
        assert!(geaendert);
        // 0xBB3D little-endian: Tiefbyte (0x3D) zuerst, dann Hochbyte (0xBB) —
        // also genau umgekehrt zur big-endian-Variante.
        assert_eq!(bild[9], 0x3D);
        assert_eq!(bild[10], 0xBB);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert!(befund.ok);
        assert_eq!(befund.erwartet, 0xBB3D);
        assert_eq!(befund.gefunden, 0xBB3D);
    }

    #[test]
    fn rundlauf_32_bit_big_endian() {
        // CRC-32/ISO-HDLC-Testvektor "123456789" → 0xCBF43926 (siehe
        // crc32_iso_hdlc_bekannter_vektor).
        let mut bild = b"123456789".to_vec();
        bild.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        let p = Profil {
            name: "test".to_string(),
            bereiche: vec![(0, 9)],
            algorithmus: Algorithmus::Crc32 { poly: 0x04C1_1DB7, init: 0xFFFF_FFFF, refin: true, refout: true, xorout: 0xFFFF_FFFF },
            summe_bei: 9,
            breite: 32,
            big_endian: true,
        };

        let geaendert = korrigieren(&mut bild, &p).expect("korrigieren darf hier nicht scheitern");
        assert!(geaendert);
        assert_eq!(&bild[9..13], &[0xCB, 0xF4, 0x39, 0x26]);

        let befund = pruefen(&bild, &p).expect("pruefen darf hier nicht scheitern");
        assert!(befund.ok);
        assert_eq!(befund.erwartet, 0xCBF4_3926);
    }
}
