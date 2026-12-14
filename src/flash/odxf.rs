//! ODX-F / PDX: liest den FLASH-Teil einer ODX-Datei (XML) oder eines PDX
//! (ZIP mit ODX) und macht daraus je Session einen [`FlashPlan`].
//! Verschlüsselte oder komprimierte Datenblöcke werden unverändert übernommen.

use super::frei::{hexbytes, intel_hex, s19};
use super::plan::{Block, DateiFormat, FlashPlan, Freischaltung, Herkunft, Pruefsumme, Quelle, Routinen, VerfahrenArt, Ziel};
use crate::db::odx::{kind_text, name, zahl, zip_eintraege};
use crate::tr;
use anyhow::{bail, Context, Result};
use roxmltree::{Document, Node};
use std::path::Path;

/// Eine Session aus dem FLASH-Teil mit ihrem Plan.
///
/// `ziel.tx`/`ziel.rx` bleiben 0: ODX-F enthält keine verlässlichen Adressen,
/// sie kommen vom gewählten Steuergerät.
#[derive(Debug, Clone, PartialEq)]
pub struct OdxSession {
    pub name: String,
    pub plan: FlashPlan,
    /// Hinweise beim Lesen (z. B. „Verfahren unbekannt“)
    pub hinweise: Vec<String>,
}

/// Standard-Sicherheitsstufe (Seed anfordern 27 11), wenn die Datei keine nennt.
const STUFE_STANDARD: u8 = 0x11;

fn hex_text(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn nachfahren<'a>(n: Node<'a, 'a>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    n.descendants().filter(move |c| c.has_tag_name(tag))
}

fn text_von<'a>(n: Node<'a, 'a>, tags: &[&'static str]) -> Option<&'a str> {
    tags.iter().find_map(|t| nachfahren(n, t).find_map(|c| c.text().map(str::trim).filter(|x| !x.is_empty())))
}

/// Hex-Text (Leerzeichen, Doppelpunkte, `0x` erlaubt) in Bytes.
fn hex_bytes_lose(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    let kurz: String = s.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    hexbytes(&kurz)
}

/// Verschlüsselungs-/Kompressionskennung: ein Byte als Hex (mit oder ohne `0x`).
fn methode(s: &str) -> Result<u8> {
    let b = hex_bytes_lose(s)?;
    match b.as_slice() {
        [] => Ok(0),
        [x] => Ok(*x),
        _ => bail!(tr!("Ungültige Verschlüsselungskennung: {m}", m = s)),
    }
}

struct Segment {
    adresse: u32,
    /// Größe unverschlüsselt (für den Löschbereich)
    groesse: usize,
    /// Größe der Daten in der Quelle (verschlüsselt/komprimiert, sonst gleich)
    roh_groesse: usize,
    format: u8,
}

fn segmente(db: Node) -> Result<Vec<Segment>> {
    let mut out = Vec::new();
    for s in nachfahren(db, "SEGMENT") {
        let start = kind_text(s, "SOURCE-START-ADDRESS").and_then(zahl).context(tr!("Segment ohne Startadresse"))?;
        let unkomp = kind_text(s, "UNCOMPRESSED-SIZE").and_then(zahl).map(|x| x as usize);
        let gepackt = kind_text(s, "COMPRESSED-SIZE").and_then(zahl).map(|x| x as usize);
        // SOURCE-END-ADDRESS ist in ODX einschließlich
        let ende = kind_text(s, "SOURCE-END-ADDRESS").and_then(zahl).map(|e| (e as usize + 1).saturating_sub(start as usize));
        let Some(groesse) = unkomp.or(ende).or(gepackt) else {
            bail!(tr!("Segment 0x{a} ohne Größe", a = format!("{start:X}")));
        };
        let format = kind_text(s, "ENCRYPT-COMPRESS-METHOD").map(methode).transpose()?.unwrap_or(0);
        out.push(Segment { adresse: start, groesse, roh_groesse: gepackt.unwrap_or(groesse), format });
    }
    Ok(out)
}

