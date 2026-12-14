//! SA2-Freischaltverfahren: eine kleine Bytecode-Maschine, die aus dem Seed des
//! Steuergeräts den Key berechnet. Das Programm stammt aus der Datei des Nutzers
//! (ODX `SECURITY-METHOD`); hier steckt nur der allgemeine Interpreter.

use super::plan::{Freischaltung, VerfahrenArt};
use crate::tr;
use anyhow::{bail, Result};

/// Obergrenze der ausgeführten Befehle (Schutz vor endlos langen Programmen).
const MAX_SCHRITTE: u32 = 100_000;

/// Key zu einem Seed berechnen. Seed und Key sind 32 Bit, auf dem Draht Big-Endian.
pub fn sa2_key(programm: &[u8], seed: u32) -> Result<u32> {
    let mut r = seed;
    let mut carry = false;
    let mut ip = 0usize;
    // Schleifenstapel: (verbleibende Wiederholungen, Rücksprungadresse)
    let mut schleifen: Vec<(i32, usize)> = Vec::new();
    let mut schritte = 0u32;
    let imm32 = |ip: usize| -> Result<u32> {
        match programm.get(ip + 1..ip + 5) {
            Some(b) => Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            None => bail!(tr!("SA2-Programm: Operand fehlt an Stelle {n}", n = ip)),
        }
    };
    let imm8 = |ip: usize| -> Result<usize> {
        match programm.get(ip + 1) {
            Some(&b) => Ok(b as usize),
            None => bail!(tr!("SA2-Programm: Operand fehlt an Stelle {n}", n = ip)),
        }
    };
    while ip < programm.len() {
        schritte += 1;
        if schritte > MAX_SCHRITTE {
            bail!(tr!("SA2-Programm läuft zu lange"));
        }
        match programm[ip] {
            0x81 => {
                carry = r & 0x8000_0000 != 0;
                r = r.rotate_left(1);
                ip += 1;
            }
            0x82 => {
                carry = r & 1 != 0;
                r = r.rotate_right(1);
                ip += 1;
            }
            0x93 => {
                (r, carry) = r.overflowing_add(imm32(ip)?);
                ip += 5;
            }
            0x84 => {
                (r, carry) = r.overflowing_sub(imm32(ip)?);
                ip += 5;
            }
            0x87 => {
                r ^= imm32(ip)?;
                ip += 5;
            }
            0x68 => {
                let n = imm8(ip)? as i32;
                ip += 2;
                schleifen.push((n - 1, ip));
            }
            0x49 => {
                let Some(top) = schleifen.last_mut() else {
                    bail!(tr!("SA2-Programm: Schleifenende ohne Schleifenanfang an Stelle {n}", n = ip));
                };
                if top.0 > 0 {
                    top.0 -= 1;
                    ip = top.1;
                } else {
                    schleifen.pop();
                    ip += 1;
                }
            }
            0x4A => ip += if carry { 2 } else { imm8(ip)? + 2 },
            0x6B => ip += imm8(ip)? + 2,
            0x4C => ip += 1,
            b => bail!(tr!("SA2-Programm: unbekannter Befehl 0x{b} an Stelle {n}", b = format!("{b:02X}"), n = ip)),
        }
    }
    Ok(r)
}

