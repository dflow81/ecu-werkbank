//! Labelauftrag aus der Datenabdeckung: eine kleine, versionierte TOML-Datei,
//! die einem separaten Konverter sagt, für welche eindeutig identifizierten
//! Steuergeräte welche Namen noch fehlen. Der Konverter sucht die Namen in
//! einem Klartext-Katalog, den der Nutzer dort gewählt hat, und schreibt ein
//! gewöhnliches lokales Datenpaket, das wieder über die Importvorschau kommt.
//!
//! ```toml
//! format = "ecuwerkbank-label-auftrag"
//! schema_version = 1
//! hersteller = "Volkswagen"            # optional
//!
//! [[steuergeraet]]
//! teilenummer = "9Z9907530AA"          # normalisiert, mit Index
//! adresse = 25                         # Diagnoseadresse als Ganzzahl (0x19)
//! labeldatei = "Labels/DRV/9Z9-907-530-V2.clb"   # optional, relativer Katalogpfad
//! fehlend = ["messwertfelder", "codierung"]
//! ```
//!
//! Der Auftrag enthält nur Hersteller, Teilenummer, Adresse, einen relativen
//! Katalogpfad und die fehlenden Kategorien — keine Fahrgestellnummer, kein
//! Kennzeichen, keine Notizen, keine Scan-Rohdaten, keine absoluten Pfade.
//!
//! Exportiert werden nur Geräte mit eindeutiger Identität: Teilenummer (mit dem
//! gelesenen Index) und genau eine belegte Diagnoseadresse. Eine nur angenommene
//! TP-2.0-Adresse und mehrdeutige Identitäten werden mit Grund übersprungen. Ist
//! nur die Labeldatei offen, geht das Gerät ohne Dateinamen in den Auftrag.

use super::datenabdeckung::{Datenabdeckung, GeraetAbdeckung};
use super::rohlabels::{Rohtreffer, Weg};
use super::teile::norm;
use super::Db;
use crate::report::{ModuleReport, ScanReport};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Kennung des Formats (Feld `format`).
pub const FORMAT: &str = "ecuwerkbank-label-auftrag";
/// Version des Formats (Feld `schema_version`).
pub const SCHEMA_VERSION: u32 = 1;

/// Kategorie, die im Auftrag fehlen kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fehlend {
    Messwertfelder,
    Anpassung,
    Codierung,
}

impl Fehlend {
    pub const ALLE: [Fehlend; 3] = [Fehlend::Messwertfelder, Fehlend::Anpassung, Fehlend::Codierung];

    pub fn text(self) -> String {
        match self {
            Fehlend::Messwertfelder => crate::tr!("Messwertfelder"),
            Fehlend::Anpassung => crate::tr!("Anpassungskanäle"),
            Fehlend::Codierung => crate::tr!("Codierung"),
        }
    }

    /// Wert im Auftrag („messwertfelder“ …).
    pub fn wert(self) -> &'static str {
        match self {
            Fehlend::Messwertfelder => "messwertfelder",
            Fehlend::Anpassung => "anpassung",
            Fehlend::Codierung => "codierung",
        }
    }
}

/// Ein Steuergerät im Auftrag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuftragGeraet {
    /// normalisierte Teilenummer einschließlich Index
    pub teilenummer: String,
    /// Diagnoseadresse
    pub adresse: u16,
    /// relativer Katalogpfad der belegten Labeldatei
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labeldatei: Option<String>,
    pub fehlend: Vec<Fehlend>,
}

/// Der Auftrag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labelauftrag {
    pub format: String,
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hersteller: Option<String>,
    #[serde(default)]
    pub steuergeraet: Vec<AuftragGeraet>,
}

impl Labelauftrag {
    /// Als TOML-Text.
    pub fn text(&self) -> Result<String> {
        Ok(toml::to_string(self)?)
    }

