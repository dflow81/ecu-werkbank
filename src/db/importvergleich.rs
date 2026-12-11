//! Importvergleich je Steuergerät: Was ändert ein Datenpaket an den Namen der
//! Messwertfelder, Anpassungskanäle und Codierbytes — im Paket selbst und in dem,
//! was danach tatsächlich angezeigt wird?
//!
//! **Paketänderung**: der geprüfte Inhalt der Datei ([`super::import::Geprueft`])
//! gegen den Inhalt der Quelle, die der Import wirklich ersetzen würde (gleiche Art,
//! gleicher Name, passende Importart, siehe [`super::import::abgleichen`]). Ohne
//! ersetzte Quelle ist alles neu.
//!
//! **Sichtbare Änderung**: die Anzeigenamen ([`Db::anzeigenamen_mit`]) vor und nach
//! dem Import, berechnet in einer Kopie der eigenen Datenbank im Speicher. So gelten
//! dieselben Regeln wie in der Diagnose (eigene Labels zuerst, bevorzugte Quelle,
//! neueste Quelle, Rohlabels nur für Lücken), und ein Name, der aus der ersetzten
//! Quelle wegfällt, kann aus einer anderen Quelle sichtbar bleiben. Eigene Texte
//! eines Fahrzeugs (Messwert-/Codier-Texte) gehen in der Anzeige weiter vor; sie
//! hängen am Fahrzeug, nicht an der Teilenummer, und stehen darum nicht hier.
//!
//! **Gruppierung** nach Hersteller, normalisierter Teilenummer einschließlich Index
//! ([`norm`]) und Diagnoseadresse. Gleiche Teilenummern an verschiedenen Adressen
//! bleiben getrennt; Geräte ohne Teilenummer oder ohne Adresse (unvollständige
//! Identität) bleiben eigene Gruppen und werden mit nichts zusammengelegt.

use super::anzeigenamen::{Anzeigenamen, Geraeteadresse};
use super::inhalt::Inhalt;
use super::paket::PaketSteuergeraet;
use super::teile::{ist_platzhalter, norm};
use super::Db;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

/// Art eines Namens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kategorie {
    /// Messwertblock und Feld
    Messwertfeld,
    /// Anpassungskanal
    Anpassung,
    /// Codierbyte, optional mit Bit
    Codierung,
}

impl Kategorie {
    pub const ALLE: [Kategorie; 3] = [Kategorie::Messwertfeld, Kategorie::Anpassung, Kategorie::Codierung];

    pub fn text(self) -> String {
        match self {
            Kategorie::Messwertfeld => crate::tr!("Messwertblock/Feld"),
            Kategorie::Anpassung => crate::tr!("Anpassungskanal"),
            Kategorie::Codierung => crate::tr!("Codierbyte/Bit"),
        }
    }
}

/// Schlüssel eines Namens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Schluessel {
    /// (Block, Feld)
    Feld(u16, u8),
    Kanal(u16),
    /// (Byte, Bit) — Bit None = ganzes Byte
    Codier(u16, Option<u8>),
}

impl Schluessel {
    pub fn kategorie(self) -> Kategorie {
        match self {
            Schluessel::Feld(..) => Kategorie::Messwertfeld,
            Schluessel::Kanal(_) => Kategorie::Anpassung,
            Schluessel::Codier(..) => Kategorie::Codierung,
        }
    }

    /// „Block 003.2“, „Kanal 005“, „Byte 4 Bit 3“
    pub fn text(self) -> String {
        match self {
            Schluessel::Feld(b, f) => crate::tr!("Block {b}.{f}", b = format!("{b:03}"), f = f),
            Schluessel::Kanal(k) => crate::tr!("Kanal {k}", k = format!("{k:03}")),
            Schluessel::Codier(b, None) => crate::tr!("Byte {b}", b = b),
            Schluessel::Codier(b, Some(x)) => crate::tr!("Byte {b} Bit {x}", b = b, x = x),
        }
    }
}

/// Identität eines Steuergeräts im Vergleich.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identitaet {
    pub hersteller: String,
    /// Teilenummer normalisiert (leer = keine)
    pub teil: String,
    pub adresse: Option<u16>,
    /// nur ohne Teilenummer: Name des Steuergeräts (sonst leer) — damit Geräte ohne
    /// Teilenummer nicht zusammenfallen
    pub name: String,
}

impl Identitaet {
    fn aus(hersteller: &str, s: &PaketSteuergeraet) -> Self {
        let teil = norm(&s.teilenummer);
        let name = if teil.is_empty() { s.name.trim().to_string() } else { String::new() };
        Identitaet { hersteller: hersteller.trim().to_string(), teil, adresse: s.adresse, name }
    }

    /// Teilenummer (mindestens 9 Zeichen) und Diagnoseadresse vorhanden?
    pub fn vollstaendig(&self) -> bool {
        self.teil.len() >= 9 && self.adresse.is_some()
    }