/// Key für eine Freischaltung berechnen.
/// - `Keine`: kein Key nötig, Ergebnis leer.
/// - `Unbekannt`: Fehler (Verfahren nicht unterstützt).
/// - `Sa2`: Seed muss genau 4 Bytes (Big-Endian) lang sein; Key ebenso.
pub fn key_berechnen(f: &Freischaltung, seed: &[u8]) -> Result<Vec<u8>> {
    match f {
        Freischaltung::Keine => Ok(Vec::new()),
        Freischaltung::Unbekannt => bail!(tr!("Freischaltverfahren nicht unterstützt")),
        Freischaltung::Verfahren { art: VerfahrenArt::Sa2, daten, .. } => {
            let Ok(s) = <[u8; 4]>::try_from(seed) else {
                bail!(tr!("SA2: Seed hat {n} statt 4 Bytes", n = seed.len()));
            };
            Ok(sa2_key(daten, u32::from_be_bytes(s))?.to_be_bytes().to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Quelle (öffentlich, MIT-Lizenz): https://github.com/bri3d/sa2_seed_key
    //   sa2_seed_key/sa2_seed_key.py und tests/test_sa2_seed_key.py
    // Befehlssatz (Register R 32 Bit, Carry C, Operanden Big-Endian):
    //   0x81 RSL   rotiert R links um 1; C = altes Bit 31
    //   0x82 RSR   rotiert R rechts um 1; C = altes Bit 0
    //   0x93 ADD   imm32: C = 0; R += imm; bei Überlauf C = 1, R auf 32 Bit
    //   0x84 SUB   imm32: C = 0; R -= imm; bei Unterlauf C = 1, R auf 32 Bit
    //   0x87 EOR   imm32: R ^= imm (C unverändert)
    //   0x68 FOR   n8: Zähler n-1 und Rücksprungadresse (hinter dem Befehl) auf Stapel
    //   0x49 NEXT  Zähler > 0: Zähler -1, Sprung zur Rücksprungadresse; sonst Stapel abräumen
    //   0x4A BCC   rel8: ist C == 0, IP += rel + 2, sonst IP += 2 (nur vorwärts)
    //   0x6B BRA   rel8: IP += rel + 2
    //   0x4C FINISH  wirkt wie NOP
    // Das Programm endet, wenn IP hinter das Ende läuft; Ergebnis ist R.
    // Alle anderen Befehlsbytes sind in der Quelle nicht definiert (dort KeyError).
    // Testvektor 1 stammt aus den Quelltests (synthetisches Muster).
    // Testvektor 2 ist selbst geschrieben (kein Verfahren eines Herstellers): verschachtelte
    // Schleifen, SUB, BCC genommen und nicht genommen, BRA, ADD, RSL/RSR, EOR, FINISH.
    // Der erwartete Key ist mit diesem Interpreter berechnet und unabhängig per Hand-Trace
    // (Skript außerhalb des Projekts) gegengeprüft.
    const PROG1: [u8; 31] = [
        0x68, 0x02, 0x81, 0x49, 0x93, 0xa5, 0x5a, 0x55, 0xaa, 0x4a, 0x05, 0x87, 0x81, 0x05, 0x95, 0x26, 0x68, 0x05,
        0x82, 0x49, 0x84, 0x5a, 0xa5, 0xaa, 0x55, 0x87, 0x03, 0xf7, 0x80, 0x6a, 0x4c,
    ];
    const PROG2: [u8; 36] = [
        0x68, 0x03, // 0:  FOR 3
        0x81, //       2:  RSL
        0x68, 0x02, // 3:  FOR 2 (innen)
        0x84, 0x11, 0x22, 0x33, 0x44, // 5:  SUB 0x11223344
        0x4A, 0x05, // 10: BCC +5 → 17
        0x87, 0x0F, 0x1E, 0x2D, 0x3C, // 12: EOR 0x0F1E2D3C
        0x49, //       17: NEXT (innen)
        0x93, 0x80, 0x35, 0x10, 0x01, // 18: ADD 0x80351001
        0x4A, 0x03, // 23: BCC +3 → 28
        0x82, //       25: RSR
        0x6B, 0x01, // 26: BRA +1 → 29
        0x81, //       28: RSL
        0x49, //       29: NEXT (außen)
        0x87, 0x5A, 0x3C, 0x96, 0xE1, // 30: EOR 0x5A3C96E1
        0x4C, //       35: FINISH
    ];

    #[test]
    fn sa2_testvektor() {
        assert_eq!(sa2_key(&PROG1, 0x1a1b1c1d).unwrap(), 0x6a37f02e);
        assert_eq!(sa2_key(&PROG2, 0x5EED1234).unwrap(), 0xF340_915E);
        let f = Freischaltung::Verfahren { stufe: 1, art: VerfahrenArt::Sa2, daten: PROG1.to_vec() };
        assert_eq!(key_berechnen(&f, &[0x1a, 0x1b, 0x1c, 0x1d]).unwrap(), vec![0x6a, 0x37, 0xf0, 0x2e]);
        assert!(key_berechnen(&f, &[1, 2, 3]).is_err());
        assert!(key_berechnen(&Freischaltung::Unbekannt, &[0; 4]).is_err());
        assert!(key_berechnen(&Freischaltung::Keine, &[0; 4]).unwrap().is_empty());
    }

    #[test]
    fn sa2_unbekannter_befehl_ist_fehler() {
        assert!(sa2_key(&[0x00], 1).is_err());
        // abgeschnittener Operand und NEXT ohne FOR
        assert!(sa2_key(&[0x93, 0x01], 1).is_err());
        assert!(sa2_key(&[0x49], 1).is_err());
    }

    #[test]
    fn sa2_endlosschleife_bricht_ab() {
        // vier ineinander geschachtelte Schleifen zu je 255 Durchläufen
        let p = [0x68, 0xff, 0x68, 0xff, 0x68, 0xff, 0x68, 0xff, 0x81, 0x49, 0x49, 0x49, 0x49];
        assert!(sa2_key(&p, 1).is_err());
    }
}