    /// Auftrag lesen: zuerst Format und Version, dann der Inhalt (streng).
    pub fn lesen(text: &str) -> Result<Labelauftrag> {
        let t: toml::Table = toml::from_str(text).context(crate::tr!("kein gültiges TOML"))?;
        match t.get("format").and_then(|v| v.as_str()) {
            Some(FORMAT) => {}
            Some(f) => bail!(crate::tr!("Unbekanntes Format „{f}“ (erwartet „{e}“).", f = f, e = FORMAT)),
            None => bail!(crate::tr!("Kein Labelauftrag: das Feld „format“ fehlt.")),
        }
        match t.get("schema_version").and_then(|v| v.as_integer()) {
            Some(v) if v == i64::from(SCHEMA_VERSION) => {}
            Some(v) => bail!(crate::tr!("Labelauftrag mit Formatversion {v} — dieses Programm kennt nur Version {e}.", v = v, e = SCHEMA_VERSION)),
            None => bail!(crate::tr!("Kein Labelauftrag: das Feld „schema_version“ fehlt.")),
        }
        let a: Labelauftrag = toml::from_str(text).context(crate::tr!("Labelauftrag ungültig"))?;
        for g in &a.steuergeraet {
            if norm(&g.teilenummer) != g.teilenummer || g.teilenummer.len() < 9 {
                bail!(crate::tr!("Teilenummer „{t}“ ist nicht normalisiert (z. B. 9Z9907530AA).", t = &g.teilenummer));
            }
            if g.fehlend.is_empty() {
                bail!(crate::tr!("{t} an Adresse {a}: keine fehlende Kategorie angegeben.", t = &g.teilenummer, a = format!("{:02X}", g.adresse)));
            }
            if let Some(l) = &g.labeldatei {
                if katalogpfad(l).as_deref() != Some(l.as_str()) {
                    bail!(crate::tr!("Labeldatei „{l}“ ist kein relativer Katalogpfad.", l = l));
                }
            }
        }
        Ok(a)
    }
}

/// Relativer Katalogpfad: `/` als Trenner, kein absoluter Pfad, kein Laufwerk,
/// kein „..“. None, wenn der Pfad das nicht erfüllt.
pub fn katalogpfad(p: &str) -> Option<String> {
    let p = p.trim().replace('\\', "/");
    let p = p.trim_start_matches("./").to_string();
    let teile: Vec<&str> = p.split('/').collect();
    let laufwerk = p.as_bytes().get(1) == Some(&b':');
    if p.is_empty() || p.starts_with('/') || laufwerk || teile.iter().any(|t| t.is_empty() || *t == "." || *t == "..") {
        return None;
    }
    Some(p)
}

/// Stand einer Kategorie für ein Gerät.
#[derive(Debug, Clone, PartialEq)]
pub enum Bedarf {
    /// sinnvoll, aber keine Namen da — geht in den Auftrag
    Fehlt,
    /// Namen vorhanden (Anzahl)
    Vorhanden(usize),
    /// bei diesem Gerät nicht vorgesehen (Grund)
    NichtVorgesehen(String),
    /// ob sinnvoll, ist offen (Grund) — geht nicht in den Auftrag
    Unklar(String),
}

impl Bedarf {
    pub fn text(&self) -> String {
        match self {
            Bedarf::Fehlt => crate::tr!("fehlt"),
            Bedarf::Vorhanden(n) => crate::tr!("{n} vorhanden", n = n),
            Bedarf::NichtVorgesehen(g) => crate::tr!("nicht vorgesehen ({g})", g = g),
            Bedarf::Unklar(g) => crate::tr!("unklar ({g})", g = g),
        }
    }
}