/// Dateien neben der ODX-Datei (PDX-Einträge oder Ordner) für externe Flashdaten.
struct Dateien<'a> {
    eintraege: &'a [(String, Vec<u8>)],
    ordner: Option<&'a Path>,
}

impl Dateien<'_> {
    fn holen(&self, n: &str) -> Result<Vec<u8>> {
        // nur der Dateiname zählt (kein Verlassen des Ordners)
        let basis = n.rsplit(['/', '\\']).next().unwrap_or(n);
        if let Some((_, d)) = self.eintraege.iter().find(|(e, _)| e.rsplit('/').next().unwrap_or(e).eq_ignore_ascii_case(basis)) {
            return Ok(d.clone());
        }
        if let Some(o) = self.ordner {
            if let Ok(d) = std::fs::read(o.join(basis)) {
                return Ok(d);
            }
        }
        bail!(tr!("Datendatei {n} nicht gefunden", n = n))
    }
}

/// Bytes des Datenblocks: Format-Auswahl und Rohdaten.
fn flashdaten(db: Node, fd_alle: &[Node], dateien: &Dateien) -> Result<(String, Vec<u8>)> {
    let fd = kind_ref(db, "FLASHDATA-REF")
        .and_then(|id| fd_alle.iter().find(|f| f.attribute("ID") == Some(id)).copied())
        .or_else(|| nachfahren(db, "FLASHDATA").next())
        .context(tr!("Datenblock ohne Flashdaten"))?;
    let sel = nachfahren(fd, "DATAFORMAT").next().and_then(|d| d.attribute("SELECTION")).unwrap_or("BINARY").to_ascii_uppercase();
    let roh = if let Some(d) = nachfahren(fd, "INTERN-FLASHDATA").next() {
        hex_bytes_lose(kind_text(d, "DATA").unwrap_or(""))?
    } else if let Some(n) = text_von(fd, &["DATAFILE"]) {
        dateien.holen(n)?
    } else {
        bail!(tr!("Flashdaten ohne Inhalt"));
    };
    Ok((sel, roh))
}

fn kind_ref<'a>(n: Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.attribute("ID-REF"))
}

/// Daten je Segment (oder je Bereich, wenn die Datei keine Segmente nennt).
fn bloecke_aus(db_name: &str, sel: &str, roh: &[u8], segs: &[Segment]) -> Result<Vec<Block>> {
    let mk = |s: &Segment, daten: Vec<u8>| {
        let ende = s.adresse as u64 + s.groesse.max(daten.len()) as u64;
        Block { adresse: s.adresse, daten, format: s.format, loeschen: Some((s.adresse, ende.min(u32::MAX as u64) as u32)), pruefsumme: None }
    };
    let bereiche = |roh: &[u8]| -> Result<Vec<(u32, Vec<u8>)>> {
        let t = String::from_utf8_lossy(roh);
        if sel.contains("MOTOROLA") {
            s19(&t)
        } else {
            intel_hex(&t)
        }
    };
    let mut out = Vec::new();
    if sel.contains("HEX") || sel.contains("MOTOROLA") {
        let b = bereiche(roh)?;
        if segs.is_empty() {
            for (a, d) in b {
                let ende = a as u64 + d.len() as u64;
                out.push(Block { adresse: a, loeschen: Some((a, ende.min(u32::MAX as u64) as u32)), daten: d, format: 0, pruefsumme: None });
            }
            return Ok(out);
        }
        for s in segs {
            let (von, bis) = (s.adresse as u64, s.adresse as u64 + s.roh_groesse as u64);
            let mut daten = vec![0u8; s.roh_groesse];
            let mut gedeckt = 0usize;
            for (a, d) in &b {
                let (ab, ae) = (*a as u64, *a as u64 + d.len() as u64);
                let (x, y) = (ab.max(von), ae.min(bis));
                if x < y {
                    daten[(x - von) as usize..(y - von) as usize].copy_from_slice(&d[(x - ab) as usize..(y - ab) as usize]);
                    gedeckt += (y - x) as usize;
                }
            }
            if gedeckt < s.roh_groesse {
                bail!(tr!("Segment 0x{a} wird von den Daten nicht vollständig abgedeckt ({d})", a = format!("{:X}", s.adresse), d = db_name));
            }
            out.push(mk(s, daten));
        }
    } else {
        if segs.is_empty() {
            bail!(tr!("Datenblock {d} ohne Segmente", d = db_name));
        }
        let mut pos = 0usize;
        for s in segs {
            let d = roh.get(pos..pos + s.roh_groesse).with_context(|| tr!("Datenblock {d} ist kürzer als seine Segmente", d = db_name))?;
            out.push(mk(s, d.to_vec()));
            pos += s.roh_groesse;
        }
    }
    Ok(out)
}

