//! Datenabdeckung je Fahrzeug: Welche Namen kennt die Datenbank für die
//! Steuergeräte, die der gespeicherte Scan identifiziert hat?
//!
//! Für jedes Steuergerät des Scans werden — auf demselben Weg wie in der
//! Diagnose ([`Db::anzeigenamen_mit`]) — Messwertfelder, Anpassungskanäle und
//! Codierbeschreibungen gezählt, je mit ihren Quellen (eigene Labels,
//! Datenpakete, Rohlabels …). Fälle ohne sichere Zuordnung werden benannt:
//! keine Teilenummer oder Adresse im Scan (Identität unbekannt), mehrere mögliche
//! Diagnoseadressen, mehrdeutige Rohlabels, sich widersprechende Quellen.
//!
//! Das ist etwas anderes als die Scan-Abdeckung ([`crate::report::ScanReport::abdeckung`]):
//! die zählt, welche Steuergeräte geantwortet haben bzw. offen blieben. Geräte ohne
//! Antwort stehen nicht im Scan und darum auch nicht hier.

use super::anzeigenamen::{Anzeigenamen, Eintrag, Geraeteadresse, Rohstand};
use super::asam_katalog::{zusatztext, AsamErgebnis, AsamZuordnungsErgebnis};
use super::web_beleg::{web_zusatztext, WebZuordnungsErgebnis};
use super::Db;
use crate::report::{ModuleReport, ScanReport};
use anyhow::Result;
use std::collections::BTreeMap;

/// Namen einer Art (Messwertfelder, Kanäle oder Codierung) mit ihren Quellen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bereich {
    pub anzahl: usize,
    /// (Quelle, Anzahl), größte zuerst
    pub quellen: Vec<(String, usize)>,
}

impl Bereich {
    fn aus<'a>(e: impl Iterator<Item = &'a Eintrag>) -> Bereich {
        let mut je: BTreeMap<String, usize> = BTreeMap::new();
        let mut anzahl = 0;
        for x in e {
            anzahl += 1;
            *je.entry(if x.quelle.is_empty() { crate::tr!("(ohne Quelle)") } else { x.quelle.clone() }).or_default() += 1;
        }
        let mut quellen: Vec<(String, usize)> = je.into_iter().collect();
        quellen.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Bereich { anzahl, quellen }
    }

    pub fn text(&self) -> String {
        if self.anzahl == 0 {
            return crate::tr!("keine");
        }
        let q = self.quellen.iter().map(|(n, z)| format!("{n} {z}")).collect::<Vec<_>>().join(", ");
        format!("{} ({q})", self.anzahl)
    }
}

/// Abdeckungsstatus eines Steuergeräts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
    /// Teilenummer oder Adresse fehlt im Scan — keine Zuordnung möglich
    Unbekannt,
    /// Zuordnung nicht eindeutig (Adressen, Rohlabels, widersprüchliche Quellen)
    Mehrdeutig,
    /// Teilenummer bekannt, aber keine Namen in der Datenbank
    Keine,
    /// Namen für einen Teil der Arten (Messwertfelder, Kanäle, Codierung)
    Teilweise,
    /// Namen für alle drei Arten
    Vorhanden,
}

impl Stand {
    pub fn text(&self) -> String {
        match self {
            Stand::Unbekannt => crate::tr!("Identität unbekannt"),
            Stand::Mehrdeutig => crate::tr!("Zuordnung mehrdeutig"),
            Stand::Keine => crate::tr!("keine Namen"),
            Stand::Teilweise => crate::tr!("teilweise"),
            Stand::Vorhanden => crate::tr!("Namen vorhanden"),
        }
    }
}