/// Ein Steuergerät des Scans als möglicher Teil des Auftrags.
#[derive(Debug, Clone, PartialEq)]
pub struct Kandidat {
    /// „0x20  Bordnetz“
    pub titel: String,
    /// Teilenummer normalisiert (leer = keine)
    pub teil: String,
    /// Diagnoseadresse, wenn eindeutig
    pub adresse: Option<u16>,
    pub bedarf: Vec<(Fehlend, Bedarf)>,
    pub labeldatei: Option<String>,
    /// warum keine Labeldatei mitgeht oder woher sie kommt
    pub label_hinweis: Option<String>,
    /// warum das Gerät nicht in den Auftrag kann (None = kann)
    pub ausschluss: Option<String>,
}

impl Kandidat {
    pub fn fehlend(&self) -> Vec<Fehlend> {
        self.bedarf.iter().filter(|(_, b)| *b == Bedarf::Fehlt).map(|(f, _)| *f).collect()
    }

    /// Kann das Gerät in den Auftrag (eindeutig und es fehlt etwas)?
    pub fn passend(&self) -> bool {
        self.ausschluss.is_none() && !self.fehlend().is_empty()
    }

    pub fn zeilen(&self) -> Vec<String> {
        let wo = self.adresse.map(|a| format!("{a:02X}")).unwrap_or_else(|| "–".into());
        let teil = if self.teil.is_empty() { "–" } else { self.teil.as_str() };
        let stand = match (&self.ausschluss, self.passend()) {
            (Some(g), _) => crate::tr!("übersprungen: {g}", g = g),
            (None, true) => crate::tr!("passend"),
            (None, false) => crate::tr!("nichts fehlt"),
        };
        let mut z = vec![format!("{} — {} {} {} — {}", self.titel.trim(), crate::tr!("Teilenummer"), teil, crate::tr!("Adresse {a}", a = wo), stand)];
        if self.ausschluss.is_none() {
            for (f, b) in &self.bedarf {
                z.push(format!("    {}: {}", f.text(), b.text()));
            }
            match &self.labeldatei {
                Some(l) => z.push(format!("    {}: {l}", crate::tr!("Labeldatei"))),
                None => z.push(format!("    {}: –", crate::tr!("Labeldatei"))),
            }
            if let Some(h) = &self.label_hinweis {
                z.push(format!("    ⚠ {h}"));
            }
        }
        z
    }
}

/// Alle Geräte des Scans mit ihrem Stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Vorschlag {
    pub scan_vom: String,
    /// Hersteller aus den Fahrzeugdaten, wenn eindeutig
    pub hersteller: Option<String>,
    pub kandidaten: Vec<Kandidat>,
}

impl Vorschlag {
    /// Nummern der passenden Geräte.
    pub fn passende(&self) -> Vec<usize> {
        self.kandidaten.iter().enumerate().filter(|(_, k)| k.passend()).map(|(i, _)| i).collect()
    }

    /// Auftrag aus den gewählten Geräten (nicht passende werden übergangen).
    pub fn auftrag(&self, auswahl: &[usize]) -> Labelauftrag {
        let mut steuergeraet: Vec<AuftragGeraet> = Vec::new();
        for i in auswahl {
            let Some(k) = self.kandidaten.get(*i).filter(|k| k.passend()) else { continue };
            let Some(adresse) = k.adresse else { continue };
            if steuergeraet.iter().any(|g| g.teilenummer == k.teil && g.adresse == adresse) {
                continue;
            }
            steuergeraet.push(AuftragGeraet { teilenummer: k.teil.clone(), adresse, labeldatei: k.labeldatei.clone(), fehlend: k.fehlend() });
        }
        Labelauftrag { format: FORMAT.into(), schema_version: SCHEMA_VERSION, hersteller: self.hersteller.clone(), steuergeraet }
    }

    pub fn zeilen(&self) -> Vec<String> {
        let mut z = vec![crate::tr!(
            "Labelauftrag zum Scan vom {a}: {b} von {c} Steuergeräten passend",
            a = &self.scan_vom,
            b = self.passende().len(),
            c = self.kandidaten.len()
        )];
        z.push(match &self.hersteller {
            Some(h) => crate::tr!("Hersteller: {h}", h = h),
            None => crate::tr!("Hersteller: nicht eindeutig — der Konverter nimmt seine eigene Auswahl."),
        });
        for k in &self.kandidaten {
            z.extend(k.zeilen());
        }
        z
    }
}