fn pruefsumme(c: Node) -> Option<(u32, Pruefsumme)> {
    let start = text_von(c, &["SOURCE-START-ADDRESS", "SOURCESTARTADDRESS"]).and_then(zahl)?;
    let alg = text_von(c, &["CHECKSUM-ALG", "ALG"])?.to_ascii_uppercase().replace(['-', '_', ' '], "");
    let res = hex_bytes_lose(text_von(c, &["CHECKSUM-RESULT", "RESULT"])?).ok()?;
    let p = match (alg.as_str(), res.as_slice()) {
        ("CRC32", [a, b, c, d]) => Pruefsumme::Crc32(u32::from_be_bytes([*a, *b, *c, *d])),
        ("CRC16", [a, b]) => Pruefsumme::Crc16(u16::from_be_bytes([*a, *b])),
        _ => Pruefsumme::Roh(res),
    };
    Some((start, p))
}

/// Freischaltung aus den SECURITY-Elementen. `None` = Datei verlangt keine.
fn freischaltung(sec: &[Node], hinweise: &mut Vec<String>) -> Freischaltung {
    let mut unbekannt = false;
    let mut gefunden: Option<Freischaltung> = None;
    for s in sec {
        let Some(m) = nachfahren(*s, "SECURITY-METHOD").next() else { continue };
        let typ = m.attribute("TYPE").map(str::to_string).unwrap_or_else(|| m.text().unwrap_or("").split_whitespace().next().unwrap_or("").to_string());
        if typ.eq_ignore_ascii_case("SA2") {
            let text = m.text().unwrap_or("").trim();
            let rest = if m.attribute("TYPE").is_some() { text } else { text.get(typ.len()..).unwrap_or("") };
            match hex_bytes_lose(rest) {
                Ok(daten) if !daten.is_empty() => {
                    let stufe = m.attribute("LEVEL").and_then(|l| methode(l).ok()).unwrap_or(STUFE_STANDARD);
                    let f = Freischaltung::Verfahren { stufe, art: VerfahrenArt::Sa2, daten };
                    match &gefunden {
                        None => gefunden = Some(f),
                        Some(g) if *g == f => {}
                        Some(_) => {
                            hinweise.push(tr!("Mehrere verschiedene SA2-Verfahren in der Datei."));
                            unbekannt = true;
                        }
                    }
                    continue;
                }
                _ => hinweise.push(tr!("SA2-Verfahren ohne lesbare Bytes.")),
            }
        } else {
            hinweise.push(tr!("Verfahren unbekannt: {m}", m = typ));
        }
        unbekannt = true;
    }
    // Jeder unbekannte Eintrag macht den Plan unausführbar, auch neben einem lesbaren SA2.
    match (unbekannt, gefunden) {
        (false, Some(f)) => f,
        (false, None) => Freischaltung::Keine,
        (true, _) => Freischaltung::Unbekannt,
    }
}