    /// „Volkswagen › 9Z9907530AA › Adresse 19“
    pub fn text(&self) -> String {
        let teil = if self.teil.is_empty() { crate::tr!("ohne Teilenummer") } else { self.teil.clone() };
        let adr = self.adresse.map(|a| crate::tr!("Adresse {a}", a = format!("{a:02X}"))).unwrap_or_else(|| crate::tr!("ohne Adresse"));
        let h = if self.hersteller.is_empty() { "–" } else { self.hersteller.as_str() };
        format!("{h} › {teil} › {adr}")
    }
}

/// Neu, geändert oder wegfallend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Aenderung {
    Neu,
    Geaendert,
    Wegfall,
}

impl Aenderung {
    pub fn text(self) -> String {
        match self {
            Aenderung::Neu => crate::tr!("neu"),
            Aenderung::Geaendert => crate::tr!("geändert"),
            Aenderung::Wegfall => crate::tr!("fällt weg"),
        }
    }

    fn aus<T: PartialEq>(vorher: &Option<T>, nachher: &Option<T>) -> Option<Aenderung> {
        match (vorher, nachher) {
            (None, Some(_)) => Some(Aenderung::Neu),
            (Some(_), None) => Some(Aenderung::Wegfall),
            (Some(a), Some(b)) if a != b => Some(Aenderung::Geaendert),
            _ => None,
        }
    }
}

/// Sichtbarer Name: (Name, Quelle).
pub type Sicht = (String, String);

/// Eine Änderung im Datenpaket.
#[derive(Debug, Clone, PartialEq)]
pub struct Paketzeile {
    pub schluessel: Schluessel,
    pub art: Aenderung,
    /// Name in der ersetzten Quelle
    pub vorher: Option<String>,
    /// Name in der Datei
    pub nachher: Option<String>,
    /// was danach an der Adresse des Geräts sichtbar ist (None = nicht berechnet,
    /// Some(None) = kein Name)
    pub sichtbar: Option<Option<Sicht>>,
}

/// Eine Änderung des sichtbaren Namens.
#[derive(Debug, Clone, PartialEq)]
pub struct Sichtzeile {
    pub schluessel: Schluessel,
    pub art: Aenderung,
    pub vorher: Option<Sicht>,
    pub nachher: Option<Sicht>,
}

/// Sichtbare Änderungen an einer Diagnoseadresse.
#[derive(Debug, Clone, PartialEq)]
pub struct Sichtbar {
    pub adresse: u16,
    pub zeilen: Vec<Sichtzeile>,
    /// Rohlabel-Stand vorher/nachher, falls er sich ändert
    pub rohlabel: Option<(Option<String>, Option<String>)>,
}

/// Vergleich für ein Steuergerät.
#[derive(Debug, Clone, PartialEq)]
pub struct GeraetVergleich {
    pub identitaet: Identitaet,
    /// Name des Steuergeräts (aus der Datei, sonst aus der ersetzten Quelle)
    pub name: String,
    /// Quelle, aus der die Paketänderung kommt (Name der Datei-Quelle)
    pub quelle: String,
    /// ersetzte Quelle, falls das Gerät dort schon stand
    pub ersetzt: Option<String>,
    pub paket: Vec<Paketzeile>,
    /// sichtbare Änderungen je Diagnoseadresse (leer: keine oder nicht berechnet)
    pub sichtbar: Vec<Sichtbar>,
    pub hinweise: Vec<String>,
}

impl GeraetVergleich {
    /// [neu, geändert, wegfallend] im Paket für eine Kategorie.
    pub fn zaehlung(&self, k: Kategorie) -> [usize; 3] {
        zaehlen(self.paket.iter().filter(|z| z.schluessel.kategorie() == k).map(|z| z.art))
    }

    /// [neu, geändert, wegfallend] sichtbar für eine Kategorie (alle Adressen).
    pub fn sicht_zaehlung(&self, k: Kategorie) -> [usize; 3] {
        zaehlen(self.sichtbar.iter().flat_map(|s| &s.zeilen).filter(|z| z.schluessel.kategorie() == k).map(|z| z.art))
    }

    /// Kopfzeile: „Volkswagen › 9Z9907530AA › Adresse 19 — Gateway“
    pub fn kopf(&self) -> String {
        if self.name.is_empty() {
            self.identitaet.text()
        } else {
            format!("{} — {}", self.identitaet.text(), self.name)
        }
    }

    /// Zählzeilen je Kategorie (nur Kategorien mit Änderungen).
    pub fn zaehlzeilen(&self) -> Vec<String> {
        let mut z = Vec::new();
        for k in Kategorie::ALLE {
            let [n, g, w] = self.zaehlung(k);
            let [sn, sg, sw] = self.sicht_zaehlung(k);
            if n + g + w + sn + sg + sw == 0 {
                continue;
            }
            z.push(crate::tr!(
                "{k}: Paket {n} neu, {g} geändert, {w} fallen weg — sichtbar {sn} neu, {sg} geändert, {sw} fallen weg",
                k = k.text(),
                n = n,
                g = g,
                w = w,
                sn = sn,
                sg = sg,
                sw = sw
            ));
        }
        z
    }

