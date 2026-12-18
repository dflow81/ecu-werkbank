//! Wissen zu einem Steuergerät über seine Teilenummer: Anpassungskanal-Namen,
//! Codier-Bits, Messwerte (DIDs) und Fehlertexte aus ALLEN Quellen der
//! Fahrzeug-Datenbank.
//!
//! Warum Teilenummer statt Adresse: Bei TP 2.0 sind die Kanal-Adressen nicht
//! die gewohnten Diagnoseadressen (Golf 6: Gateway 0x1F statt 0x19, Bordnetz
//! 0x20 statt 0x09). Die Teilenummer („5K0937086“) steht in der Kennung jedes
//! Steuergeräts und passt immer.

use super::diagnosedaten::{self, DiagnoseReferenz};
use super::paket::{PaketCodierung, PaketDid, PaketFehler};
use super::Db;
use anyhow::Result;
use rusqlite::params;
use std::collections::BTreeMap;

/// Was die Datenbank zu einer Teilenummer weiß (alle passenden Quellen zusammen).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SgWissen {
    /// Teilenummer, wie sie in der Datenbank steht
    pub teilenummer: String,
    pub name: String,
    /// Kanal → Name
    pub anpassung: BTreeMap<u16, String>,
    pub codierung: Vec<PaketCodierung>,
    pub dids: Vec<PaketDid>,
    pub fehler: Vec<PaketFehler>,
    pub diagnose: Vec<DiagnoseReferenz>,
    /// Service-Rückstellung (Kombi), aus der neuesten passenden Quelle
    pub service: Option<crate::service::Config>,
    /// Diagnoseadresse, zu der das Wissen gehört (falls bekannt)
    pub adresse: Option<u16>,
    /// Dieselbe Teilenummer steht auch an diesen Adressen (z. B. Kombi und
    /// Wegfahrsperre in einem Gerät). Deren Daten sind NICHT enthalten — mit
    /// der passenden Adresse nachschlagen.
    pub andere_adressen: Vec<u16>,
}

impl SgWissen {
    pub fn ist_leer(&self) -> bool {
        self.anpassung.is_empty() && self.codierung.is_empty() && self.dids.is_empty() && self.fehler.is_empty() && self.diagnose.is_empty() && self.service.is_none()
    }

    /// Name eines Anpassungskanals, falls bekannt.
    pub fn kanal(&self, kanal: u16) -> Option<&str> {
        self.anpassung.get(&kanal).map(String::as_str)
    }

    /// Kurzbeschreibung: „5K0937086: 12 Anpassungskanäle, 3 Codier-Bits“.
    pub fn zusammenfassung(&self) -> String {
        let mut t = Vec::new();
        for (n, w) in [
            (self.anpassung.len(), crate::tr!("Anpassungskanäle")),
            (self.codierung.len(), crate::tr!("Codier-Bits")),
            (self.dids.len(), crate::tr!("Messwerte")),
            (self.fehler.len(), crate::tr!("Fehlertexte")),
            (self.diagnose.iter().map(DiagnoseReferenz::anzahl).sum(), crate::tr!("Diagnosereferenzen")),
        ] {
            if n > 0 {
                t.push(format!("{n} {w}"));
            }
        }
        if self.service.as_ref().is_some_and(crate::service::Config::kann_zuruecksetzen) {
            t.push(crate::tr!("Service-Rückstellung"));
        }
        let mut z = format!("{}: {}", self.teilenummer, t.join(", "));
        if let Some(a) = self.adresse.filter(|_| !self.andere_adressen.is_empty()) {
            z += &crate::tr!(" (Adresse {a})", a = format!("{a:02X}"));
        }
        if !self.andere_adressen.is_empty() {
            let liste: Vec<String> = self.andere_adressen.iter().map(|a| format!("{a:02X}")).collect();
            z += &crate::tr!(" — dieselbe Teilenummer auch an Adresse {a}", a = liste.join(", "));
        }
        z
    }
}