/// Protokollart eines Geräts für die Frage, ob Messwertfelder (Block/Feld) vorgesehen sind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Art {
    /// Messwertblöcke (TP 2.0, KWP, K-Leitung)
    Bloecke,
    /// Kennungen (UDS)
    Kennungen,
}

fn art_aus(protokoll: &str) -> Option<Art> {
    let p = protokoll.to_ascii_uppercase();
    if p.contains("UDS") {
        Some(Art::Kennungen)
    } else if p.contains("TP") || p.contains("KWP") || p.contains("KW1281") || p.contains("K-L") {
        Some(Art::Bloecke)
    } else {
        None
    }
}

impl Db {
    /// Protokoll gespeicherter Steuergeräte mit genau dieser Teilenummer und Adresse, wenn einig.
    fn protokoll_gespeichert(&self, teil: &str, adresse: u16) -> Result<Option<Art>> {
        let mut st = self.con.prepare_cached("SELECT software_number, protocol FROM ecu WHERE diagnostic_address = ?1 AND protocol <> ''")?;
        let v: Vec<(String, String)> = st.query_map([adresse], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut arten: Vec<Option<Art>> = Vec::new();
        for a in v.iter().filter(|(t, _)| norm(t) == teil).map(|(_, p)| art_aus(p)) {
            if !arten.contains(&a) {
                arten.push(a);
            }
        }
        Ok(match arten.as_slice() {
            [Some(a)] => Some(*a),
            _ => None,
        })
    }

    /// Labeldatei, die für dieses Gerät belegt ist: die bestätigte oder per
    /// Diagnosebericht/Auto-Scan gewählte Katalogdatei, sonst ein eindeutiger
    /// Verweis aus Auto-Scan-Protokollen, Diagnoseberichten oder dem Scan selbst.
    /// (Pfad, Hinweis)
    fn belegte_labeldatei(&self, teil: &str, adresse: u16, m: &ModuleReport, motor: Option<&str>) -> Result<(Option<String>, Option<String>)> {
        let treffer = self.rohlabels(teil, &[adresse], motor)?;
        if let Rohtreffer::Eindeutig { pfad, weg: Weg::Diagnosebericht | Weg::Bestaetigt, .. } = &treffer {
            return Ok(match katalogpfad(pfad) {
                Some(p) => (Some(p), None),
                None => (None, Some(crate::tr!("Labeldatei „{p}“ ist kein relativer Katalogpfad — ohne Dateinamen.", p = pfad))),
            });
        }
        let mut verweise: Vec<String> = Vec::new();
        let aus_scan = m.ident.iter().filter_map(|i| i.strip_prefix(crate::report::LABELDATEI)).map(str::to_string);
        for l in self.protokoll_labeldateien(teil, &[adresse])?.into_iter().chain(self.belegte_labeldateien(teil, &[adresse])?).chain(aus_scan) {
            let l = l.trim().replace('\\', "/");
            if !l.is_empty() && !verweise.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                verweise.push(l);
            }
        }
        let offen = match &treffer {
            Rohtreffer::Offen(g) => Some(g.clone()),
            Rohtreffer::Eindeutig { pfad, .. } => Some(crate::tr!("{p} nur nach Dateiname gefunden, nicht belegt", p = pfad)),
            Rohtreffer::Keiner => None,
        };
        Ok(match verweise.as_slice() {
            [l] => match katalogpfad(l) {
                Some(p) => (Some(p), offen.map(|g| crate::tr!("Labeldatei laut Auto-Scan/Diagnosebericht; im Katalog offen: {g}", g = g))),
                None => (None, Some(crate::tr!("Labeldatei „{p}“ ist kein relativer Katalogpfad — ohne Dateinamen.", p = l))),
            },
            [] => (None, Some(offen.map(|g| crate::tr!("Labeldatei offen: {g} — ohne Dateinamen.", g = g)).unwrap_or_else(|| crate::tr!("Keine Labeldatei belegt — ohne Dateinamen.")))),
            v => (None, Some(crate::tr!("Mehrere Labeldateien belegt ({a}) — ohne Dateinamen.", a = v.join(", ")))),
        })
    }