/// Ein Steuergerät des Scans.
#[derive(Debug, Clone, PartialEq)]
pub struct GeraetAbdeckung {
    /// „0x20  Bordnetz“
    pub titel: String,
    pub protokoll: String,
    /// Teilenummer wie gelesen (leer = keine)
    pub teil: String,
    /// mögliche Diagnoseadressen
    pub adressen: Vec<u16>,
    pub felder: Bereich,
    /// benannte UDS-Messwerte (Kennungen/DIDs) genau dieses Geräts
    pub kennungen: Bereich,
    pub kanaele: Bereich,
    pub codierung: Bereich,
    pub stand: Stand,
    /// in der Datenbank nachgeschlagen (sonst fehlte eine eindeutige Zuordnung)
    pub nachgeschlagen: bool,
    /// Gründe und Hinweise (Rohlabels, Widersprüche, ähnliche Teilenummern …)
    pub hinweise: Vec<String>,
    /// TP-2.0-Kanal ohne belegte Umsetzung: die Diagnoseadresse ist nur angenommen
    pub adresse_angenommen: bool,
    /// Adresse nicht aus dem Scan, sondern aus gespeicherten Angaben abgeleitet (wie)
    pub adresse_abgeleitet: Option<String>,
    /// was die Rohlabels beigetragen haben (verwendet oder warum nicht)
    pub rohlabel: Option<Rohstand>,
    /// Textkatalog-Zuordnung je `AsamZuordnung` des Geräts (leer, wenn keine
    /// vorhanden oder die Adresse nicht eindeutig ist)
    pub asam_katalog: Vec<AsamZuordnungsErgebnis>,
    /// Web-Diagnosenachweise je `AsamZuordnung` des Geräts (leer, wenn keine
    /// vorhanden oder die Adresse nicht eindeutig ist) — rein informativ, siehe
    /// `web_beleg.rs`: ändert nie `stand` oder bestätigte Namen.
    pub web_belege: Vec<WebZuordnungsErgebnis>,
}

impl GeraetAbdeckung {
    /// Ist das Gerät eindeutig identifiziert? Teilenummer (mit Index, falls einer
    /// gelesen wurde), genau eine Diagnoseadresse, nicht nur angenommen.
    pub fn eindeutig(&self) -> bool {
        self.nachgeschlagen && self.adressen.len() == 1 && !self.adresse_angenommen && super::teile::norm(&self.teil).len() >= 9
    }

    pub fn zeilen(&self) -> Vec<String> {
        let wo = if self.adressen.is_empty() { "–".to_string() } else { self.adressen.iter().map(|a| format!("{a:02X}")).collect::<Vec<_>>().join("/") };
        let teil = if self.teil.is_empty() { "–" } else { self.teil.as_str() };
        let mut z = vec![format!("{} [{}] {} {} {} — {}", self.titel.trim(), self.protokoll, crate::tr!("Teilenummer"), teil, crate::tr!("Adresse {a}", a = wo), self.stand.text())];
        if self.nachgeschlagen {
            z.push(format!("    {}: {}", crate::tr!("Messwertfelder"), self.felder.text()));
            if self.kennungen.anzahl > 0 || self.protokoll == "UDS" {
                z.push(format!("    {}: {}", crate::tr!("Messwerte (UDS-Kennungen)"), self.kennungen.text()));
            }
            z.push(format!("    {}: {}", crate::tr!("Anpassungskanäle"), self.kanaele.text()));
            z.push(format!("    {}: {}", crate::tr!("Codierung"), self.codierung.text()));
        }
        z.extend(self.hinweise.iter().map(|h| format!("    ⚠ {h}")));
        z
    }
}

/// Ergebnis für einen Scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Datenabdeckung {
    pub scan_vom: String,
    pub geraete: Vec<GeraetAbdeckung>,
}

impl Datenabdeckung {
    /// Anzahl Geräte je Stand.
    pub fn zaehlen(&self) -> BTreeMap<Stand, usize> {
        let mut m = BTreeMap::new();
        for g in &self.geraete {
            *m.entry(g.stand.clone()).or_default() += 1;
        }
        m
    }

    pub fn kurz(&self) -> String {
        let z = self.zaehlen();
        let teile: Vec<String> = [Stand::Vorhanden, Stand::Teilweise, Stand::Keine, Stand::Mehrdeutig, Stand::Unbekannt]
            .into_iter()
            .filter_map(|s| z.get(&s).map(|n| format!("{n} {}", s.text())))
            .collect();
        crate::tr!("{a} Steuergeräte: {b}", a = self.geraete.len(), b = teile.join(", "))
    }