/// Teilenummer vergleichbar machen: ohne Softwarestand und Leerzeichen, groß
/// („1K0907530AA  0081“ → „1K0907530AA“, „5K0 937 086 B“ → „5K0937086B“).
pub fn norm(t: &str) -> String {
    let gross = |x: &str| -> String { x.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect() };
    let teile: Vec<&str> = t.split_whitespace().collect();
    let Some(erstes) = teile.first() else { return String::new() };
    // ungruppiert („1K0907530AA 0081“): erster Block ist die Teilenummer
    if gross(erstes).len() >= 9 {
        return gross(erstes);
    }
    // gruppiert („5K0 937 086 B 0019“): drei Dreiergruppen, dann evtl. Index-Buchstaben
    let mut s: String = teile.iter().take(3).map(|x| gross(x)).collect();
    if let Some(z) = teile.get(3).filter(|z| z.len() <= 3 && z.chars().all(|c| c.is_ascii_alphabetic())) {
        s += &gross(z);
    }
    s
}

/// Quelle für selbst gelernte Service-Kennungen.
const SERVICE_QUELLE: &str = "Eigene Service-Kennungen";

impl Db {
    /// Gelernte Service-Rückstellung für eine Kombi-Teilenummer speichern —
    /// danach findet jedes Auto mit diesem Kombi sie automatisch. Bleibt lokal,
    /// bis du beim Export eine Lizenz angibst.
    pub fn service_speichern(&self, teilenummer: &str, name: &str, adresse: Option<u16>, c: &crate::service::Config) -> Result<()> {
        use rusqlite::OptionalExtension;
        let teil = norm(teilenummer);
        anyhow::ensure!(teil.len() >= 9, crate::tr!("Teilenummer „{a}“ ist zu kurz.", a = teilenummer));
        anyhow::ensure!(!c.werte.is_empty(), crate::tr!("Keine Service-Kennungen zum Speichern."));
        let tx = self.con.unchecked_transaction()?;
        let q: i64 = match tx
            .query_row("SELECT id FROM data_source WHERE source_type = 'USER' AND source_name = ?1 ORDER BY id LIMIT 1", params![SERVICE_QUELLE], |r| r.get(0))
            .optional()?
        {
            Some(id) => id,
            None => self.quelle_anlegen(super::QuellArt::User, SERVICE_QUELLE, "", "", &crate::tr!("am eigenen Auto gelernt (Vorher/Nachher bzw. Wertesuche)"))?,
        };
        let vw = self.hersteller("Volkswagen", &["WVW", "WV1", "WV2", "WV3"], None)?;
        let ecu: i64 = match tx.query_row("SELECT id FROM ecu WHERE source_id = ?1 AND software_number = ?2", params![q, teil], |r| r.get(0)).optional()? {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO ecu (manufacturer_id, ecu_name, software_number, protocol, diagnostic_address, can_tx, can_rx, source_id) VALUES (?1, ?2, ?3, 'UDS', ?4, ?5, ?6, ?7)",
                    params![vw, name, teil, adresse, c.tx, c.rx, q],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.execute(
            "INSERT INTO ecu_service_config (ecu_id, content) VALUES (?1, ?2) ON CONFLICT (ecu_id) DO UPDATE SET content = excluded.content",
            params![ecu, serde_json::to_string(c)?],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Platzhalter ohne Information („Kanal 4“, „Kanal 004“).
pub fn ist_platzhalter(name: &str) -> bool {
    let n = name.trim();
    n.is_empty() || n.strip_prefix("Kanal").is_some_and(|r| !r.trim().is_empty() && r.trim().chars().all(|c| c.is_ascii_digit()))
}

/// Wie gut passt `gespeichert` zu `gesucht`? 3 = gleich, 2 = einer beginnt mit
/// dem anderen (fehlender Index-Buchstabe), 1 = gleiche Grundnummer (9 Zeichen).
pub(super) fn passt(gesucht: &str, gespeichert: &str) -> u8 {
    if gesucht.len() < 9 || gespeichert.len() < 9 {
        return 0;
    }
    if gesucht == gespeichert {
        3
    } else if gesucht.starts_with(gespeichert) || gespeichert.starts_with(gesucht) {
        2
    } else if gesucht[..9] == gespeichert[..9] {
        1
    } else {
        0
    }
}

impl Db {
    /// Alles zu einer Teilenummer aus allen Quellen, ohne bekannte Adresse.
    /// Steht die Teilenummer an mehreren Adressen, kommt nur das
    /// adressunabhängige Wissen zurück (siehe [`SgWissen::andere_adressen`]).
    pub fn wissen_zur_teilenummer(&self, teilenummer: &str) -> Result<Option<SgWissen>> {
        self.wissen_zur_teilenummer_an(teilenummer, None)
    }

    /// Alles zu einer Teilenummer aus allen Quellen. Es zählen nur die am
    /// besten passenden Einträge (genau gleich vor „ohne Index“ vor „gleiche
    /// Grundnummer“); bei gleichem Kanal gewinnt die neuere Quelle.
    ///
    /// Gleiche Teilenummer an mehreren Diagnoseadressen (ein Gerät mit zwei
    /// Funktionen, z. B. Kombi 17 und Wegfahrsperre 25): Es wird nur das Wissen
    /// EINER Adresse genommen — der angegebenen, sonst der einzigen. Passt keine,
    /// bleiben nur Einträge ohne Adresse; die übrigen Adressen stehen in
    /// [`SgWissen::andere_adressen`]. So mischen sich nie Codier-Bits oder
    /// Sollwerte zweier Funktionen.
    pub fn wissen_zur_teilenummer_an(&self, teilenummer: &str, adresse: Option<u16>) -> Result<Option<SgWissen>> {
        let gesucht = norm(teilenummer);
        if gesucht.len() < 9 {
            return Ok(None);
        }
        let mut st = self.con.prepare("SELECT id, software_number, ecu_name, diagnostic_address FROM ecu WHERE software_number <> '' ORDER BY source_id, id")?;
        let alle: Vec<(i64, String, String, Option<u16>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        let bewertet: Vec<(u8, i64, String, String, Option<u16>)> = alle.into_iter().map(|(id, t, n, a)| (passt(&gesucht, &norm(&t)), id, t, n, a)).filter(|(p, ..)| *p > 0).collect();
        let Some(beste) = bewertet.iter().map(|(p, ..)| *p).max() else { return Ok(None) };
        let bewertet: Vec<_> = bewertet.into_iter().filter(|(p, ..)| *p == beste).collect();
        let mut adressen: Vec<u16> = bewertet.iter().filter_map(|(.., a)| *a).collect();
        adressen.sort_unstable();
        adressen.dedup();
        let gewaehlt = match adresse {
            Some(a) if adressen.contains(&a) => Some(a),
            _ if adressen.len() == 1 => Some(adressen[0]),
            _ => None,
        };
        let mut w = SgWissen { adresse: gewaehlt, andere_adressen: adressen.iter().copied().filter(|a| Some(*a) != gewaehlt).collect(), ..Default::default() };
        // Einträge ohne Adresse gelten für alle; sonst nur die gewählte Adresse
        let bewertet: Vec<(u8, i64, String, String)> = bewertet.into_iter().filter(|(.., a)| a.is_none() || *a == gewaehlt).map(|(p, id, t, n, _)| (p, id, t, n)).collect();
        if bewertet.is_empty() {
            w.teilenummer = gesucht;
            return Ok((!w.andere_adressen.is_empty()).then_some(w));
        }
        let mut an = self.con.prepare("SELECT channel, name FROM adaptation WHERE ecu_id = ?1 ORDER BY id")?;
        let mut co = self.con.prepare("SELECT byte_index, bit_index, label, requires, excludes FROM coding_item WHERE ecu_id = ?1 ORDER BY byte_index, bit_index")?;
        let mut di = self.con.prepare("SELECT did, name, unit, factor, \"offset\" FROM did WHERE ecu_id = ?1 ORDER BY did")?;
        let mut fe = self.con.prepare("SELECT dtc_code, title FROM dtc WHERE ecu_id = ?1 ORDER BY id")?;
        let teilen = |s: String| -> Vec<String> { s.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect() };
        for (_, id, teil, name) in bewertet {
            w.teilenummer = norm(&teil);
            // Service-Kennungen: nur die neueste Quelle legt fest, welche Kennungen es gibt
            // und ob sich etwas zurückstellen lässt (Liste ist nach Quelle sortiert) — eine
            // ältere oder andere Quelle bringt nie zusätzliche Kennungen oder Rückstellwerte
            // ein. Sie darf nur die Art eines schon vorhandenen Lesewerts präzisieren, und
            // nur bei nachweislich demselben Lesevorgang: CAN-Ziel (tx/rx), DID, Ausschnitt
            // (offset/laenge), Faktor, Vorzeichen — zwei Felder derselben DID mit
            // unterschiedlichem Ausschnitt bleiben dabei eigenständig.
            if beste >= 2 {
                if let Some(c) = super::paket::service_laden(&self.con, id)? {
                    let mut neue = c;
                    if let Some(bisher) = w.service.take() {
                        if bisher.tx == neue.tx && bisher.rx == neue.rx {
                            for alt in &bisher.werte {
                                let signatur = (alt.did, alt.offset, alt.laenge, alt.faktor, alt.vorzeichen);
                                if let Some(ziel) = neue.werte.iter_mut().find(|z| (z.did, z.offset, z.laenge, z.faktor, z.vorzeichen) == signatur) {
                                    if crate::service::gruppe(ziel.art).is_none() && crate::service::gruppe(alt.art).is_some() {
                                        ziel.art = alt.art;
                                    }
                                }
                            }
                        }
                    }
                    w.service = Some(neue);
                }
            }
            if beste == 3 {
                let daten = diagnosedaten::ecu_laden(&self.con, id)?;
                if !daten.ist_leer() && !w.diagnose.contains(&daten) {
                    w.diagnose.push(daten);
                }
            }
            if !name.trim().is_empty() {
                w.name = name;
            }
            for r in an.query_map(params![id], |r| Ok((r.get::<_, u16>(0)?, r.get::<_, String>(1)?)))? {
                let (k, n) = r?;
                if !ist_platzhalter(&n) {
                    w.anpassung.insert(k, n);
                }
            }
            for r in co.query_map(params![id], |r| {
                Ok(PaketCodierung { byte: r.get(0)?, bit: r.get(1)?, name: r.get(2)?, benoetigt: teilen(r.get(3)?), schliesst_aus: teilen(r.get(4)?) })
            })? {
                let c = r?;
                w.codierung.retain(|x| (x.byte, x.bit) != (c.byte, c.bit));
                w.codierung.push(c);
            }
            let mut werttexte = super::paket::werttexte_laden(&self.con, id)?;
            for r in di.query_map(params![id], |r| Ok(PaketDid { did: r.get(0)?, name: r.get(1)?, einheit: r.get(2)?, faktor: r.get(3)?, offset: r.get(4)?, texte: Vec::new() }))? {
                let mut d = r?;
                d.texte = werttexte.remove(&d.did).unwrap_or_default();
                w.dids.retain(|x| x.did != d.did);
                w.dids.push(d);
            }
            for r in fe.query_map(params![id], |r| Ok(PaketFehler { code: r.get(0)?, text: r.get(1)? }))? {
                let f = r?;
                w.fehler.retain(|x| x.code != f.code);
                w.fehler.push(f);
            }
        }
        w.codierung.sort_by_key(|c| (c.byte, c.bit));
        w.dids.sort_by_key(|d| d.did);
        Ok((!w.ist_leer() || !w.andere_adressen.is_empty()).then_some(w))
    }

    /// Anpassungskanäle mit Platzhalter-Namen („Kanal 4“) löschen — sie sagen
    /// nichts, die Nummer zeigt das Programm ohnehin. Gibt die Anzahl zurück.
    pub fn platzhalter_entfernen(&self) -> Result<usize> {
        let mut st = self.con.prepare("SELECT id, name FROM adaptation")?;
        let weg: Vec<i64> = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .filter(|(_, n)| ist_platzhalter(n))
            .map(|(id, _)| id)
            .collect();
        let tx = self.con.unchecked_transaction()?;
        for id in &weg {
            tx.execute("DELETE FROM adaptation WHERE id = ?1", params![id])?;
        }
        tx.commit()?;
        Ok(weg.len())
    }
}

/// Wissen zu einer Teilenummer aus der Nutzer-Datenbank (nur lesend, eigene
/// Verbindung — darf auch aus Hintergrund-Arbeiten aufgerufen werden).
/// `adresse`: Diagnoseadresse des Steuergeräts, falls bekannt (siehe
/// [`Db::wissen_zur_teilenummer_an`]).
pub fn wissen_falls_vorhanden(teilenummer: &str, adresse: Option<u16>) -> Option<SgWissen> {
    let p = super::standard_pfad();
    if !p.exists() {
        return None;
    }
    Db::nur_lesen(&p).ok()?.wissen_zur_teilenummer_an(teilenummer, adresse).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::paket::Datenpaket;
    use crate::db::QuellArt;

    #[test]
    fn normalisieren_und_platzhalter() {
        assert_eq!(norm("1K0907530AA  0081"), "1K0907530AA");
        assert_eq!(norm("5K0 937 086"), "5K0937086");
        assert_eq!(norm("5K0 937 086 0019"), "5K0937086");
        assert_eq!(norm("5k0937086"), "5K0937086");
        assert_eq!(norm("1K0907379CD 0120"), "1K0907379CD");
        assert_eq!(norm("5K0 937 086 B 0019"), "5K0937086B");
        assert!(ist_platzhalter("Kanal 4"));
        assert!(ist_platzhalter("Kanal 004"));
        assert!(!ist_platzhalter("Kanal für Standheizung"));
        assert!(!ist_platzhalter("Komfortblinken"));
    }

    #[test]
    fn findet_nach_teilenummer_ueber_quellen() {
        let db = Db::im_speicher().unwrap();
        let p = |name: &str, teil: &str, rest: &str| {
            Datenpaket::aus_text(
                &format!("[quelle]\nname = \"{name}\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x09\nname = \"Bordnetz\"\nteilenummer = \"{teil}\"\n{rest}"),
                false,
            )
            .unwrap()
        };
        db.paket_importieren(&p("A", "5K0937086", "anpassung = [{ kanal = 7, name = \"Standheizung\" }, { kanal = 4, name = \"Kanal 4\" }]\n"), QuellArt::User).unwrap();
        db.paket_importieren(&p("B", "5K0937086  0019", "anpassung = [{ kanal = 7, name = \"Standheizung aus\" }]\ncodierung = [{ byte = 0, bit = 1, name = \"TFL\" }]\n"), QuellArt::User).unwrap();
        db.paket_importieren(&p("C", "5K0937086B", "anpassung = [{ kanal = 9, name = \"nur B-Index\" }]\n"), QuellArt::User).unwrap();
        db.paket_importieren(&p("D", "1K0907379", "anpassung = [{ kanal = 1, name = \"ABS\" }]\n"), QuellArt::User).unwrap();
        let w = db.wissen_zur_teilenummer("5K0937086  0019").unwrap().unwrap();
        // genau passend: A und B; C (anderer Index) nur, wenn nichts Besseres da ist
        assert_eq!(w.kanal(7), Some("Standheizung aus"), "neuere Quelle gewinnt");
        assert_eq!(w.kanal(4), None, "Platzhalter zählt nicht");
        assert_eq!(w.kanal(9), None);
        assert_eq!(w.codierung.len(), 1);
        let w = db.wissen_zur_teilenummer("5K0937086B").unwrap().unwrap();
        assert_eq!(w.kanal(9), Some("nur B-Index"));
        let w = db.wissen_zur_teilenummer("5K0937086C").unwrap().unwrap();
        assert!(w.kanal(7).is_some(), "ohne genauen Treffer: gleiche Grundnummer");
        assert!(db.wissen_zur_teilenummer("6R0937085").unwrap().is_none());
        assert!(db.wissen_zur_teilenummer("").unwrap().is_none());
        // Platzhalter werden schon beim Import übersprungen …
        assert_eq!(db.platzhalter_entfernen().unwrap(), 0);
        // … ältere Einträge räumt „Aufräumen“ weg
        let q = db.quellen().unwrap()[0].id;
        let e: i64 = db.con.query_row("SELECT id FROM ecu LIMIT 1", [], |r| r.get(0)).unwrap();
        db.con.execute("INSERT INTO adaptation (ecu_id, channel, name, source_id) VALUES (?1, 5, 'Kanal 5', ?2)", params![e, q]).unwrap();
        assert_eq!(db.platzhalter_entfernen().unwrap(), 1);
    }

    #[test]
    fn gleiche_teilenummer_an_zwei_adressen_wird_nicht_gemischt() {
        let db = Db::im_speicher().unwrap();
        let p = Datenpaket::aus_text(
            r#"
[quelle]
name = "Kombi mit Wegfahrsperre"
[[hersteller]]
name = "Volkswagen"
[[hersteller.steuergeraet]]
adresse = 0x17
name = "Kombi"
teilenummer = "1X0920000A"
codierung = [{ byte = 0, bit = 0, name = "Kombi-Bit" }]
[hersteller.steuergeraet.diagnosereferenz]
uds_anpassungen = [{ kennung = "IDE00001", name = "Service: Inspektion", asam = "EV_K", version = "001", rod = "k.rod" }]
[[hersteller.steuergeraet]]
adresse = 0x25
name = "Wegfahrsperre"
teilenummer = "1X0920000A"
codierung = [{ byte = 0, bit = 0, name = "WFS-Bit" }]
"#,
            false,
        )
        .unwrap();
        db.paket_importieren(&p, QuellArt::User).unwrap();
        let k = db.wissen_zur_teilenummer_an("1X0920000A", Some(0x17)).unwrap().unwrap();
        assert_eq!((k.name.as_str(), k.codierung[0].name.as_str(), k.adresse, k.andere_adressen.as_slice()), ("Kombi", "Kombi-Bit", Some(0x17), &[0x25][..]));
        assert_eq!(k.diagnose.len(), 1);
        let w = db.wissen_zur_teilenummer_an("1X0920000A", Some(0x25)).unwrap().unwrap();
        assert_eq!((w.codierung.len(), w.codierung[0].name.as_str()), (1, "WFS-Bit"));
        assert!(w.diagnose.is_empty(), "Kombi-Anpassungen gehören nicht zur Wegfahrsperre");
        // ohne (oder mit unbekannter) Adresse: nichts Gemischtes, nur der Hinweis
        for a in [None, Some(0x99)] {
            let u = db.wissen_zur_teilenummer_an("1X0920000A", a).unwrap().unwrap();
            assert!(u.codierung.is_empty() && u.diagnose.is_empty() && u.adresse.is_none());
            assert_eq!(u.andere_adressen, [0x17, 0x25]);
            assert!(u.zusammenfassung().contains("17, 25"), "{}", u.zusammenfassung());
        }
        // nur eine Adresse bekannt: andere Adresse am Auto (TP 2.0) stört nicht
        let e = Datenpaket::aus_text("[quelle]\nname = \"E\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x19\nname = \"Gateway\"\nteilenummer = \"1X0907530\"\ncodierung = [{ byte = 1, name = \"G\" }]\n", false).unwrap();
        db.paket_importieren(&e, QuellArt::User).unwrap();
        assert_eq!(db.wissen_zur_teilenummer_an("1X0907530", Some(0x1F)).unwrap().unwrap().codierung.len(), 1);
    }

    #[test]
    fn service_aus_mehreren_quellen_bevorzugt_belegte_gruppierung_bei_gleichem_lesevorgang() {
        use crate::service::{gruppe, Gruppe};
        // Eigene Komplettdatei fürs Golf-6-Kombi: dieselben Kennungen/Lesewerte wie die
        // Community-Daten, aber mit dem generischen (nicht belegten) „seit Service“.
        let komplettdatei = || {
            Datenpaket::aus_text(
                r#"
[quelle]
name = "Meine Komplettdatei"
[[hersteller]]
name = "Volkswagen"
[[hersteller.steuergeraet]]
adresse = 0x17
name = "Kombiinstrument"
teilenummer = "5K0920860F"

[hersteller.steuergeraet.service]
tx = 0x714
rx = 0x77E
sitzung = 0x03

[[hersteller.steuergeraet.service.werte]]
art = "km_seit_service"
did = 0x2243
laenge = 2
faktor = 100.0

[[hersteller.steuergeraet.service.werte]]
art = "tage_seit_service"
did = 0x2244
laenge = 2
"#,
                false,
            )
            .unwrap()
        };
        for reihenfolge in ["Community zuerst", "Komplettdatei zuerst"] {
            let db = Db::im_speicher().unwrap();
            if reihenfolge == "Community zuerst" {
                db.community_uebernehmen().unwrap();
                db.paket_importieren(&komplettdatei(), QuellArt::User).unwrap();
            } else {
                db.paket_importieren(&komplettdatei(), QuellArt::User).unwrap();
                db.community_uebernehmen().unwrap();
            }
            let w = db.wissen_zur_teilenummer_an("5K0920860F", Some(0x17)).unwrap().unwrap();
            let cfg = w.service.unwrap_or_else(|| panic!("{reihenfolge}: keine Service-Konfiguration gefunden"));
            assert!(!cfg.kann_zuruecksetzen(), "{reihenfolge}: nur lesen — keine Rückstellung");
            let art = |did: u16| cfg.werte.iter().find(|x| x.did == did).unwrap_or_else(|| panic!("{reihenfolge}: Kennung {did:#06X} fehlt")).art;
            assert_eq!(gruppe(art(0x2243)), Some(Gruppe::Oelservice), "{reihenfolge}: 0x2243 muss Ölservice (WIV/ESI) bleiben");
            assert_eq!(gruppe(art(0x2244)), Some(Gruppe::Oelservice), "{reihenfolge}: 0x2244 muss Ölservice (WIV/ESI) bleiben");
        }
    }

    #[test]
    fn service_praezisiert_nur_die_art_und_uebernimmt_keine_aelteren_rueckstellwerte() {
        use crate::service::{gruppe, Art, Gruppe};
        // Ältere Quelle: eine Rückstellwert-Kennung (0x2203, nur hier vorhanden) und zwei
        // eigenständige Felder derselben Kennung 0x2250 — unterschiedlicher Ausschnitt
        // (Byte 0 bzw. Byte 2), eines davon ebenfalls mit Rückstellwert.
        let alt = Datenpaket::aus_text(
            r#"
[quelle]
name = "Alt (mit Rückstellwerten)"
[[hersteller]]
name = "Volkswagen"
[[hersteller.steuergeraet]]
adresse = 0x17
name = "Kombiinstrument"
teilenummer = "9X0920000A"

[hersteller.steuergeraet.service]
tx = 0x714
rx = 0x77E
sitzung = 0x03

[[hersteller.steuergeraet.service.werte]]
art = "km_bis_oelwechsel"
did = 0x2203
offset = 0
laenge = 2
faktor = 1.0
vorzeichen = true
reset = "3A 98"

[[hersteller.steuergeraet.service.werte]]
art = "km_seit_oelwechsel"
did = 0x2250
offset = 0
laenge = 2
faktor = 1.0
vorzeichen = false

[[hersteller.steuergeraet.service.werte]]
art = "tage_bis_inspektion"
did = 0x2250
offset = 2
laenge = 2
faktor = 1.0
vorzeichen = false
reset = "01 6D"
"#,
            false,
        )
        .unwrap();
        // Neuere, rein lesende Quelle: nur die Kennung 0x2250 bei Byte 0 — mit der
        // generischen, nicht belegten Art. Nichts zu 0x2203 oder Byte 2 von 0x2250.
        let neu = Datenpaket::aus_text(
            r#"
[quelle]
name = "Neu (rein lesend)"
[[hersteller]]
name = "Volkswagen"
[[hersteller.steuergeraet]]
adresse = 0x17
name = "Kombiinstrument"
teilenummer = "9X0920000A"

[hersteller.steuergeraet.service]
tx = 0x714
rx = 0x77E
sitzung = 0x03

[[hersteller.steuergeraet.service.werte]]
art = "km_seit_service"
did = 0x2250
offset = 0
laenge = 2
faktor = 1.0
vorzeichen = false
"#,
            false,
        )
        .unwrap();

        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&alt, QuellArt::User).unwrap();
        db.paket_importieren(&neu, QuellArt::User).unwrap();

        let w = db.wissen_zur_teilenummer_an("9X0920000A", Some(0x17)).unwrap().unwrap();
        let cfg = w.service.expect("Service-Konfiguration erwartet");

        // Nur die Kennung der neueren Quelle bleibt übrig — nichts von „alt“ zusätzlich.
        assert_eq!(cfg.werte.len(), 1, "{:?}", cfg.werte);
        assert!(cfg.werte.iter().all(|x| x.did != 0x2203), "Rückstellwert-Kennung einer älteren Quelle darf nicht übernommen werden");
        assert!(!cfg.werte.iter().any(|x| x.did == 0x2250 && x.offset == 2), "zweites Feld derselben Kennung (anderer Ausschnitt) bleibt eigenständig, nicht übernommen");

        // Die Art des übrig gebliebenen Lesewerts ist präzisiert (CAN-Ziel/DID/Ausschnitt/
        // Faktor/Vorzeichen passen exakt zur älteren, belegten Wert), aber nichts sonst.
        let feld = cfg.werte.first().unwrap();
        assert_eq!((feld.did, feld.offset, feld.laenge), (0x2250, 0, 2));
        assert_eq!(feld.art, Art::KmSeitOelwechsel, "Art wird aus der älteren, belegten Quelle präzisiert");
        assert_eq!(gruppe(feld.art), Some(Gruppe::Oelservice));
        assert!(feld.reset.is_empty(), "kein Rückstellwert aus der älteren Quelle übernommen");

        // Die Konfiguration bleibt insgesamt rein lesend — wie die neuere Quelle es vorgab.
        assert!(!cfg.kann_zuruecksetzen(), "{:?}", cfg.werte);
    }
}
