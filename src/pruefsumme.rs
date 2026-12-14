//! Prüfsummen-Algorithmen-Kern: reine Byte-Mathematik ohne Datei- oder
//! Fahrzeugzugriff (der kommt erst in späteren Bausteinen hinzu).
//!
//! Unterstützt generische, parametrisierte CRC16/CRC32 (nach dem bekannten
//! „Rocksoft"-Modell: Polynom, Startwert, Ein-/Ausgangs-Reflektion, XorOut)
//! sowie einfache additive und XOR-Summen. Die CRC-Parameter kommen von
//! außen (z. B. aus einem Profil) — hier sind keine Geräte- oder
//! Marken-spezifischen Werte eingebaut.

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

/// Berechnet die Prüfsumme von `bytes` nach `algo`. Reine Funktion, keine
/// Fehlerquelle — ungültige Parameter (z. B. `breite` außerhalb von
/// 8/16/32) werden in [`Algorithmus::Additiv`] auf die nächstliegende
/// sinnvolle Breite abgebildet, siehe dort.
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

/// Bitmaske für eine Additiv-Breite. Nur 8/16/32 sind sinnvoll (passend zu
/// den üblichen Byte-Bild-Wortbreiten); jede andere Breite wird auf 32 Bit
/// begrenzt, damit die Funktion nicht überläuft oder panict.
fn maske_fuer_breite(breite: u8) -> u64 {
    match breite {
        8 => 0xFF,
        16 => 0xFFFF,
        _ => 0xFFFF_FFFF,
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
}