    /// Alle Zeilen für das Terminal.
    pub fn zeilen(&self) -> Vec<String> {
        let mut z = vec![self.kopf()];
        z.extend(self.zaehlzeilen().into_iter().map(|t| format!("  {t}")));
        z.extend(self.hinweise.iter().map(|h| format!("  ⚠ {h}")));
        for p in &self.paket {
            z.push(format!("    {}", paketzeile_text(p, &self.quelle)));
        }
        for s in &self.sichtbar {
            for x in &s.zeilen {
                z.push(format!("    {}", sichtzeile_text(x, s.adresse)));
            }
            if let Some((v, n)) = &s.rohlabel {
                z.push(format!("    {}", rohlabel_text(v.as_deref(), n.as_deref())));
            }
        }
        z
    }
}

fn zaehlen(arten: impl Iterator<Item = Aenderung>) -> [usize; 3] {
    let mut z = [0; 3];
    for a in arten {
        z[a as usize] += 1;
    }
    z
}

fn name_oder_strich(n: Option<&str>) -> String {
    n.map(|n| format!("„{n}“")).unwrap_or_else(|| "–".into())
}

fn sicht_text(s: Option<&Sicht>) -> String {
    match s {
        Some((n, q)) => crate::tr!("„{n}“ aus {q}", n = n, q = q),
        None => crate::tr!("kein Name"),
    }
}

/// „Kanal 005 geändert: „alt“ → „neu“ (Quelle X) · danach sichtbar: „…“ aus …“
pub fn paketzeile_text(p: &Paketzeile, quelle: &str) -> String {
    let mut t = crate::tr!(
        "Paket {s} {a}: {v} → {n} ({q})",
        s = p.schluessel.text(),
        a = p.art.text(),
        v = name_oder_strich(p.vorher.as_deref()),
        n = name_oder_strich(p.nachher.as_deref()),
        q = quelle
    );
    if let Some(s) = &p.sichtbar {
        t.push_str(&crate::tr!(" · danach sichtbar: {s}", s = sicht_text(s.as_ref())));
    }
    t
}

/// „Sichtbar an 19, Kanal 005 geändert: „alt“ aus A → „neu“ aus B“
pub fn sichtzeile_text(x: &Sichtzeile, adresse: u16) -> String {
    crate::tr!(
        "Sichtbar an {a}, {s} {art}: {v} → {n}",
        a = format!("{adresse:02X}"),
        s = x.schluessel.text(),
        art = x.art.text(),
        v = sicht_text(x.vorher.as_ref()),
        n = sicht_text(x.nachher.as_ref())
    )
}

pub fn rohlabel_text(vorher: Option<&str>, nachher: Option<&str>) -> String {
    crate::tr!("Rohlabels vorher: {v} · danach: {n}", v = vorher.unwrap_or("–"), n = nachher.unwrap_or("–"))
}

/// Ergebnis für eine Datei.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Vergleich {
    /// Steuergeräte mit Änderungen (im Paket oder sichtbar)
    pub geraete: Vec<GeraetVergleich>,
    /// Steuergeräte ohne jede Änderung
    pub unveraendert: usize,
    pub hinweise: Vec<String>,
}

impl Vergleich {
    pub fn kurz(&self) -> String {
        crate::tr!("Vergleich je Steuergerät: {a} mit Änderungen, {b} unverändert", a = self.geraete.len(), b = self.unveraendert)
    }

    pub fn zeilen(&self) -> Vec<String> {
        let mut z = vec![self.kurz()];
        z.extend(self.hinweise.iter().map(|h| format!("⚠ {h}")));
        for g in &self.geraete {
            z.extend(g.zeilen());
        }
        z
    }
}

/// Namen eines Steuergeräts je Schlüssel — dieselbe Auswahl wie die Belege der
/// Anzeigenamen: Platzhalter und leere Namen zählen nicht; ein Sollbereich
/// beschriftet ein Feld nur ohne eigenen Feldnamen; innerhalb einer Quelle gilt
/// der spätere Eintrag.
pub fn namen_aus_sg(s: &PaketSteuergeraet) -> BTreeMap<Schluessel, String> {
    let mut m = BTreeMap::new();
    for a in &s.anpassung {
        if !ist_platzhalter(&a.name) {
            m.insert(Schluessel::Kanal(a.kanal), a.name.trim().to_string());
        }
    }
    for c in &s.codierung {
        if !c.name.trim().is_empty() {
            m.insert(Schluessel::Codier(c.byte, c.bit), c.name.trim().to_string());
        }
    }
    for f in &s.diagnosereferenz.messwertfelder {
        if !f.name.trim().is_empty() {
            m.insert(Schluessel::Feld(f.block, f.feld), f.name.trim().to_string());
        }
    }
    let mut soll = BTreeMap::new();
    for f in &s.diagnosereferenz.sollbereiche {
        if !f.name.trim().is_empty() {
            soll.insert(Schluessel::Feld(f.block, f.feld), f.name.trim().to_string());
        }
    }
    for (k, n) in soll {
        m.entry(k).or_insert(n);
    }
    m
}