fn ident_texte(n: Node) -> Vec<String> {
    nachfahren(n, "IDENT-VALUE").filter_map(|v| v.text().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)).collect()
}

fn sessions_aus_xml(xml: &str, herkunft: &Herkunft, dateien: &Dateien) -> Result<Vec<OdxSession>> {
    let doc = Document::parse(xml).context(tr!("ODX-Datei ist kein gültiges XML"))?;
    let wurzel = doc.root_element();
    let mut out = Vec::new();
    for mem in nachfahren(wurzel, "ECU-MEM") {
        let dbs: Vec<Node> = nachfahren(mem, "DATABLOCK").collect();
        let fds: Vec<Node> = nachfahren(mem, "FLASHDATA").collect();
        let pruefsummen: Vec<(u32, Pruefsumme)> = nachfahren(mem, "CHECKSUM").filter_map(pruefsumme).collect();
        for sess in nachfahren(mem, "SESSION") {
            let refs: Vec<&str> = nachfahren(sess, "DATABLOCK-REF").filter_map(|r| r.attribute("ID-REF")).collect();
            let gewaehlt: Vec<Node> = if refs.is_empty() { dbs.clone() } else { dbs.iter().filter(|d| d.attribute("ID").is_some_and(|i| refs.contains(&i))).copied().collect() };
            let mut ziel = Ziel::default();
            for e in nachfahren(sess, "EXPECTED-IDENT") {
                let k = name(e).to_lowercase();
                let werte = ident_texte(e);
                if k.contains("hardware") || k.starts_with("hw") {
                    ziel.hardware = werte.into_iter().next();
                } else if k.contains("software") || k.starts_with("sw") {
                    ziel.software_vorher.extend(werte);
                } else if k.contains("teile") || k.contains("part") {
                    ziel.teilenummer = werte.into_iter().next();
                }
            }
            ziel.software_neu = nachfahren(sess, "OWN-IDENT").flat_map(ident_texte).next();
            let mut bloecke = Vec::new();
            let mut sec: Vec<Node> = nachfahren(sess, "SECURITY").collect();
            for db in &gewaehlt {
                let (sel, roh) = flashdaten(*db, &fds, dateien)?;
                let mut b = bloecke_aus(&name(*db), &sel, &roh, &segmente(*db)?)?;
                for blk in &mut b {
                    blk.pruefsumme = pruefsummen.iter().find(|(a, _)| *a == blk.adresse).map(|(_, p)| p.clone());
                }
                bloecke.extend(b);
                sec.extend(nachfahren(*db, "SECURITY"));
            }
            let mut hinweise = Vec::new();
            let freischaltung = freischaltung(&sec, &mut hinweise);
            out.push(OdxSession {
                name: name(sess),
                plan: FlashPlan { ziel, bloecke, freischaltung, routinen: Routinen::default(), herkunft: herkunft.clone() },
                hinweise,
            });
        }
    }
    Ok(out)
}