    pub fn zeilen(&self) -> Vec<String> {
        let mut z = vec![crate::tr!("Datenabdeckung zum Scan vom {a}: {b}", a = &self.scan_vom, b = self.kurz())];
        z.push(crate::tr!("(Namen aus der Datenbank je identifiziertem Steuergerät; welche Steuergeräte geantwortet haben, zeigt die Scan-Abdeckung.)"));
        for g in &self.geraete {
            z.extend(g.zeilen());
        }
        z
    }
}

fn adresse_von(m: &ModuleReport) -> Option<Geraeteadresse> {
    let a = m.address?;
    Some(if m.protocol == "TP 2.0" { Geraeteadresse::Tp20(u8::try_from(a).ok()?) } else { Geraeteadresse::Diagnose(a) })
}

impl Db {
    /// Diagnoseadressen eines Geräts ohne Adresse im Scan aus gespeicherten Angaben:
    /// zuerst Steuergeräte mit derselben CAN-Anfrage-ID, sonst mit derselben
    /// Teilenummer (einschließlich Index). (Adressen, woher)
    fn adresse_ableiten(&self, teil: &str, can: &str) -> Result<(Vec<u16>, String)> {
        let sammeln = |sql: &str, p: &dyn rusqlite::ToSql| -> Result<Vec<u16>> {
            let mut st = self.con.prepare(sql)?;
            let mut v: Vec<u16> = st.query_map([p], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v.sort_unstable();
            v.dedup();
            Ok(v)
        };
        if let Some((tx, _)) = crate::profil::parse_can(can) {
            let v = sammeln("SELECT diagnostic_address FROM ecu WHERE can_tx = ?1 AND diagnostic_address IS NOT NULL", &tx)?;
            if !v.is_empty() {
                return Ok((v, crate::tr!("laut Datenbank zur CAN-ID {a}", a = format!("{tx:#05x}"))));
            }
        }
        let v = sammeln("SELECT diagnostic_address FROM ecu WHERE upper(replace(replace(software_number, ' ', ''), '-', '')) = ?1 AND diagnostic_address IS NOT NULL", &super::teile::norm(teil))?;
        Ok((v, crate::tr!("laut Datenbank zur Teilenummer")))
    }

    /// Benannte UDS-Kennungen (DIDs) der Steuergeräte mit genau dieser Teilenummer
    /// an einer der Adressen, je Quelle.
    fn kennungen_bereich(&self, teil: &str, adressen: &[u16]) -> Result<Bereich> {
        let gesucht = super::teile::norm(teil);
        let mut st = self.con.prepare_cached(
            "SELECT e.software_number, e.diagnostic_address, s.source_name FROM did d JOIN ecu e ON e.id = d.ecu_id JOIN data_source s ON s.id = d.source_id WHERE d.name <> '' AND e.software_number <> ''",
        )?;
        let zeilen: Vec<(String, Option<u16>, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut je: BTreeMap<String, usize> = BTreeMap::new();
        for (sw, adr, quelle) in zeilen {
            if super::teile::norm(&sw) == gesucht && adr.is_some_and(|a| adressen.contains(&a)) {
                *je.entry(quelle).or_default() += 1;
            }
        }
        let mut quellen: Vec<(String, usize)> = je.into_iter().collect();
        quellen.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(Bereich { anzahl: quellen.iter().map(|(_, n)| n).sum(), quellen })
    }

    /// Datenabdeckung für die Steuergeräte eines gespeicherten Scans (ändert nichts).
    pub fn datenabdeckung(&self, scan: &ScanReport) -> Result<Datenabdeckung> {
        let motor = scan.motorkennbuchstabe();
        let mut geraete = Vec::new();
        for m in &scan.modules {
            let teil = crate::verbauliste::teilenummer(&m.ident);
            let adresse = adresse_von(m);
            let mut g = GeraetAbdeckung {
                titel: m.title(),
                protokoll: m.protocol.clone(),
                teil: teil.clone(),
                adressen: adresse.map(|a| a.diagnoseadressen(&[])).unwrap_or_default(),
                felder: Bereich::default(),
                kennungen: Bereich::default(),
                kanaele: Bereich::default(),
                codierung: Bereich::default(),
                stand: Stand::Unbekannt,
                nachgeschlagen: false,
                hinweise: Vec::new(),
                adresse_angenommen: false,
                adresse_abgeleitet: None,
                rohlabel: None,
                asam_katalog: Vec::new(),
                web_belege: Vec::new(),
            };
            if teil.is_empty() {
                g.hinweise.push(crate::tr!("Keine Teilenummer im Scan — Namen lassen sich keinem Gerät sicher zuordnen."));
                geraete.push(g);
                continue;
            }
            let adresse = match adresse {
                Some(a) => a,
                // gleiche Teilenummer mehrfach im Scan (z. B. Kombi und Wegfahrsperre in einem
                // Gerät): ohne Adresse nicht unterscheidbar
                None if scan.modules.iter().filter(|x| x.address.is_none() && super::teile::norm(&crate::verbauliste::teilenummer(&x.ident)) == super::teile::norm(&teil)).count() > 1 => {
                    g.stand = Stand::Mehrdeutig;
                    g.hinweise.push(crate::tr!("Keine Adresse im Scan (CAN {a}), und dieselbe Teilenummer antwortet im Scan mehrfach — welche Adresse zu welchem Teil gehört, ist offen.", a = &m.can));
                    geraete.push(g);
                    continue;
                }
                // ohne Adresse im Scan (UDS nur mit CAN-ID): nur eine eindeutig gespeicherte übernehmen
                None => match self.adresse_ableiten(&teil, &m.can)? {
                    (v, wie) if v.len() == 1 => {
                        g.hinweise.push(crate::tr!("Adresse {a} {b}", a = format!("{:02X}", v[0]), b = wie));
                        g.adresse_abgeleitet = Some(wie);
                        g.adressen = v.clone();
                        Geraeteadresse::Diagnose(v[0])
                    }
                    (v, wie) if v.len() > 1 => {
                        g.stand = Stand::Mehrdeutig;
                        g.adressen = v.clone();
                        g.hinweise.push(crate::tr!(
                            "Keine Adresse im Scan, gespeichert sind mehrere ({a}, {b}) — keine Namen ohne eindeutige Adresse.",
                            a = v.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(", "),
                            b = wie
                        ));
                        geraete.push(g);
                        continue;
                    }
                    _ => {
                        g.hinweise.push(crate::tr!("Keine Diagnoseadresse im Scan (nur CAN {a}) und keine gespeicherte — Namen gelten nur bei genau gleicher Teilenummer und Adresse.", a = &m.can));
                        geraete.push(g);
                        continue;
                    }
                },
            };
            if let Geraeteadresse::Tp20(k) = adresse {
                if !super::anzeigenamen::TP20_BELEGT.iter().any(|(t, _)| *t == k) {
                    g.adresse_angenommen = true;
                    g.hinweise.push(crate::tr!(
                        "TP-2.0-Kanal {a} ohne belegte Umsetzung: Diagnoseadresse {a} angenommen — Namen an anderer Adresse werden nicht verwendet.",
                        a = format!("{k:02X}")
                    ));
                }
            }
            let a: Anzeigenamen = self.anzeigenamen_mit(&teil, adresse, &[], motor.as_deref())?;
            g.nachgeschlagen = true;
            g.felder = Bereich::aus(a.felder.values());
            g.kanaele = Bereich::aus(a.kanaele.values());
            g.codierung = Bereich::aus(a.codierung.values());
            g.kennungen = self.kennungen_bereich(&teil, &g.adressen)?;
            let mut mehrdeutig = false;
            if g.adressen.len() > 1 {
                mehrdeutig = true;
                g.hinweise.push(crate::tr!(
                    "Mehrere mögliche Diagnoseadressen ({a}) — Namen nur, wo sie für alle gleich sind.",
                    a = g.adressen.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(", ")
                ));
            }
            // Textkatalog-Zuordnung (ASAM) je Referenz des Geräts — nur bei genau einer
            // bekannten Adresse (sonst ist schon die Namenszuordnung selbst unsicher,
            // siehe `mehrdeutig` oben).
            if g.adressen.len() == 1 {
                let adr = g.adressen[0];
                if let Some(w) = self.wissen_zur_teilenummer_an(&teil, Some(adr))? {
                    for d in &w.diagnose {
                        for z in &d.asam {
                            let erg = self.asam_katalog_zuordnung(&teil, adr, z)?;
                            if matches!(erg.ergebnis, AsamErgebnis::Mehrdeutig(_)) {
                                mehrdeutig = true;
                                g.hinweise.push(crate::tr!(
                                    "ASAM-Datensatz {a} im Textkatalog mehrdeutig — in der Datenbank-Ansicht (Teilenummer) bestätigen.",
                                    a = &z.rod
                                ));
                            }
                            // Review-Fund: bisher nur bei `Mehrdeutig` ein Hinweis — weder der
                            // positive Treffer (`Eindeutig`) noch eine ungültig gewordene
                            // Bestätigung (`Geaendert`/`Fehlt`) erschienen hier.
                            if let Some(t) = zusatztext(&erg) {
                                g.hinweise.push(t);
                            }
                            g.asam_katalog.push(erg);
                            // Web-Diagnosenachweise sind rein informativ (siehe
                            // `web_beleg.rs`) — anders als oben beim ASAM-Katalog
                            // setzt ein mehrdeutiger Treffer hier `mehrdeutig`
                            // nicht: er senkt nie den Datenstand und hat nie
                            // Vorrang vor bestätigten Namen.
                            let web_erg = self.web_zuordnung(&teil, adr, z)?;
                            if let Some(t) = web_zusatztext(&web_erg) {
                                g.hinweise.push(t);
                            }
                            g.web_belege.push(web_erg);
                        }
                    }
                }
            }
            g.rohlabel = a.rohlabel.clone();
            match &a.rohlabel {
                Some(r @ Rohstand::Offen(_)) => {
                    mehrdeutig = true;
                    g.hinweise.push(r.text());
                }
                Some(r) => g.hinweise.push(r.text()),
                None => {}
            }
            let w = a.widersprueche();
            if w > 0 {
                mehrdeutig = true;
                g.hinweise.push(crate::tr!("{a} Namen mit widersprüchlichen Quellen (bevorzugte Quelle in der Datenbank-Ansicht wählbar).", a = w));
            }
            g.hinweise.extend(a.hinweise.iter().map(|h| h.text()));
            let arten = [g.felder.anzahl + g.kennungen.anzahl, g.kanaele.anzahl, g.codierung.anzahl].iter().filter(|n| **n > 0).count();
            g.stand = if mehrdeutig && arten < 3 {
                Stand::Mehrdeutig
            } else {
                match arten {
                    0 => Stand::Keine,
                    3 => Stand::Vorhanden,
                    _ => Stand::Teilweise,
                }
            };
            geraete.push(g);
        }
        Ok(Datenabdeckung { scan_vom: scan.created.clone(), geraete })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::rohlabels::tests::katalog_db;

    fn modul(protokoll: &str, adresse: Option<u16>, name: &str, ident: &[&str]) -> ModuleReport {
        ModuleReport { protocol: protokoll.into(), address: adresse, name: name.into(), can: String::new(), ident: ident.iter().map(|s| s.to_string()).collect(), vin: None, dtcs: Some(Vec::new()) }
    }

    /// Diagnosedaten-Zuordnung (Task „Diagnosekataloge Steuergeräten zuordnen“):
    /// ein Gerät mit einer ASAM-Referenz, zu der zwei mehrdeutige
    /// Textkatalog-Einträge passen, erscheint in `GeraetAbdeckung.asam_katalog`
    /// und als Hinweis — konsistent mit dem Resolver direkt.
    #[test]
    fn datenabdeckung_zeigt_asam_katalog_zuordnung() {
        let db = Db::im_speicher().unwrap();
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let eintrag = |quelle: &str, sammlung: &str, kennung: &str, id: &str| {
            let source_id = db.quelle_anlegen(crate::db::QuellArt::Community, quelle, "1", "frei", "Test").unwrap();
            db.con
                .execute(
                    "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                     VALUES (?1, ?2, 'DEMO_Motor.rod', ?3, ?4, '', '')",
                    rusqlite::params![source_id, sammlung, kennung, id],
                )
                .unwrap();
        };
        // zwei Kandidaten, über Sammlung/Kennung nicht weiter einschränkbar → mehrdeutig
        eintrag("Installer-Stand", "Installation", "DEMO_Motor", "123456");
        eintrag("Lokale Prüfung", "Installation2", "DEMO_Motor", "999999");

        let scan = ScanReport { created: "2026-12-15 10:00".into(), modules: vec![modul("UDS", Some(0x01), "Motor", &["9Z9906021A  0001"])], ..Default::default() };
        let a = db.datenabdeckung(&scan).unwrap();
        let g = &a.geraete[0];
        assert_eq!(g.asam_katalog.len(), 1, "{:?}", g.asam_katalog);
        match &g.asam_katalog[0].ergebnis {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 2),
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        }
        // dieselbe Anfrage direkt über den Resolver liefert dasselbe Ergebnis (GUI/CLI-Parität)
        let z = crate::db::diagnosedaten::AsamZuordnung { name: "DEMO_Motor".into(), version: "30.0.0".into(), rod: "DEMO_Motor.rod".into() };
        assert_eq!(db.asam_katalog_zuordnung("9Z9906021A", 0x01, &z).unwrap(), g.asam_katalog[0]);
        assert!(g.hinweise.iter().any(|h| h.contains("mehrdeutig")), "{:?}", g.hinweise);
        assert_eq!(g.stand, Stand::Mehrdeutig, "{:?}", g);
    }

    /// Auftrag „Webnachweise in ECUWerkbank nutzen“, Punkt 1: ein Gerät mit
    /// einem eindeutigen Web-Diagnosenachweis erscheint in
    /// `GeraetAbdeckung.web_belege` und als Hinweis — aber ohne den Datenstand
    /// (`Stand`) zu verschlechtern, da Web-Belege rein informativ sind und nie
    /// Vorrang vor bestätigten Namen haben (siehe Modul-Doku `web_beleg.rs`).
    #[test]
    fn datenabdeckung_zeigt_web_beleg_zuordnung_ohne_stand_zu_senken() {
        let db = Db::im_speicher().unwrap();
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let source_id = db.quelle_anlegen(crate::db::QuellArt::Community, "Webquelle", "1", "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO web_beleg_eintrag (source_id, tabelle, zeile, kategorie, adresse, part_number, asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc, felder_json)
                 VALUES (?1, 'test.tsv', 1, 'Öffentliche Scans', '01', '9Z9906021A', 'DEMO_Motor', '30.0.0', 'DEMO_Motor.rod', 'Steuergerätezuordnung', '', '', '[]')",
                rusqlite::params![source_id],
            )
            .unwrap();

        let scan = ScanReport { created: "2026-12-26 10:00".into(), modules: vec![modul("UDS", Some(0x01), "Motor", &["9Z9906021A  0001"])], ..Default::default() };
        let a = db.datenabdeckung(&scan).unwrap();
        let g = &a.geraete[0];
        assert_eq!(g.web_belege.len(), 1, "{:?}", g.web_belege);
        match &g.web_belege[0].ergebnis {
            super::super::web_beleg::WebErgebnis::Eindeutig(v) => assert_eq!(v.rod, "DEMO_Motor.rod"),
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
        let z = crate::db::diagnosedaten::AsamZuordnung { name: "DEMO_Motor".into(), version: "30.0.0".into(), rod: "DEMO_Motor.rod".into() };
        assert_eq!(db.web_zuordnung("9Z9906021A", 0x01, &z).unwrap(), g.web_belege[0]);
        assert!(g.hinweise.iter().any(|h| h.contains("Diagnosenachweise")), "{:?}", g.hinweise);
        // Kein Name/Kanal/Codierung in diesem Paket bekannt — der Datenstand bleibt
        // „Keine“ (nicht „Mehrdeutig“ o. Ä.): ein Web-Beleg allein hebt ihn nie an.
        assert_eq!(g.stand, Stand::Keine, "{:?}", g);
    }

    /// Review-Fund (Finding 4): bei `Eindeutig` erscheint bisher NICHTS in
    /// `hinweise` — der Nutzer sieht den Treffer nur über den (umständlicheren)
    /// Weg der Teileansicht. `datenabdeckung` muss den Treffer auch hier nennen.
    #[test]
    fn datenabdeckung_nennt_eindeutigen_asam_treffer_als_hinweis() {
        let db = Db::im_speicher().unwrap();
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let source_id = db.quelle_anlegen(crate::db::QuellArt::Community, "Installer-Stand", "1", "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                 VALUES (?1, '30.0.0', 'DEMO_Motor.rod', 'DEMO_Motor', '123456', '', '')",
                rusqlite::params![source_id],
            )
            .unwrap();

        let scan = ScanReport { created: "2026-12-15 10:00".into(), modules: vec![modul("UDS", Some(0x01), "Motor", &["9Z9906021A  0001"])], ..Default::default() };
        let a = db.datenabdeckung(&scan).unwrap();
        let g = &a.geraete[0];
        assert_eq!(g.asam_katalog.len(), 1, "{:?}", g.asam_katalog);
        assert!(matches!(g.asam_katalog[0].ergebnis, AsamErgebnis::Eindeutig(_)), "{:?}", g.asam_katalog);
        assert!(g.hinweise.iter().any(|h| h.contains("Installer-Stand") && h.contains("123456")), "{:?}", g.hinweise);
    }

    /// Review-Fund (Finding 4): bei einer jetzt ungültigen Bestätigung
    /// (`Geaendert`, auch bei `Eindeutig`) erscheint bisher kein Warnhinweis in
    /// `hinweise`.
    #[test]
    fn datenabdeckung_nennt_warnhinweis_bei_geaenderter_bestaetigung() {
        let db = Db::im_speicher().unwrap();
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let source_id = db.quelle_anlegen(crate::db::QuellArt::Community, "Installer-Stand", "1", "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                 VALUES (?1, '30.0.0', 'DEMO_Motor.rod', 'DEMO_Motor', '123456', '', '')",
                rusqlite::params![source_id],
            )
            .unwrap();

        let z = crate::db::diagnosedaten::AsamZuordnung { name: "DEMO_Motor".into(), version: "30.0.0".into(), rod: "DEMO_Motor.rod".into() };
        let kandidat = match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => k,
            other => panic!("erwartet Eindeutig, war {other:?}"),
        };
        db.asam_katalog_bestaetigen("9Z9906021A", 0x01, "DEMO_Motor.rod", &kandidat).unwrap();
        // einzige Quelle liefert jetzt eine andere Datensatz-ID — Bestätigung ungültig,
        // Resolver bleibt trotzdem Eindeutig (nur dieser eine Kandidat existiert)
        db.con.execute("UPDATE asam_katalog_eintrag SET datensatz_id = '777777' WHERE source_id = ?1", rusqlite::params![source_id]).unwrap();

        let scan = ScanReport { created: "2026-12-15 10:00".into(), modules: vec![modul("UDS", Some(0x01), "Motor", &["9Z9906021A  0001"])], ..Default::default() };
        let a = db.datenabdeckung(&scan).unwrap();
        let g = &a.geraete[0];
        assert!(matches!(g.asam_katalog[0].ergebnis, AsamErgebnis::Eindeutig(_)), "{:?}", g.asam_katalog);
        assert_eq!(g.asam_katalog[0].bestaetigung, Some(crate::db::asam_katalog::AsamPruefstand::Geaendert));
        assert!(g.hinweise.iter().any(|h| h.contains("geändert")), "{:?}", g.hinweise);
    }

    #[test]
    fn abdeckung_je_steuergeraet() {
        let (db, dir) = katalog_db(&[
            ("Labels/9Z9-937-08x-09.clb", &["001,1,Roh Feld", "A005,0,Roh Kanal", "LC,00,1,Roh Bit"]),
            ("Labels/9Z9-959-433.clb", &["001,1,Feld A"]),
            ("Labels/DRV/9Z9-959-433.clb", &["001,1,Feld B"]),
        ]);
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\nanpassung = [{ kanal = 3, name = \"Leerlauf\" }]\ndids = [{ did = 0xF40C, name = \"Drehzahl\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let scan = ScanReport {
            created: "2026-12-10 12:00".into(),
            modules: vec![
                modul("UDS", Some(0x01), "Motor", &["9Z9906021A  0001"]),
                modul("UDS", Some(0x09), "Bordnetz", &["9Z9937085E  0010"]),
                modul("UDS", Some(0x46), "Komfort", &["9Z9959433  0010"]),
                modul("UDS", Some(0x17), "Kombi", &["9Z9920999  0010"]),
                modul("UDS", Some(0x44), "Lenkhilfe", &["Lenkung"]),
                modul("UDS", None, "ohne Adresse", &["9Z9907530AA"]),
                ModuleReport { can: "0x714/0x77e".into(), ..modul("UDS", None, "Kombi über CAN", &["9Z9906021A"]) },
                ModuleReport { can: "0x711/0x77b".into(), ..modul("UDS", None, "Doppelt 1", &["9Z9920860F"]) },
                ModuleReport { can: "0x714/0x77e".into(), ..modul("UDS", None, "Doppelt 2", &["9Z9920860F"]) },
            ],
            ..Default::default()
        };
        let a = db.datenabdeckung(&scan).unwrap();
        let g = |name: &str| a.geraete.iter().find(|g| g.titel.contains(name)).unwrap();
        // Paket: nur ein Kanal → teilweise, Quelle genannt
        assert_eq!((g("Motor").stand.clone(), g("Motor").kanaele.quellen.clone()), (Stand::Teilweise, vec![("Syn-Paket".to_string(), 1)]));
        assert_eq!(g("Motor").kennungen.quellen, vec![("Syn-Paket".to_string(), 1)], "UDS-Kennung mit Quelle");
        assert!(g("Motor").zeilen().iter().any(|z| z.contains("UDS-Kennungen") && z.contains("Syn-Paket 1")));
        // Rohlabel nach Dateiname (Adresse 09): alle drei Arten
        assert_eq!(g("Bordnetz").stand, Stand::Vorhanden, "{:?}", g("Bordnetz"));
        assert_eq!(g("Bordnetz").felder.quellen[0].0, "Synthetischer Katalog");
        assert!(g("Bordnetz").hinweise.iter().any(|h| h.contains("9Z9-937-08x-09.clb")));
        // zwei gleichnamige Dateien mit verschiedenem Inhalt: mehrdeutig, benannt
        assert_eq!(g("Komfort").stand, Stand::Mehrdeutig);
        assert!(g("Komfort").hinweise.iter().any(|h| h.contains("verschiedenem Inhalt")), "{:?}", g("Komfort"));
        assert_eq!(g("Kombi").stand, Stand::Keine);
        assert_eq!(g("Lenkhilfe").stand, Stand::Unbekannt);
        assert!(g("Lenkhilfe").hinweise[0].contains("Keine Teilenummer"));
        assert_eq!(g("ohne Adresse").stand, Stand::Unbekannt);
        assert!(g("ohne Adresse").hinweise[0].contains("keine gespeicherte"));
        // ohne Adresse im Scan: die eine gespeicherte Adresse zur Teilenummer, genannt
        assert_eq!((g("Kombi über CAN").adressen.clone(), g("Kombi über CAN").stand.clone()), (vec![0x01], Stand::Teilweise));
        assert!(g("Kombi über CAN").hinweise[0].contains("laut Datenbank zur Teilenummer"));
        assert_eq!((g("Doppelt 1").stand.clone(), g("Doppelt 2").stand.clone()), (Stand::Mehrdeutig, Stand::Mehrdeutig));
        assert!(g("Doppelt 1").hinweise[0].contains("mehrfach"));
        assert!(!g("Doppelt 1").zeilen().iter().any(|z| z.contains("Codierung")), "ohne Zuordnung keine Zählung");
        assert!(a.kurz().starts_with("9 "), "{}", a.kurz());
        assert!(a.zeilen().iter().any(|z| z.contains("Scan-Abdeckung")), "eigener Befund, getrennt");
        // TP 2.0: logische Adresse 0x20 = Diagnoseadresse 09 (Golf 6)
        let tp = ScanReport { modules: vec![modul("TP 2.0", Some(0x20), "Bordnetz", &["9Z9937085E  0010"])], ..Default::default() };
        let t = db.datenabdeckung(&tp).unwrap();
        assert_eq!((t.geraete[0].adressen.clone(), t.geraete[0].stand.clone()), (vec![0x09], Stand::Vorhanden));
        assert!(!t.geraete[0].hinweise.iter().any(|h| h.contains("angenommen")), "0x20 ist belegt");
        let tp = ScanReport { modules: vec![modul("TP 2.0", Some(0x09), "Lenkhilfe", &["9Z9423156C"])], ..Default::default() };
        assert!(db.datenabdeckung(&tp).unwrap().geraete[0].hinweise[0].contains("angenommen"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