    /// Kandidaten für einen Labelauftrag aus der Datenabdeckung `a` des Scans `scan`
    /// (ändert nichts).
    pub fn labelauftrag_vorschlag(&self, scan: &ScanReport, a: &Datenabdeckung) -> Result<Vorschlag> {
        let motor = scan.motorkennbuchstabe();
        let hersteller = match scan.vin.as_deref() {
            Some(v) => self.hersteller_zur_vin(v)?.map(|(_, n)| n),
            None => None,
        };
        let mut kandidaten = Vec::new();
        for (m, g) in scan.modules.iter().zip(&a.geraete) {
            kandidaten.push(self.kandidat(m, g, motor.as_deref())?);
        }
        Ok(Vorschlag { scan_vom: a.scan_vom.clone(), hersteller, kandidaten })
    }

    fn kandidat(&self, m: &ModuleReport, g: &GeraetAbdeckung, motor: Option<&str>) -> Result<Kandidat> {
        let teil = norm(&g.teil);
        let mut k = Kandidat { titel: g.titel.clone(), teil: teil.clone(), adresse: None, bedarf: Vec::new(), labeldatei: None, label_hinweis: None, ausschluss: None };
        if !g.eindeutig() {
            let grund = if teil.is_empty() {
                crate::tr!("keine Teilenummer im Scan")
            } else if teil.len() < 9 {
                crate::tr!("Teilenummer unvollständig")
            } else if g.adresse_angenommen {
                crate::tr!("Diagnoseadresse nur angenommen (TP-2.0-Kanal ohne belegte Umsetzung)")
            } else if g.adressen.len() > 1 || g.stand == super::datenabdeckung::Stand::Mehrdeutig {
                crate::tr!("Identität mehrdeutig ({h})", h = g.hinweise.first().cloned().unwrap_or_default())
            } else {
                crate::tr!("keine belegte Diagnoseadresse")
            };
            k.ausschluss = Some(grund);
            return Ok(k);
        }
        let adresse = g.adressen[0];
        k.adresse = Some(adresse);
        let art = art_aus(&g.protokoll).map(Ok).or_else(|| self.protokoll_gespeichert(&teil, adresse).transpose()).transpose()?;
        let bereich = |n: usize| if n > 0 { Bedarf::Vorhanden(n) } else { Bedarf::Fehlt };
        let felder = match (g.felder.anzahl, art) {
            (n, _) if n > 0 => Bedarf::Vorhanden(n),
            (_, Some(Art::Bloecke)) => Bedarf::Fehlt,
            (_, Some(Art::Kennungen)) => Bedarf::NichtVorgesehen(crate::tr!("UDS-Gerät, Messwerte über Kennungen")),
            (_, None) => Bedarf::Unklar(crate::tr!("Protokoll unbekannt — Messwertblöcke oder Kennungen?")),
        };
        k.bedarf = vec![(Fehlend::Messwertfelder, felder), (Fehlend::Anpassung, bereich(g.kanaele.anzahl)), (Fehlend::Codierung, bereich(g.codierung.anzahl))];
        if !k.fehlend().is_empty() {
            let (l, h) = self.belegte_labeldatei(&teil, adresse, m, motor)?;
            k.labeldatei = l;
            k.label_hinweis = h;
        }
        Ok(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::rohlabels::tests::katalog_db;

    fn modul(protokoll: &str, adresse: Option<u16>, name: &str, ident: &[&str]) -> ModuleReport {
        ModuleReport { protocol: protokoll.into(), address: adresse, name: name.into(), can: String::new(), ident: ident.iter().map(|s| s.to_string()).collect(), vin: None, dtcs: Some(Vec::new()) }
    }

    /// Synthetischer Scan: fehlende Kategorien, gleiche Teilenummer an zwei Adressen,
    /// ein nicht eindeutig identifiziertes Gerät, ein nur angenommener TP-2.0-Kanal,
    /// Labeldatei aus dem Scan, mehrdeutiger Katalogdateiname.
    #[test]
    fn auftrag_aus_der_abdeckung() {
        let (db, dir) = katalog_db(&[
            ("Labels/9Z9-959-433.clb", &["001,1,Feld A"]),
            ("Labels/DRV/9Z9-959-433.clb", &["001,1,Feld B"]),
        ]);
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\nwmi = [\"WVW\"]\n[[hersteller.steuergeraet]]\nadresse = 0x19\nname = \"Gateway\"\nteilenummer = \"9Z9907530AA\"\nprotokoll = \"TP20\"\nanpassung = [{ kanal = 3, name = \"Kanal Syn\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&paket, crate::db::QuellArt::User).unwrap();
        let scan = ScanReport {
            created: "2026-12-11 10:00".into(),
            vin: Some("WVWZZZ1KZ9W000042".into()),
            kennzeichen: "PRIV-AT 1".into(),
            note: "private Notiz".into(),
            modules: vec![
                // Gateway, Import aus Auto-Scan: Protokoll aus der Datenbank, Labeldatei aus dem Scan
                modul("Import", Some(0x19), "Gateway", &["9Z9907530AA", "Labeldatei DRV\\9Z9-907-530-V2.clb"]),
                // gleiche Teilenummer an zwei Adressen (UDS): zwei Einträge
                modul("UDS", Some(0x46), "Komfort", &["9Z9959433  0010"]),
                modul("UDS", Some(0x47), "Komfort 2", &["9Z9959433  0010"]),
                // ohne Teilenummer
                modul("UDS", Some(0x44), "Lenkhilfe", &["Lenkung"]),
                // TP-2.0-Kanal ohne belegte Umsetzung
                modul("TP 2.0", Some(0x02), "Getriebe", &["9Z9300036A"]),
                // ohne Adresse, Teilenummer doppelt
                ModuleReport { can: "0x711/0x77b".into(), ..modul("UDS", None, "Doppelt 1", &["9Z9920860F"]) },
                ModuleReport { can: "0x714/0x77e".into(), ..modul("UDS", None, "Doppelt 2", &["9Z9920860F"]) },
            ],
            ..Default::default()
        };
        let a = db.datenabdeckung(&scan).unwrap();
        let v = db.labelauftrag_vorschlag(&scan, &a).unwrap();
        assert_eq!(v.hersteller.as_deref(), Some("Volkswagen"));
        let k = |t: &str| v.kandidaten.iter().find(|k| k.titel.contains(t)).unwrap();
        // Gateway: Kanäle vorhanden, Felder (TP 2.0 laut Datenbank) und Codierung fehlen
        assert_eq!(k("Gateway").fehlend(), [Fehlend::Messwertfelder, Fehlend::Codierung], "{:?}", k("Gateway"));
        assert_eq!(k("Gateway").labeldatei.as_deref(), Some("DRV/9Z9-907-530-V2.clb"));
        // UDS: Messwertfelder nicht vorgesehen; Labeldatei im Katalog mehrdeutig → ohne Dateinamen
        assert_eq!(k("Komfort 2").fehlend(), [Fehlend::Anpassung, Fehlend::Codierung]);
        assert!(matches!(k("Komfort 2").bedarf[0].1, Bedarf::NichtVorgesehen(_)));
        assert_eq!(k("Komfort 2").labeldatei, None);
        assert!(k("Komfort 2").passend());
        assert!(k("Lenkhilfe").ausschluss.as_deref().unwrap().contains("keine Teilenummer"));
        assert!(k("Getriebe").ausschluss.as_deref().unwrap().contains("angenommen"));
        assert!(k("Doppelt 1").ausschluss.as_deref().unwrap().contains("mehrdeutig"), "{:?}", k("Doppelt 1"));
        assert_eq!(v.passende().len(), 3);
        let auftrag = v.auftrag(&(0..v.kandidaten.len()).collect::<Vec<_>>());
        let text = auftrag.text().unwrap();
        assert_eq!(
            text,
            "format = \"ecuwerkbank-label-auftrag\"\nschema_version = 1\nhersteller = \"Volkswagen\"\n\n\
             [[steuergeraet]]\nteilenummer = \"9Z9907530AA\"\nadresse = 25\nlabeldatei = \"DRV/9Z9-907-530-V2.clb\"\nfehlend = [\"messwertfelder\", \"codierung\"]\n\n\
             [[steuergeraet]]\nteilenummer = \"9Z9959433\"\nadresse = 70\nfehlend = [\"anpassung\", \"codierung\"]\n\n\
             [[steuergeraet]]\nteilenummer = \"9Z9959433\"\nadresse = 71\nfehlend = [\"anpassung\", \"codierung\"]\n"
        );
        // keine privaten Fahrzeugdaten
        for privat in ["WVWZZZ", "PRIV-AT", "private Notiz", "Gateway", "Komfort", "2026-12-11", "/tmp", &dir.display().to_string()] {
            assert!(!text.contains(privat), "{privat} im Auftrag");
        }
        // lesen: gleich; einzelne Auswahl
        assert_eq!(Labelauftrag::lesen(&text).unwrap(), auftrag);
        assert_eq!(v.auftrag(&[1]).steuergeraet.len(), 1);
        assert!(v.auftrag(&[3]).steuergeraet.is_empty(), "nicht passend wird übergangen");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn auftrag_lesen_streng() {
        let gut = "format = \"ecuwerkbank-label-auftrag\"\nschema_version = 1\n[[steuergeraet]]\nteilenummer = \"9Z9907530AA\"\nadresse = 9\nfehlend = [\"messwertfelder\"]\n";
        let a = Labelauftrag::lesen(gut).unwrap();
        assert_eq!((a.hersteller.clone(), a.steuergeraet[0].adresse), (None, 9));
        let e = Labelauftrag::lesen(&gut.replace("schema_version = 1", "schema_version = 2")).unwrap_err();
        assert!(format!("{e:#}").contains("Formatversion 2"), "{e:#}");
        assert!(Labelauftrag::lesen(&gut.replace("ecuwerkbank-label-auftrag", "anderes")).is_err());
        assert!(Labelauftrag::lesen(&gut.replace("\"messwertfelder\"", "\"kennungen\"")).is_err());
        assert!(Labelauftrag::lesen(&gut.replace("9Z9907530AA", "9Z9 907 530 AA")).is_err());
        assert!(Labelauftrag::lesen(&gut.replace("adresse = 9", "adresse = \"09\"")).is_err(), "Adresse ist eine Ganzzahl");
        assert!(Labelauftrag::lesen(&gut.replace("fehlend", "labeldatei = \"/home/x/a.clb\"\nfehlend")).is_err());
        assert!(Labelauftrag::lesen(&gut.replace("fehlend", "vin = \"WVW\"\nfehlend")).is_err(), "unbekannte Felder");
        assert_eq!(katalogpfad("Labels\\DRV\\x.clb").as_deref(), Some("Labels/DRV/x.clb"));
        for schlecht in ["/abs/x.clb", "C:/x.clb", "../x.clb", "a//b.clb", ""] {
            assert_eq!(katalogpfad(schlecht), None, "{schlecht}");
        }
    }
}