/// Namen aus den Anzeigenamen.
fn sicht_aus(a: &Anzeigenamen) -> BTreeMap<Schluessel, Sicht> {
    let mut m = BTreeMap::new();
    for (k, e) in &a.kanaele {
        m.insert(Schluessel::Kanal(*k), (e.name.clone(), e.quelle.clone()));
    }
    for ((b, x), e) in &a.codierung {
        m.insert(Schluessel::Codier(*b, *x), (e.name.clone(), e.quelle.clone()));
    }
    for ((b, f), e) in &a.felder {
        m.insert(Schluessel::Feld(*b, *f), (e.name.clone(), e.quelle.clone()));
    }
    m
}

/// Gerätegruppen einer Seite: Identität → (Name, Namen, Anzahl Geräte).
type Seite = BTreeMap<Identitaet, (String, BTreeMap<Schluessel, String>, usize)>;

fn seite(i: Option<&Inhalt>) -> Seite {
    let mut m: Seite = BTreeMap::new();
    for (_, h, s) in i.map(|i| i.steuergeraete.as_slice()).unwrap_or_default() {
        let e = m.entry(Identitaet::aus(h, s)).or_insert_with(|| (s.name.trim().to_string(), BTreeMap::new(), 0));
        e.1.extend(namen_aus_sg(s));
        e.2 += 1;
    }
    m
}

/// Anzeigenamen eines Ziels (Teilenummer, Adresse): sichtbare Namen und Rohlabel-Stand.
pub type Ansicht = (BTreeMap<Schluessel, Sicht>, Option<String>);

/// Anzeigenamen für ein Ziel — derselbe Weg wie in der Diagnose (ohne Motorkennung
/// und ohne Verbauliste eines bestimmten Autos).
pub fn ansicht(db: &Db, teil: &str, adresse: u16) -> Result<Ansicht> {
    let a = db.anzeigenamen_mit(teil, Geraeteadresse::Diagnose(adresse), &[], None)?;
    Ok((sicht_aus(&a), a.rohlabel.as_ref().map(|r| r.text())))
}

/// Ziele (Teilenummer, Diagnoseadresse), deren Anzeige ein Vergleich berechnen muss:
/// vollständige Identitäten direkt; eine Teilenummer ohne Adresse gilt für jede
/// Adresse, an der sie in `db` steht.
pub fn ziele(db: &Db, ids: &BTreeSet<Identitaet>) -> Result<BTreeSet<(String, u16)>> {
    let mut z: BTreeSet<(String, u16)> = ids.iter().filter(|i| i.vollstaendig()).map(|i| (i.teil.clone(), i.adresse.unwrap_or_default())).collect();
    let offen: BTreeSet<&str> = ids.iter().filter(|i| i.adresse.is_none() && i.teil.len() >= 9).map(|i| i.teil.as_str()).collect();
    if !offen.is_empty() {
        for (teil, a) in db.teile_mit_adresse()? {
            let t = norm(&teil);
            if offen.contains(t.as_str()) {
                z.insert((t, a));
            }
        }
    }
    Ok(z)
}