/// Liest alle Sessions des FLASH-Teils aus einer ODX- oder PDX-Datei.
/// Verschlüsselte/komprimierte Blöcke bleiben unverändert (`Block.format`).
pub fn sessions(datei: &Path) -> Result<Vec<OdxSession>> {
    let roh = std::fs::read(datei).with_context(|| tr!("Lesen von {p} fehlgeschlagen", p = datei.display()))?;
    let pdx = roh.starts_with(b"PK");
    let herkunft = Herkunft {
        datei: datei.to_path_buf(),
        format: if pdx { DateiFormat::Pdx } else { DateiFormat::Odx },
        sha256: hex_text(&crate::update::sha256(&roh)),
        quelle: Quelle::Hersteller,
    };
    let mut out = Vec::new();
    if pdx {
        let eintraege = zip_eintraege(&roh)?;
        let dateien = Dateien { eintraege: &eintraege, ordner: None };
        for (n, inhalt) in &eintraege {
            let l = n.to_ascii_lowercase();
            if l.ends_with(".odx") || l.contains(".odx-") {
                let text = String::from_utf8_lossy(inhalt);
                if text.contains("ECU-MEM") {
                    out.extend(sessions_aus_xml(&text, &herkunft, &dateien).with_context(|| tr!("in {a}", a = n))?);
                }
            }
        }
    } else {
        let dateien = Dateien { eintraege: &[], ordner: datei.parent() };
        out = sessions_aus_xml(&String::from_utf8_lossy(&roh), &herkunft, &dateien)?;
    }
    if out.is_empty() {
        bail!(tr!("Die Datei enthält keine Flash-Sessions (ODX-F)."));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::{DateiFormat, Freischaltung, Pruefsumme, VerfahrenArt};

    /// Kopf + Segmente für ein Datenblock-Paar (Adressen 0x1000/0x2000, je 4 Byte).
    fn odx(sessions: &str, datablocks: &str, extra: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><ODX><FLASH><ECU-MEMS><ECU-MEM><MEM>
<SESSIONS>{sessions}</SESSIONS><DATABLOCKS>{datablocks}</DATABLOCKS>{extra}
</MEM></ECU-MEM></ECU-MEMS></FLASH></ODX>"#
        )
    }

    const SESSION: &str = r#"<SESSION ID="S1"><SHORT-NAME>Sitzung1</SHORT-NAME>
<EXPECTED-IDENTS>
<EXPECTED-IDENT><SHORT-NAME>Teilenummer</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>5Q0906259</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
<EXPECTED-IDENT><SHORT-NAME>Hardware</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>H01</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
<EXPECTED-IDENT><SHORT-NAME>Software</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>0001</IDENT-VALUE><IDENT-VALUE>0002</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
</EXPECTED-IDENTS>
<OWN-IDENTS><OWN-IDENT><IDENT-VALUES><IDENT-VALUE>0003</IDENT-VALUE></IDENT-VALUES></OWN-IDENT></OWN-IDENTS>
<DATABLOCK-REFS><DATABLOCK-REF ID-REF="DB1"/></DATABLOCK-REFS></SESSION>"#;

    fn datablock(id: &str, sel: &str, daten: &str, segmente: &str) -> String {
        format!(
            r#"<DATABLOCK ID="{id}"><SHORT-NAME>{id}</SHORT-NAME><FLASHDATA-REF ID-REF="FD-{id}"/><SEGMENTS>{segmente}</SEGMENTS></DATABLOCK>
<FLASHDATA ID="FD-{id}"><SHORT-NAME>fd</SHORT-NAME><DATAFORMAT SELECTION="{sel}"/>{daten}</FLASHDATA>"#
        )
    }

    fn segment(start: &str, groesse: u32, methode: Option<&str>) -> String {
        let m = methode.map(|m| format!("<ENCRYPT-COMPRESS-METHOD>{m}</ENCRYPT-COMPRESS-METHOD>")).unwrap_or_default();
        format!("<SEGMENT><SHORT-NAME>s{start}</SHORT-NAME><SOURCE-START-ADDRESS>{start}</SOURCE-START-ADDRESS><UNCOMPRESSED-SIZE>{groesse}</UNCOMPRESSED-SIZE>{m}</SEGMENT>")
    }

    fn intern(hex: &str) -> String {
        format!("<INTERN-FLASHDATA><DATA>{hex}</DATA></INTERN-FLASHDATA>")
    }

    fn tmp(name: &str, inhalt: &[u8]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("odxf-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, inhalt).unwrap();
        p
    }

    /// Minimaler „stored“-ZIP (nur für Tests).
    fn zip(eintraege: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut zentral = Vec::new();
        for (name, d) in eintraege {
            let lokal = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // Version, Flags, Methode 0, Zeit, Datum
            out.extend_from_slice(&0u32.to_le_bytes()); // CRC (wird nicht geprüft)
            out.extend_from_slice(&(d.len() as u32).to_le_bytes());
            out.extend_from_slice(&(d.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(d);
            zentral.extend_from_slice(b"PK\x01\x02");
            zentral.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            zentral.extend_from_slice(&0u32.to_le_bytes());
            zentral.extend_from_slice(&(d.len() as u32).to_le_bytes());
            zentral.extend_from_slice(&(d.len() as u32).to_le_bytes());
            zentral.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zentral.extend_from_slice(&[0; 12]); // Extra, Kommentar, Platte, interne und externe Attribute
            zentral.extend_from_slice(&lokal.to_le_bytes());
            zentral.extend_from_slice(name.as_bytes());
        }
        let zpos = out.len() as u32;
        out.extend_from_slice(&zentral);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(eintraege.len() as u16).to_le_bytes());
        out.extend_from_slice(&(eintraege.len() as u16).to_le_bytes());
        out.extend_from_slice(&(zentral.len() as u32).to_le_bytes());
        out.extend_from_slice(&zpos.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn odxf_eine_session_zwei_bloecke() {
        let db = datablock("DB1", "BINARY", &intern("0102030405060708"), &format!("{}{}", segment("0x1000", 4, None), segment("0x2000", 4, None)));
        let cs = r#"<CHECKSUMS><CHECKSUM><SHORT-NAME>c</SHORT-NAME><SOURCE-START-ADDRESS>0x1000</SOURCE-START-ADDRESS><CHECKSUM-ALG>CRC32</CHECKSUM-ALG><CHECKSUM-RESULT>DEADBEEF</CHECKSUM-RESULT></CHECKSUM></CHECKSUMS>"#;
        let p = tmp("a.odx-f", odx(SESSION, &db, cs).as_bytes());
        let s = sessions(&p).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "Sitzung1");
        let plan = &s[0].plan;
        assert_eq!(plan.herkunft.quelle, Quelle::Hersteller);
        assert_eq!(plan.herkunft.format, DateiFormat::Odx);
        assert_eq!(plan.herkunft.sha256.len(), 64);
        assert_eq!(plan.bloecke.len(), 2);
        assert_eq!((plan.bloecke[0].adresse, plan.bloecke[0].daten.clone()), (0x1000, vec![1, 2, 3, 4]));
        assert_eq!((plan.bloecke[1].adresse, plan.bloecke[1].daten.clone()), (0x2000, vec![5, 6, 7, 8]));
        assert_eq!(plan.bloecke[0].pruefsumme, Some(Pruefsumme::Crc32(0xDEADBEEF)));
        assert_eq!(plan.bloecke[1].pruefsumme, None);
        assert_eq!(plan.bloecke[0].loeschen, Some((0x1000, 0x1004)));
        assert_eq!(plan.ziel.teilenummer.as_deref(), Some("5Q0906259"));
        assert_eq!(plan.ziel.hardware.as_deref(), Some("H01"));
        assert_eq!(plan.ziel.software_vorher, vec!["0001", "0002"]);
        assert_eq!(plan.ziel.software_neu.as_deref(), Some("0003"));
        assert_eq!(plan.freischaltung, Freischaltung::Keine);
        // ODX nennt keine CAN-IDs: ohne festgelegtes Steuergerät nie ausführbar
        assert_eq!((plan.ziel.tx, plan.ziel.rx), (0, 0));
        assert!(plan.ausfuehrbar().is_err());
        assert_eq!(plan.routinen, Routinen::default(), "ODX ohne eigene Routinen: ISO-Standard");
        assert_eq!(plan.routinen.loeschen, 0xFF00);
        let mut plan = plan.clone();
        plan.ziel_festlegen(0x7E5, Some(0x7ED)).unwrap();
        assert!(plan.ausfuehrbar().is_ok());
    }

    #[test]
    fn odxf_verschluesselter_block_bleibt_unveraendert() {
        let db = datablock("DB1", "BINARY", &intern("A1B2C3D4"), &segment("0x1000", 4, Some("0x11")));
        let p = tmp("b.odx", odx(SESSION, &db, "").as_bytes());
        let plan = sessions(&p).unwrap().remove(0).plan;
        assert_eq!(plan.bloecke[0].format, 0x11);
        assert_eq!(plan.bloecke[0].daten, vec![0xA1, 0xB2, 0xC3, 0xD4]);
    }

    #[test]
    fn pdx_mit_extern_datei_hex() {
        let db = datablock("DB1", "INTEL-HEX", "<EXTERN-FLASHDATA><DATAFILE>app.hex</DATAFILE></EXTERN-FLASHDATA>", &segment("0x1000", 4, None));
        let xml = odx(SESSION, &db, "");
        // :04 1000 00 AABBCCDD  Prüfsumme: 0x100 - 0x22 (Summe 0x322) = 0xDE
        let hex = ":04100000AABBCCDDDE\n:00000001FF\n";
        let z = zip(&[("daten/fl.odx-f", xml.as_bytes()), ("daten/app.hex", hex.as_bytes())]);
        let p = tmp("c.pdx", &z);
        let s = sessions(&p).unwrap();
        assert_eq!(s[0].plan.herkunft.format, DateiFormat::Pdx);
        assert_eq!(s[0].plan.bloecke.len(), 1);
        assert_eq!(s[0].plan.bloecke[0].adresse, 0x1000);
        assert_eq!(s[0].plan.bloecke[0].daten, vec![0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn odxf_ohne_bekanntes_verfahren_nicht_ausfuehrbar() {
        let db = datablock("DB1", "BINARY", &intern("01020304"), &segment("0x1000", 4, None));
        let sess = SESSION.replace("</SESSION>", r#"<SECURITYS><SECURITY><SECURITY-METHOD>XYZ</SECURITY-METHOD></SECURITY></SECURITYS></SESSION>"#);
        let p = tmp("d.odx", odx(&sess, &db, "").as_bytes());
        let s = sessions(&p).unwrap().remove(0);
        assert_ne!(s.plan.freischaltung, Freischaltung::Keine);
        assert!(!s.hinweise.is_empty());
        assert!(s.plan.ausfuehrbar().is_err());
    }

    #[test]
    fn odxf_sa2_verfahren_wird_uebernommen() {
        let db = datablock("DB1", "BINARY", &intern("01020304"), &segment("0x1000", 4, None));
        let sess = SESSION.replace("</SESSION>", r#"<SECURITYS><SECURITY><SECURITY-METHOD TYPE="SA2">81 02 AB</SECURITY-METHOD></SECURITY></SECURITYS></SESSION>"#);
        let p = tmp("e.odx", odx(&sess, &db, "").as_bytes());
        let plan = sessions(&p).unwrap().remove(0).plan;
        assert_eq!(plan.freischaltung, Freischaltung::Verfahren { stufe: 0x11, art: VerfahrenArt::Sa2, daten: vec![0x81, 0x02, 0xAB] });
        let mut plan = plan;
        plan.ziel_festlegen(0x7E5, Some(0x7ED)).unwrap();
        assert!(plan.ausfuehrbar().is_ok());
    }

    #[test]
    fn odxf_sa2_plus_unbekanntes_verfahren_ist_unbekannt() {
        let db = datablock("DB1", "BINARY", &intern("01020304"), &segment("0x1000", 4, None));
        let sec = r#"<SECURITYS><SECURITY><SECURITY-METHOD TYPE="SA2">81 02 AB</SECURITY-METHOD></SECURITY><SECURITY><SECURITY-METHOD>XYZ</SECURITY-METHOD></SECURITY></SECURITYS></SESSION>"#;
        let p = tmp("g.odx", odx(&SESSION.replace("</SESSION>", sec), &db, "").as_bytes());
        let s = sessions(&p).unwrap().remove(0);
        assert_eq!(s.plan.freischaltung, Freischaltung::Unbekannt);
        assert!(!s.hinweise.is_empty());
        assert!(s.plan.ausfuehrbar().is_err());
    }

    #[test]
    fn odxf_mehrere_sessions() {
        let s2 = SESSION.replace("S1", "S2").replace("Sitzung1", "Sitzung2").replace("DB1", "DB2");
        let db = format!(
            "{}{}",
            datablock("DB1", "BINARY", &intern("01020304"), &segment("0x1000", 4, None)),
            datablock("DB2", "BINARY", &intern("0A0B"), &segment("0x3000", 2, None))
        );
        let p = tmp("f.odx", odx(&format!("{SESSION}{s2}"), &db, "").as_bytes());
        let s = sessions(&p).unwrap();
        assert_eq!(s.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Sitzung1", "Sitzung2"]);
        assert_eq!(s[0].plan.bloecke[0].adresse, 0x1000);
        assert_eq!(s[1].plan.bloecke[0].adresse, 0x3000);
        assert_eq!(s[1].plan.bloecke[0].daten, vec![0x0A, 0x0B]);
    }

    /// ODX-Plan mit zwei Blöcken (je eigener Löschbereich) und SA2 aus der Datei: Ziel wie in
    /// der Kommandozeile festlegen, dann gegen den simulierten Bootloader ganz durchflashen.
    #[test]
    fn odx_plan_gegen_bootloader_durch() {
        use crate::sim_flash;
        let _a = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _b = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vag-odx-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        sim_flash::zuruecksetzen();
        let _w = crate::rechte::sitzung::test_sitzung("F", crate::rechte::Stufe::Flashen);
        crate::rechte::fahrzeug_setzen(Some("ODXFZ".into()));

        let programm: String = sim_flash::TEST_PROGRAMM.iter().map(|b| format!("{b:02X} ")).collect();
        let sess = SESSION.replace("5Q0906259", "5Q0000000T").replace("<IDENT-VALUE>0003</IDENT-VALUE>", "<IDENT-VALUE>0002</IDENT-VALUE>").replace(
            "</SESSION>",
            &format!(r#"<SECURITYS><SECURITY><SECURITY-METHOD TYPE="SA2">{programm}</SECURITY-METHOD></SECURITY></SECURITYS></SESSION>"#),
        );
        let db = datablock("DB1", "BINARY", &intern("0102030405060708"), &format!("{}{}", segment("0x1000", 4, None), segment("0x2000", 4, None)));
        let p = tmp("e2e.odx", odx(&sess, &db, "").as_bytes());
        let mut plan = sessions(&p).unwrap().remove(0).plan;
        assert!(plan.ausfuehrbar().is_err(), "ohne Ziel nicht ausführbar");
        // wie `flash <datei> --geraet 0x7E5 --rx 0x7ED`
        plan.ziel_festlegen(sim_flash::TX, Some(sim_flash::RX)).unwrap();
        let befunde = crate::flash::vorpruefung::pruefen(&crate::transport::Backend::Demo, &plan, true);
        let sg = befunde.iter().find(|b| b.punkt == crate::flash::vorpruefung::Punkt::Steuergeraet).unwrap();
        assert!(sg.ok, "{sg:?}");
        sim_flash::setze_neue_software("0002");
        let a = crate::flash::flashen(&crate::transport::Backend::Demo, &plan, None, |_| {}).unwrap();
        assert_eq!(a.software_nachher, vec!["0002".to_string()]);
        let z = sim_flash::zustand();
        assert!(!z.im_bootloader);
        assert_eq!(z.software, "0002");
        assert_eq!(z.speicher_crc, crate::zip::crc32(&[1, 2, 3, 4, 5, 6, 7, 8]), "beide Blöcke im Speicher");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
