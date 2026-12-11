//! Auto-Scan-Protokolle in der Fahrzeug-Datenbank: Fehlertexte und
//! Labeldateien **je Steuergerät** (Teilenummer mit Index, Diagnoseadresse).
//!
//! Alle Protokolle landen in einer lokalen Quelle („Auto-Scan-Protokolle“,
//! Importart [`Importart::Protokoll`]), die mit jedem Protokoll ergänzt und nie
//! als Ganzes ersetzt wird. Die Texte erreichen die Anzeigen über den
//! gerätebezogenen Weg ([`super::teile::SgWissen::fehler`] →
//! [`crate::labels::LabelDb::dtc_description_geraet`]): eigene Fehlertexte
//! gehen weiter vor, und ein Code eines Geräts gilt nicht für andere Geräte.
//! Steuergeräte ohne Teilenummer im Protokoll haben keine Identität — ihre
//! Texte werden nicht übernommen (nur gezählt).
//!
//! Die Labeldatei („Labeldatei:“/„Labels:“) wird als Beleg `SCAN` in
//! `label_beleg` gespeichert; [`super::rohlabels`] nimmt ihn wie die Labeldatei
//! eines Diagnoseberichts. Die Quelle bleibt lokal (kein Export, keine API).

use super::{Db, Importart, QuellArt};
use crate::db::teile::norm;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};

/// Name der Quelle für übernommene Auto-Scan-Protokolle.
pub const QUELLE: &str = "Auto-Scan-Protokolle";

/// Was ein Protokoll in die Datenbank gebracht hat.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Uebernahme {
    pub neue_texte: usize,
    /// Texte von Steuergeräten ohne Teilenummer (nicht übernommen)
    pub ohne_teilenummer: usize,
    /// neu oder geändert gespeicherte Labeldatei-Belege
    pub labeldateien: usize,
}

impl Db {
    /// Ältere Programmstände führten die Quelle unter einem Namen mit Vorsilbe
    /// („…-Auto-Scan-Protokolle“): auf [`QUELLE`] bringen. Erkannt an Art und
    /// Importart, nicht am alten Namen. Beim Öffnen und nach einem Umzug.
    pub(super) fn protokoll_quelle_benennen(&self) -> Result<()> {
        self.con.execute(
            "UPDATE data_source SET source_name = ?2, origin = ?3 WHERE source_type = ?1 AND import_kind = ?4 AND source_name <> ?2 AND source_name LIKE '%-' || ?2",
            params![QuellArt::User.text(), QUELLE, crate::tr!("eigene Auto-Scan-Protokolle"), Importart::Protokoll.sql()],
        )?;
        Ok(())
    }