impl Db {
    /// (Teilenummer wie gespeichert, Diagnoseadresse) aller Steuergeräte mit beidem.
    fn teile_mit_adresse(&self) -> Result<Vec<(String, u16)>> {
        let mut st = self.con.prepare_cached("SELECT DISTINCT software_number, diagnostic_address FROM ecu WHERE software_number <> '' AND diagnostic_address IS NOT NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}

/// Identitäten beider Seiten.
pub fn identitaeten(alt: Option<&Inhalt>, neu: &Inhalt) -> BTreeSet<Identitaet> {
    seite(alt).into_keys().chain(seite(Some(neu)).into_keys()).collect()
}

/// Paket- und Sichtvergleich zusammenstellen. `vorher`/`nachher`: Anzeigen je Ziel
/// vor und nach dem Import (None = nicht berechnet, z. B. ohne Kopie der Datenbank).
pub fn vergleichen(alt: Option<&Inhalt>, neu: &Inhalt, vorher: Option<&BTreeMap<(String, u16), Ansicht>>, nachher: Option<&BTreeMap<(String, u16), Ansicht>>) -> Vergleich {
    let (a, n) = (seite(alt), seite(Some(neu)));
    let ids: BTreeSet<&Identitaet> = a.keys().chain(n.keys()).collect();
    let quelle = neu.quelle.name.clone();
    let ersetzt = alt.map(|i| i.quelle.name.clone());
    // welche Ziele schon zu einer vollständigen Identität gehören (dort angezeigt)
    let vollstaendige: BTreeSet<(String, u16)> = ids.iter().filter(|i| i.vollstaendig()).map(|i| (i.teil.clone(), i.adresse.unwrap_or_default())).collect();
    let mut v = Vergleich::default();
    let mut gezeigt: BTreeSet<(String, u16)> = BTreeSet::new();
    for id in ids {
        let leer = BTreeMap::new();
        let (an, am) = a.get(id).map(|(n, m, _)| (n.as_str(), m)).unwrap_or(("", &leer));
        let (nn, nm) = n.get(id).map(|(n, m, _)| (n.as_str(), m)).unwrap_or(("", &leer));
        let mut g = GeraetVergleich {
            identitaet: id.clone(),
            name: if nn.is_empty() { an.to_string() } else { nn.to_string() },
            quelle: quelle.clone(),
            ersetzt: a.contains_key(id).then(|| ersetzt.clone().unwrap_or_default()),
            paket: Vec::new(),
            sichtbar: Vec::new(),
            hinweise: Vec::new(),
        };
        if a.get(id).is_some_and(|x| x.2 > 1) || n.get(id).is_some_and(|x| x.2 > 1) {
            g.hinweise.push(crate::tr!("Diese Identität kommt in einer Quelle mehrfach vor — ihre Namen sind zusammengefasst (spätere Einträge gelten)."));
        }
        // Ziele dieses Geräts: die eigene Adresse, ohne Adresse alle gespeicherten
        let ziele: Vec<(String, u16)> = match (id.vollstaendig(), id.adresse, id.teil.len() >= 9) {
            (true, Some(x), _) => vec![(id.teil.clone(), x)],
            (false, None, true) => {
                let mut z: BTreeSet<(String, u16)> = BTreeSet::new();
                for m in [vorher, nachher].into_iter().flatten() {
                    z.extend(m.keys().filter(|(t, _)| *t == id.teil).cloned());
                }
                if z.is_empty() {
                    g.hinweise.push(crate::tr!("Ohne Diagnoseadresse: gilt für jede Adresse dieser Teilenummer — gespeichert ist sie an keiner, darum keine sichtbare Wirkung berechenbar."));
                } else {
                    g.hinweise.push(crate::tr!("Ohne Diagnoseadresse: gilt für jede Adresse dieser Teilenummer; Wirkung an {a}.", a = z.iter().map(|(_, a)| format!("{a:02X}")).collect::<Vec<_>>().join(", ")));
                }
                z.into_iter().collect()
            }
            _ => {
                g.hinweise.push(crate::tr!("Identität unvollständig (Teilenummer oder Diagnoseadresse fehlt) — wird mit keinem anderen Gerät zusammengelegt; keine sichtbare Wirkung berechenbar."));
                Vec::new()
            }
        };
        let schluessel: BTreeSet<Schluessel> = am.keys().chain(nm.keys()).copied().collect();
        // bei genau einem Ziel steht die sichtbare Folge direkt an der Paketzeile
        let ein_ziel = match ziele.as_slice() {
            [z] => nachher.and_then(|m| m.get(z)),
            _ => None,
        };
        for k in schluessel {
            let (vo, na) = (am.get(&k).cloned(), nm.get(&k).cloned());
            if let Some(art) = Aenderung::aus(&vo, &na) {
                g.paket.push(Paketzeile { schluessel: k, art, vorher: vo, nachher: na, sichtbar: ein_ziel.map(|(m, _)| m.get(&k).cloned()) });
            }
        }
        if let (Some(vm), Some(nmap)) = (vorher, nachher) {
            for z in &ziele {
                // ein Ziel ohne Adresse, das eine vollständige Identität schon zeigt, nicht doppelt
                if !id.vollstaendig() && vollstaendige.contains(z) || !gezeigt.insert(z.clone()) {
                    continue;
                }
                let leer = (BTreeMap::new(), None);
                let (vs, vr) = vm.get(z).unwrap_or(&leer);
                let (ns, nr) = nmap.get(z).unwrap_or(&leer);
                let keys: BTreeSet<&Schluessel> = vs.keys().chain(ns.keys()).collect();
                let mut zeilen = Vec::new();
                for k in keys {
                    let (vo, na) = (vs.get(k).cloned(), ns.get(k).cloned());
                    // sichtbar zählt der Name; dieselbe Beschriftung aus einer anderen Quelle ist keine Änderung
                    let art = Aenderung::aus(&vo.as_ref().map(|x| &x.0), &na.as_ref().map(|x| &x.0));
                    if let Some(art) = art {
                        zeilen.push(Sichtzeile { schluessel: *k, art, vorher: vo, nachher: na });
                    }
                }
                let rohlabel = (vr != nr).then(|| (vr.clone(), nr.clone()));
                if !zeilen.is_empty() || rohlabel.is_some() {
                    g.sichtbar.push(Sichtbar { adresse: z.1, zeilen, rohlabel });
                }
            }
        }
        if g.paket.is_empty() && g.sichtbar.is_empty() {
            v.unveraendert += 1;
        } else {
            v.geraete.push(g);
        }
    }
    if vorher.is_none() {
        v.hinweise.push(crate::tr!("Sichtbare Namen nicht berechnet — nur die Änderungen im Datenpaket."));
    }
    v
}

/// Stand des betroffenen Datenbestands: Quellen, bevorzugte Quelle und die
/// Anzeige aller Ziele. Ändert er sich zwischen Vorschau und Übernahme, muss die
/// Vorschau neu erstellt werden.
pub fn stand(db: &Db, ziele: &BTreeSet<(String, u16)>) -> Result<u64> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for q in db.quellen()? {
        (q.id, q.art.text(), &q.name, &q.version, &q.importiert, q.import.sql(), q.zeilen).hash(&mut h);
    }
    db.bevorzugte_quelle()?.hash(&mut h);
    for (t, a) in ziele {
        let (m, r) = ansicht(db, t, *a)?;
        (t, a, m, r).hash(&mut h);
    }
    Ok(h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::import::{datei, datei_wie_geprueft, stand_unveraendert, stapel_pruefen, Art, Stapel};

    fn paket(name: &str, sgs: &str) -> String {
        format!("[quelle]\nname = \"{name}\"\nnur_lokal = true\n[[hersteller]]\nname = \"Volkswagen\"\n{sgs}")
    }

    fn sg(adresse: &str, name: &str, teil: &str, rest: &str) -> String {
        let teil = if teil.is_empty() { String::new() } else { format!("teilenummer = \"{teil}\"\n") };
        format!("[[hersteller.steuergeraet]]\n{adresse}name = \"{name}\"\n{teil}{rest}\n")
    }

    const A1: &str = "anpassung = [{ kanal = 3, name = \"Kanal alt\" }, { kanal = 4, name = \"Kanal weg\" }]\ncodierung = [{ byte = 0, bit = 1, name = \"Bit alt\" }]\n[hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{ block = 1, feld = 1, name = \"Feld alt\", labeldatei = \"\" }]";
    const A2: &str = "anpassung = [{ kanal = 3, name = \"Kanal neu\" }]\ncodierung = [{ byte = 0, bit = 1, name = \"Bit neu\" }, { byte = 2, name = \"Byte neu\" }]\n[hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{ block = 2, feld = 3, name = \"Feld neu\", labeldatei = \"\" }]";
    const B: &str = "anpassung = [{ kanal = 3, name = \"Kanal B\" }]";
    const C: &str = "anpassung = [{ kanal = 1, name = \"Ohne Teil\" }]";

    fn p_v(a: &str) -> String {
        paket("Syn-Paket", &[sg("adresse = 0x19\n", "Gateway", "9Z9 907 530 AA", a), sg("adresse = 0x09\n", "Bordnetz", "9Z9907530AA", B), sg("adresse = 0x44\n", "Ohne Teil", "", C)].concat())
    }

    fn vergleich(s: &Stapel, i: usize) -> &Vergleich {
        s.dateien[i].1.as_ref().unwrap().vergleich.as_ref().expect("verglichen").as_ref().unwrap()
    }

    fn geraet<'a>(v: &'a Vergleich, teil: &str, adresse: Option<u16>) -> &'a GeraetVergleich {
        v.geraete.iter().find(|g| g.identitaet.teil == teil && g.identitaet.adresse == adresse).unwrap_or_else(|| panic!("{teil} {adresse:?} nicht in {:#?}", v.geraete))
    }

    fn zeile(g: &GeraetVergleich, k: Schluessel) -> &Paketzeile {
        g.paket.iter().find(|z| z.schluessel == k).unwrap_or_else(|| panic!("{k:?} nicht in {:#?}", g.paket))
    }

    /// Neuimport, identischer Neuimport, Ersetzen mit neuen, geänderten und
    /// wegfallenden Namen je Kategorie; eigener Name behält Vorrang; ein Name, der
    /// nur aus der ersetzten Quelle wegfällt, bleibt aus einer anderen sichtbar;
    /// gleiche Teilenummer an zwei Adressen; unvollständige Identität; veränderte
    /// Datei und veränderter Datenbestand nach der Vorschau.
    #[test]
    fn vergleich_je_steuergeraet() {
        let dir = std::env::temp_dir().join(format!("ecuwb-iv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, t: &str| {
            let p = dir.join(n);
            std::fs::write(&p, t).unwrap();
            p
        };
        let db = Db::im_speicher().unwrap();
        let p1 = w("p1.toml", &p_v(A1));
        let melden = |_: usize, _: &std::path::Path, _| {};

        // 1. Neuimport: alles neu, je Adresse getrennt, Gerät ohne Teilenummer eigene Gruppe
        let s = stapel_pruefen(&db, vec![p1.clone()], "", "", &melden).unwrap();
        assert!(db.quellen().unwrap().is_empty(), "Vorschau ändert die eigene Datenbank nicht");
        let v = vergleich(&s, 0);
        assert_eq!(v.geraete.len(), 3, "{v:#?}");
        let a = geraet(v, "9Z9907530AA", Some(0x19));
        assert_eq!((a.zaehlung(Kategorie::Anpassung), a.zaehlung(Kategorie::Codierung), a.zaehlung(Kategorie::Messwertfeld)), ([2, 0, 0], [1, 0, 0], [1, 0, 0]));
        assert_eq!(a.sicht_zaehlung(Kategorie::Anpassung), [2, 0, 0]);
        assert_eq!(zeile(a, Schluessel::Kanal(3)).sichtbar, Some(Some(("Kanal alt".into(), "Syn-Paket".into()))));
        assert_eq!(a.ersetzt, None);
        let b = geraet(v, "9Z9907530AA", Some(0x09));
        assert_eq!(b.paket.len(), 1, "gleiche Teilenummer an anderer Adresse bleibt getrennt");
        assert_eq!(b.sichtbar[0].adresse, 0x09);
        let c = v.geraete.iter().find(|g| g.identitaet.teil.is_empty()).unwrap();
        assert!(!c.identitaet.vollstaendig() && c.sichtbar.is_empty());
        assert!(c.hinweise.iter().any(|h| h.contains("unvollständig")), "{:?}", c.hinweise);
        assert!(datei_wie_geprueft(&db, &p1, "", "", s.dateien[0].1.as_ref().unwrap().fingerabdruck).is_ok());

        // 2. identischer Neuimport: keine Änderungszeile
        let s = stapel_pruefen(&db, vec![p1.clone()], "", "", &melden).unwrap();
        let v = vergleich(&s, 0);
        assert!(v.geraete.is_empty(), "{v:#?}");
        assert_eq!(v.unveraendert, 3);
        assert!(s.dateien[0].1.as_ref().unwrap().ersetzt.is_some());

        // eigener Name für Kanal 3 und eine andere Quelle mit Kanal 4 (neuer als das Paket)
        datei(&db, &w("eigen.toml", "[ecu]\naddress = 0x19\nname = \"Gateway\"\npart = \"9Z9907530AA\"\n[[adaptation]]\nchannel = 3\nname = \"Eigener Kanal\"\n"), "", "").unwrap();
        datei(&db, &w("andere.toml", &paket("Andere", &sg("adresse = 0x19\n", "Gateway", "9Z9907530AA", "anpassung = [{ kanal = 4, name = \"Kanal anders\" }]"))), "", "").unwrap();

        // 3. Ersetzen: je Kategorie neu, geändert, wegfallend
        let p2 = w("p2.toml", &p_v(A2));
        let s = stapel_pruefen(&db, vec![p2.clone()], "", "", &melden).unwrap();
        let v = vergleich(&s, 0);
        assert_eq!(v.geraete.len(), 1, "nur das Gateway ändert sich: {v:#?}");
        assert_eq!(v.unveraendert, 2);
        let a = geraet(v, "9Z9907530AA", Some(0x19));
        assert_eq!(a.ersetzt.as_deref(), Some("Syn-Paket"));
        assert_eq!(a.zaehlung(Kategorie::Anpassung), [0, 1, 1]);
        assert_eq!(a.zaehlung(Kategorie::Codierung), [1, 1, 0]);
        assert_eq!(a.zaehlung(Kategorie::Messwertfeld), [1, 0, 1]);
        // eigener Name geht weiter vor: im Paket geändert, sichtbar nicht
        let k3 = zeile(a, Schluessel::Kanal(3));
        assert_eq!((k3.vorher.as_deref(), k3.nachher.as_deref()), (Some("Kanal alt"), Some("Kanal neu")));
        assert_eq!(k3.sichtbar, Some(Some(("Eigener Kanal".into(), crate::db::labels::QUELLE.into()))));
        // fällt nur aus dem Paket weg, bleibt aus der anderen Quelle sichtbar
        assert_eq!(zeile(a, Schluessel::Kanal(4)).sichtbar, Some(Some(("Kanal anders".into(), "Andere".into()))));
        assert_eq!(a.sicht_zaehlung(Kategorie::Anpassung), [0, 0, 0]);
        assert_eq!(a.sicht_zaehlung(Kategorie::Codierung), [1, 1, 0]);
        assert_eq!(a.sicht_zaehlung(Kategorie::Messwertfeld), [1, 0, 1]);
        let z = a.zeilen().join("\n");
        assert!(z.contains("Byte 0 Bit 1") && z.contains("Block 002.3") && z.contains("„Kanal anders“ aus Andere"), "{z}");

        // 4. Datei nach der Vorschau geändert: nichts übernommen
        let fp = s.dateien[0].1.as_ref().unwrap().fingerabdruck;
        std::fs::write(&p2, p_v(A1)).unwrap();
        assert!(format!("{:#}", datei_wie_geprueft(&db, &p2, "", "", fp).unwrap_err()).contains("seit der Vorschau geändert"));
        std::fs::write(&p2, p_v(A2)).unwrap();

        // 5. Datenbestand nach der Vorschau geändert: Stand passt nicht mehr
        assert!(stand_unveraendert(&db, &s).unwrap());
        datei(&db, &w("eigen.toml", "[ecu]\naddress = 0x19\nname = \"Gateway\"\npart = \"9Z9907530AA\"\n[[coding]]\nbyte = 0\nbit = 1\nname = \"Eigenes Bit\"\n"), "", "").unwrap();
        assert!(!stand_unveraendert(&db, &s).unwrap());
        let neu = stapel_pruefen(&db, vec![p2.clone()], "", "", &melden).unwrap();
        assert!(stand_unveraendert(&db, &neu).unwrap());
        let a = geraet(vergleich(&neu, 0), "9Z9907530AA", Some(0x19));
        assert_eq!(a.sicht_zaehlung(Kategorie::Codierung), [1, 0, 0], "Bit 1 jetzt eigener Name: {:#?}", a.sichtbar);

        // 6. zwei Dateien für dieselbe Quelle: Reihenfolge gilt, beide benannt
        let p3 = w("p3.toml", &p_v(A1));
        let s = stapel_pruefen(&db, vec![p2.clone(), p3.clone()], "", "", &melden).unwrap();
        let (v2, v3) = (s.dateien[0].1.as_ref().unwrap(), s.dateien[1].1.as_ref().unwrap());
        assert!(v2.hinweise.iter().any(|h| h.contains("danach von Datei 2")), "{:?}", v2.hinweise);
        assert!(v3.hinweise.iter().any(|h| h.contains("wie Datei 1")), "{:?}", v3.hinweise);
        // Datei 3 (= alter Stand) gegen Datei 2: Kanal 3 von „Kanal neu“ zurück auf „Kanal alt“
        let k3 = zeile(geraet(vergleich(&s, 1), "9Z9907530AA", Some(0x19)), Schluessel::Kanal(3));
        assert_eq!((k3.vorher.as_deref(), k3.nachher.as_deref()), (Some("Kanal neu"), Some("Kanal alt")));
        assert_eq!(db.quellen().unwrap().len(), 3, "eigene Datenbank unverändert");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Textkatalog: gewohnte Vorschau, kein Vergleich je Steuergerät; ein folgendes
    /// Datenpaket sieht die Rohlabels des Katalogs (Reihenfolge der Mehrfachauswahl).
    #[test]
    fn textkatalog_und_reihenfolge() {
        let dir = std::env::temp_dir().join(format!("ecuwb-iv-kat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, t: &str| {
            let p = dir.join(n);
            std::fs::write(&p, t).unwrap();
            p
        };
        let db = Db::im_speicher().unwrap();
        let melden = |_: usize, _: &std::path::Path, _| {};
        let k = w("k.toml", "[quelle]\nname = \"Syn-Katalog\"\n[[quelle_datei]]\ndatei = \"Labels/9Z9-937-08x-09.clb\"\nzeilen = [\"002,2,Roh Feld\", \"A024,0,Roh Kanal\"]\n");
        let s = stapel_pruefen(&db, vec![k.clone()], "", "", &melden).unwrap();
        let v = s.dateien[0].1.as_ref().unwrap();
        assert_eq!(v.art, Art::Textkatalog);
        assert!(v.vergleich.is_none() && s.ziele.is_empty());
        assert_eq!(v.inhalt.katalog.3, 2, "Katalogvorschau bleibt");
        let p = w("p.toml", &paket("Syn-Bordnetz", &sg("adresse = 0x09\n", "Bordnetz", "9Z9937085E", "anpassung = [{ kanal = 5, name = \"Paket Kanal\" }, { kanal = 24, name = \"Paket Kanal 24\" }]")));
        // Katalog zuerst: das Paket sieht danach die Rohlabels
        let s = stapel_pruefen(&db, vec![k.clone(), p.clone()], "", "", &melden).unwrap();
        assert!(s.dateien[0].1.as_ref().unwrap().hinweise.iter().any(|h| h.contains("Textkatalog")));
        let g = geraet(vergleich(&s, 1), "9Z9937085E", Some(0x09));
        // Kanal 24 war vorher als Rohlabel sichtbar und wird vom Paket ersetzt
        assert_eq!(g.sicht_zaehlung(Kategorie::Anpassung), [1, 1, 0], "{:#?}", g.sichtbar);
        let k24 = g.sichtbar[0].zeilen.iter().find(|z| z.schluessel == Schluessel::Kanal(24)).unwrap();
        assert_eq!((k24.vorher.as_ref().map(|x| x.0.as_str()), k24.nachher.as_ref().map(|x| x.0.as_str())), (Some("Roh Kanal"), Some("Paket Kanal 24")));
        assert_eq!(g.sicht_zaehlung(Kategorie::Messwertfeld), [0, 0, 0], "Rohlabel-Feld vorher und nachher: {:#?}", g.sichtbar);
        // Paket zuerst: Rohlabels kommen erst mit dem Katalog, also nicht im Vergleich des Pakets
        let s = stapel_pruefen(&db, vec![p.clone(), k.clone()], "", "", &melden).unwrap();
        let g = geraet(vergleich(&s, 0), "9Z9937085E", Some(0x09));
        assert_eq!(g.sicht_zaehlung(Kategorie::Anpassung), [2, 0, 0]);
        assert_eq!(g.sicht_zaehlung(Kategorie::Messwertfeld), [0, 0, 0]);
        assert!(db.quellen().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