    /// Quelle der Auto-Scan-Protokolle (anlegen, falls es sie nicht gibt).
    fn protokoll_quelle(&self) -> Result<i64> {
        let id: Option<i64> = self
            .con
            .query_row(
                "SELECT id FROM data_source WHERE source_type = ?1 AND source_name = ?2 AND import_kind = ?3 ORDER BY id LIMIT 1",
                params![QuellArt::User.text(), QUELLE, Importart::Protokoll.sql()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            return Ok(id);
        }
        self.con.execute(
            "INSERT INTO data_source (source_type, source_name, version, license, origin, imported_at, local_only, import_kind) VALUES (?1, ?2, '', '', ?3, ?4, 1, ?5)",
            params![QuellArt::User.text(), QUELLE, crate::tr!("eigene Auto-Scan-Protokolle"), crate::report::now_local(), Importart::Protokoll.sql()],
        )?;
        Ok(self.con.last_insert_rowid())
    }

    /// Ein eingelesenes Protokoll übernehmen (eine Transaktion).
    pub fn scanprotokoll_uebernehmen(&self, p: &crate::scanprotokoll::Protokoll) -> Result<Uebernahme> {
        let tx = self.con.unchecked_transaction()?;
        let q = self.protokoll_quelle()?;
        let mut erg = Uebernahme::default();
        let hersteller = self.hersteller("Volkswagen", &[], Some(q))?;
        let jetzt = crate::report::now_local();
        for g in &p.geraete {
            let texte = crate::scanprotokoll::texte_geraet(g);
            let teil = norm(&g.teilenummer);
            if teil.is_empty() {
                erg.ohne_teilenummer += texte.len();
                continue;
            }
            let adresse = u16::from(g.adresse);
            // Steuergerät dieser Quelle mit gleicher Teilenummer und Adresse
            let ecu = {
                let mut st = tx.prepare_cached("SELECT id, software_number FROM ecu WHERE source_id = ?1 AND diagnostic_address = ?2")?;
                let v: Vec<(i64, String)> = st.query_map(params![q, adresse], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                v.into_iter().find(|(_, t)| norm(t) == teil).map(|(id, _)| id)
            };
            let ecu = match ecu {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO ecu (manufacturer_id, ecu_name, software_number, protocol, diagnostic_address, source_id) VALUES (?1, ?2, ?3, '', ?4, ?5)",
                        params![hersteller, g.name, g.teilenummer, adresse, q],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            for (code, text) in texte {
                let code = code.trim().to_ascii_uppercase();
                let alt: Option<(i64, String)> = tx
                    .query_row("SELECT id, title FROM dtc WHERE ecu_id = ?1 AND dtc_code = ?2 AND source_id = ?3", params![ecu, code, q], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                match alt {
                    None => {
                        tx.execute("INSERT INTO dtc (ecu_id, dtc_code, title, source_id) VALUES (?1, ?2, ?3, ?4)", params![ecu, code, text, q])?;
                        erg.neue_texte += 1;
                    }
                    // neueres Protokoll mit anderem Text (neuere Programmversion): übernehmen
                    Some((id, t)) if t != text => {
                        tx.execute("UPDATE dtc SET title = ?1 WHERE id = ?2", params![text, id])?;
                    }
                    Some(_) => {}
                }
            }
            if !g.labeldatei.is_empty() {
                let geaendert = tx.execute(
                    "INSERT INTO label_beleg (part_number, diagnostic_address, variant, kind, label_file, source_id, created_at) VALUES (?1, ?2, '', 'SCAN', ?3, ?4, ?5)
                     ON CONFLICT (part_number, diagnostic_address, variant, kind) DO UPDATE SET label_file = excluded.label_file, source_id = excluded.source_id, created_at = excluded.created_at
                     WHERE label_file <> excluded.label_file",
                    params![teil, adresse, g.labeldatei, q, jetzt],
                )?;
                erg.labeldateien += geaendert;
            }
        }
        tx.commit()?;
        Ok(erg)
    }

    /// Labeldateien, die importierte Protokolle für diese Teilenummer an einer der
    /// Adressen nennen.
    pub(crate) fn protokoll_labeldateien(&self, teil: &str, adressen: &[u16]) -> Result<Vec<String>> {
        let mut st = self.con.prepare_cached("SELECT diagnostic_address, label_file FROM label_beleg WHERE part_number = ?1 AND kind = 'SCAN'")?;
        let v: Vec<(u16, String)> = st.query_map(params![teil], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v.into_iter().filter(|(a, _)| adressen.contains(a)).map(|(_, l)| l).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DE: &str = "Montag,02,März,2026,09:15:30:12345\nDiagnoseprotokoll -- Prüfdatei\nVIN: WVWZZZ1KZ9W000042\n\
        Adresse 19: Prüfgateway  Labeldatei: DRV\\9Z9-907-530-V2.clb\nTeilenummer SW: 9Z9 907 530 AA\n1 Fehler gefunden:\n45678 - Gerätetext Gateway\n\
        Adresse 46: Prüfkomfort  Labeldatei: Keine\nTeilenummer SW: 9Z9 959 433 B\n1 Fehler gefunden:\n45678 - Gerätetext Komfort\n\
        Adresse 17: Ohne Nummer\n1 Fehler gefunden:\n45679 - Kein Gerät\n";
    const EN: &str = "Monday,02,March,2026,09:15:30:12345\nDiagnoseprotokoll -- Test file\nVIN: WVWZZZ1KZ9W000042\n\
        Address 19: Test gateway  Labels: DRV\\9Z9-907-530-V3.clb\nPart No SW: 9Z9 907 530 AA\n1 Fault Found:\n45678 - Device text gateway\n";

    #[test]
    fn texte_und_labeldatei_je_steuergeraet() {
        let db = Db::im_speicher().unwrap();
        let p = crate::scanprotokoll::lesen(DE).unwrap();
        assert_eq!(p.geraete[0].labeldatei, "DRV/9Z9-907-530-V2.clb");
        assert_eq!((p.geraete[0].name.as_str(), p.geraete[1].labeldatei.as_str()), ("Prüfgateway", ""));
        let e = db.scanprotokoll_uebernehmen(&p).unwrap();
        assert_eq!(e, Uebernahme { neue_texte: 2, ohne_teilenummer: 1, labeldateien: 1 });
        // derselbe Code an zwei Steuergeräten: je Gerät sein Text, nichts global
        let gw = db.wissen_zur_teilenummer_an("9Z9907530AA", Some(0x19)).unwrap().unwrap();
        let ko = db.wissen_zur_teilenummer_an("9Z9959433B", Some(0x46)).unwrap().unwrap();
        assert_eq!(gw.fehler.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Gerätetext Gateway"]);
        assert_eq!(ko.fehler.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Gerätetext Komfort"]);
        assert_eq!(db.fehlertext("45678").unwrap(), None, "kein allgemeiner Text");
        assert_eq!(db.protokoll_labeldateien("9Z9907530AA", &[0x19]).unwrap(), ["DRV/9Z9-907-530-V2.clb"]);
        assert!(db.protokoll_labeldateien("9Z9907530AA", &[0x46]).unwrap().is_empty());
        // noch einmal: nichts neu; englisches Protokoll mit anderer Labeldatei: Beleg geändert
        assert_eq!(db.scanprotokoll_uebernehmen(&p).unwrap(), Uebernahme { neue_texte: 0, ohne_teilenummer: 1, labeldateien: 0 });
        let en = crate::scanprotokoll::lesen(EN).unwrap();
        assert_eq!(en.geraete[0].labeldatei, "DRV/9Z9-907-530-V3.clb");
        assert_eq!(db.scanprotokoll_uebernehmen(&en).unwrap(), Uebernahme { neue_texte: 0, ohne_teilenummer: 0, labeldateien: 1 });
        assert_eq!(db.wissen_zur_teilenummer_an("9Z9907530AA", Some(0x19)).unwrap().unwrap().fehler[0].text, "Device text gateway");
        // eine Quelle, lokal, wird von einem gleichnamigen Datenpaket nicht ersetzt
        let q = db.quellen().unwrap();
        assert_eq!(q.len(), 1);
        assert!(q[0].nur_lokal && q[0].import == Importart::Protokoll);
        let paket = crate::db::paket::Datenpaket::aus_text(&format!("[quelle]\nname = \"{QUELLE}\"\n[[fehler]]\ncode = \"P0001\"\ntext = \"x\"\n"), false).unwrap();
        db.paket_importieren(&paket, QuellArt::User).unwrap();
        assert_eq!(db.quellen().unwrap().len(), 2);
        // Quelle entfernt: Texte und Belege weg
        assert!(db.quelle_entfernen(q[0].id).unwrap());
        assert!(db.protokoll_labeldateien("9Z9907530AA", &[0x19]).unwrap().is_empty());
        assert!(db.wissen_zur_teilenummer_an("9Z9907530AA", Some(0x19)).unwrap().is_none());
    }

    #[test]
    fn alter_quellenname_wird_angepasst() {
        let db = Db::im_speicher().unwrap();
        db.scanprotokoll_uebernehmen(&crate::scanprotokoll::lesen(DE).unwrap()).unwrap();
        let alt = format!("Alt-{QUELLE}");
        db.con.execute("UPDATE data_source SET source_name = ?1", params![alt]).unwrap();
        // ein Datenpaket mit ähnlichem Namen bleibt, wie es ist
        let paket = crate::db::paket::Datenpaket::aus_text(&format!("[quelle]\nname = \"Paket-{QUELLE}\"\n[[fehler]]\ncode = \"P0001\"\ntext = \"x\"\n"), false).unwrap();
        db.paket_importieren(&paket, QuellArt::User).unwrap();
        db.protokoll_quelle_benennen().unwrap();
        let mut namen: Vec<String> = db.quellen().unwrap().into_iter().map(|q| q.name).collect();
        namen.sort();
        assert_eq!(namen, [QUELLE.to_string(), format!("Paket-{QUELLE}")]);
        // weitere Protokolle landen in derselben Quelle
        db.scanprotokoll_uebernehmen(&crate::scanprotokoll::lesen(EN).unwrap()).unwrap();
        assert_eq!(db.quellen().unwrap().len(), 2);
    }
}
