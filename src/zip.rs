//! Minimaler ZIP-Schreiber (ohne Kompression, „stored“) — für die Sicherung
//! eines Fahrzeugordners. Jedes Entpackprogramm kann die Datei öffnen.

use anyhow::{Context, Result};
use crate::tr;
use std::io::Write;
use std::path::Path;

pub(crate) fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// DOS-Datum/-Zeit aus "TT.MM.JJJJ HH:MM".
fn dos_time() -> (u16, u16) {
    let now = crate::report::now_local();
    let (d, t) = now.split_once(' ').unwrap_or((&now, "00:00"));
    let p: Vec<u16> = d.split('.').filter_map(|x| x.parse().ok()).collect();
    let h: Vec<u16> = t.split(':').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 || h.len() != 2 {
        return (0, 0x21);
    }
    let date = ((p[2].saturating_sub(1980)) << 9) | (p[1] << 5) | p[0];
    let time = (h[0] << 11) | (h[1] << 5);
    (time, date)
}

/// Alle Dateien unter `dir` (rekursiv) nach `out` packen, Pfade mit `prefix/`.
/// Gibt die Anzahl der Dateien zurück.
pub fn zip_dir(dir: &Path, out: &Path, prefix: &str) -> Result<usize> {
    zip_dirs(&[(dir, prefix)], out)
}

/// Mehrere Ordner in ein ZIP, jeder unter seinem eigenen Präfix.
pub fn zip_dirs(dirs: &[(&Path, &str)], out: &Path) -> Result<usize> {
    // (Datei, Ordner, Präfix)
    let mut files: Vec<(std::path::PathBuf, &Path, &str)> = Vec::new();
    for &(dir, prefix) in dirs {
        let mut stack = vec![dir.to_path_buf()];
        let mut eigene = Vec::new();
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).with_context(|| format!("Lesen: {}", d.display()))?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    eigene.push(p);
                }
            }
        }
        eigene.sort();
        files.extend(eigene.into_iter().map(|f| (f, dir, prefix)));
    }
    let (time, date) = dos_time();
    let mut w = std::io::BufWriter::new(std::fs::File::create(out).with_context(|| format!("Anlegen: {}", out.display()))?);
    let mut central = Vec::new();
    let mut offset: u32 = 0;
    for (f, dir, prefix) in &files {
        let data = std::fs::read(f)?;
        let rel = f.strip_prefix(dir).unwrap_or(f).to_string_lossy().replace('\\', "/");
        let name = format!("{prefix}/{rel}");
        let crc = crc32(&data);
        let size = u32::try_from(data.len()).context(crate::trs!("Datei zu groß für ZIP"))?;
        let nb = name.as_bytes();
        // Local file header (UTF-8-Namen: Bit 11)
        let mut h = Vec::with_capacity(30 + nb.len());
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&0x0800u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes()); // stored
        h.extend_from_slice(&time.to_le_bytes());
        h.extend_from_slice(&date.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(nb);
        w.write_all(&h)?;
        w.write_all(&data)?;
        // Central directory entry
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 6]); // extra, comment, disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central.extend_from_slice(&0u32.to_le_bytes()); // external attr
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(nb);
        offset = offset
            .checked_add(h.len() as u32 + size)
            .context(crate::trs!("ZIP größer als 4 GB"))?;
    }
    w.write_all(&central)?;
    let mut end = Vec::new();
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    end.extend_from_slice(&[0; 4]);
    end.extend_from_slice(&(files.len() as u16).to_le_bytes());
    end.extend_from_slice(&(files.len() as u16).to_le_bytes());
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&offset.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    w.write_all(&end)?;
    w.flush()?;
    Ok(files.len())
}

/// Einen sicheren Zielpfad aus einem ZIP-Eintragsnamen bauen (keine
/// absoluten Pfade, kein „..“ nach oben). `None` = Eintrag überspringen.
fn ziel_sicher(dest: &Path, name: &str) -> Option<std::path::PathBuf> {
    let name = name.replace('\\', "/");
    if name.is_empty() || name.ends_with('/') {
        return None; // Verzeichnis-Eintrag
    }
    let mut p = dest.to_path_buf();
    for teil in name.split('/') {
        match teil {
            "" | "." => continue,
            ".." => return None, // Ausbruch aus dem Zielordner verhindern
            _ => p.push(teil),
        }
    }
    (p.starts_with(dest)).then_some(p)
}

/// Ein geprüfter Eintrag eines ZIP (Name und Lage der Daten in der Datei).
struct Eintrag {
    name: String,
    start: usize,
    laenge: usize,
}

/// ZIP vollständig prüfen, **bevor** etwas entpackt wird:
/// - Ende des Inhaltsverzeichnisses (EOCD) genau am Dateiende (mit Kommentar),
///   nur ein Teil, kein ZIP64, Inhaltsverzeichnis unmittelbar davor;
/// - jeder Eintrag: lokaler Dateikopf vorhanden und **gleich** zum
///   Inhaltsverzeichnis (Methode, relevante Flags, Prüfsumme, Größen, Name);
///   keine Verschlüsselung, nur „stored“ (ohne Kompression);
/// - Eintragsgrenzen: Kopf und Daten liegen vor dem Inhaltsverzeichnis und
///   überlappen sich nicht;
/// - Prüfsumme (CRC-32) des Inhalts; keine doppelten Namen; Ordner ohne Inhalt.
fn pruefen(data: &[u8]) -> Result<Vec<Eintrag>> {
    let kaputt = |was: String| anyhow::anyhow!(tr!("ZIP beschädigt: {a}", a = was));
    let u16_at = |o: usize| -> Result<u16> { data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| kaputt(crate::trs!("abgeschnitten").into())) };
    let u32_at = |o: usize| -> Result<u32> { data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| kaputt(crate::trs!("abgeschnitten").into())) };
    // Ende des Inhaltsverzeichnisses (EOCD): von hinten suchen (Kommentar ≤ 64 KB);
    // die Kommentarlänge muss genau bis zum Dateiende reichen
    let min = data.len().saturating_sub(22 + 0xFFFF);
    let eocd = (min..=data.len().saturating_sub(22))
        .rev()
        .find(|&o| data.len() >= 22 && u32_at(o).ok() == Some(0x0605_4b50) && u16_at(o + 20).is_ok_and(|k| o + 22 + k as usize == data.len()));
    let Some(eocd) = eocd else {
        return Err(kaputt(tr!("das Inhaltsverzeichnis am Ende fehlt — ist die Datei abgeschnitten oder unvollständig kopiert?")));
    };
    let (disk, cd_disk) = (u16_at(eocd + 4)?, u16_at(eocd + 6)?);
    let (auf_disk, anzahl) = (u16_at(eocd + 8)?, u16_at(eocd + 10)?);
    let cd_groesse = u32_at(eocd + 12)?;
    let cd_start = u32_at(eocd + 16)?;
    if anzahl == 0xFFFF || cd_groesse == 0xFFFF_FFFF || cd_start == 0xFFFF_FFFF {
        anyhow::bail!(tr!("ZIP64 (sehr große Archive) wird nicht unterstützt."));
    }
    if disk != 0 || cd_disk != 0 || auf_disk != anzahl {
        return Err(kaputt(tr!("mehrteiliges Archiv oder widersprüchliche Anzahl der Einträge")));
    }
    let (anzahl, cd_groesse, cd_start) = (anzahl as usize, cd_groesse as usize, cd_start as usize);
    if cd_start.checked_add(cd_groesse) != Some(eocd) {
        return Err(kaputt(tr!("Inhaltsverzeichnis liegt nicht dort, wo das Ende es angibt")));
    }
    let mut out: Vec<Eintrag> = Vec::with_capacity(anzahl);
    let mut namen = std::collections::BTreeSet::new();
    // belegte Bereiche (Kopf bis Datenende) — dürfen sich nicht überlappen
    let mut bereiche: Vec<(usize, usize, String)> = Vec::with_capacity(anzahl);
    let mut o = cd_start;
    for _ in 0..anzahl {
        if o + 46 > eocd || u32_at(o)? != 0x0201_4b50 {
            return Err(kaputt(tr!("Eintrag im Inhaltsverzeichnis fehlt oder ist zerstört")));
        }
        let flags = u16_at(o + 8)?;
        let methode = u16_at(o + 10)?;
        let crc = u32_at(o + 16)?;
        let gepackt = u32_at(o + 20)?;
        let groesse = u32_at(o + 24)?;
        let (nl, xl, kl) = (u16_at(o + 28)? as usize, u16_at(o + 30)? as usize, u16_at(o + 32)? as usize);
        let teil_nr = u16_at(o + 34)?;
        let kopf = u32_at(o + 42)?;
        let ende = o + 46 + nl + xl + kl;
        if ende > eocd {
            return Err(kaputt(tr!("Eintrag im Inhaltsverzeichnis fehlt oder ist zerstört")));
        }
        let name_b = &data[o + 46..o + 46 + nl];
        let name = String::from_utf8_lossy(name_b).into_owned();
        o = ende;
        if gepackt == 0xFFFF_FFFF || groesse == 0xFFFF_FFFF || kopf == 0xFFFF_FFFF {
            anyhow::bail!(tr!("ZIP64 (sehr große Archive) wird nicht unterstützt."));
        }
        if flags & 0x0041 != 0 {
            anyhow::bail!(tr!("{a}: verschlüsselte ZIP-Einträge werden nicht unterstützt.", a = name));
        }
        if methode != 0 {
            anyhow::bail!(tr!("ZIP mit Kompression wird nicht unterstützt — bitte „stored“ (z. B. aus akte-zip)."));
        }
        let (gepackt, groesse, kopf) = (gepackt as usize, groesse as usize, kopf as usize);
        if gepackt != groesse || teil_nr != 0 {
            return Err(kaputt(tr!("{a}: Größen passen nicht zusammen", a = name)));
        }
        if name.is_empty() || (name.ends_with('/') && groesse != 0) {
            return Err(kaputt(tr!("{a}: ungültiger Eintrag", a = name)));
        }
        if !namen.insert(name.clone()) {
            return Err(kaputt(tr!("{a} steht doppelt darin", a = name)));
        }
        // lokaler Kopf muss vollständig vor dem Inhaltsverzeichnis liegen …
        if kopf.checked_add(30).is_none_or(|e| e > cd_start) || u32_at(kopf)? != 0x0403_4b50 {
            return Err(kaputt(tr!("{a}: Dateikopf fehlt", a = name)));
        }
        // … und zum Inhaltsverzeichnis passen: Methode, Flags (Verschlüsselung,
        // Datenbeschreiber, UTF-8-Namen), Prüfsumme, Größen und Name
        let l_flags = u16_at(kopf + 6)?;
        let l_methode = u16_at(kopf + 8)?;
        let (l_crc, l_gepackt, l_groesse) = (u32_at(kopf + 14)?, u32_at(kopf + 18)? as usize, u32_at(kopf + 22)? as usize);
        let (lnl, lxl) = (u16_at(kopf + 26)? as usize, u16_at(kopf + 28)? as usize);
        const RELEVANT: u16 = 0x0001 | 0x0008 | 0x0040 | 0x0800;
        if l_methode != methode || l_flags & RELEVANT != flags & RELEVANT {
            return Err(kaputt(tr!("{a}: Dateikopf widerspricht dem Inhaltsverzeichnis (Methode/Flags)", a = name)));
        }
        // mit Datenbeschreiber (Bit 3) dürfen Prüfsumme und Größen im Kopf 0 sein
        let beschreiber = flags & 0x0008 != 0;
        let kopf_null = l_crc == 0 && l_gepackt == 0 && l_groesse == 0;
        if !(beschreiber && kopf_null) && (l_crc != crc || l_gepackt != gepackt || l_groesse != groesse) {
            return Err(kaputt(tr!("{a}: Dateikopf widerspricht dem Inhaltsverzeichnis (Prüfsumme/Größe)", a = name)));
        }
        if data.get(kopf + 30..kopf + 30 + lnl) != Some(name_b) {
            return Err(kaputt(tr!("{a}: Name im Dateikopf weicht ab", a = name)));
        }
        let start = kopf + 30 + lnl + lxl;
        let daten_ende = start.checked_add(groesse).filter(|&e| e <= cd_start);
        let Some(daten_ende) = daten_ende else {
            return Err(kaputt(tr!("{a}: Daten abgeschnitten", a = name)));
        };
        // Datenbeschreiber (12 bzw. 16 Byte) gehört noch zum Eintrag
        let belegt_bis = if beschreiber {
            let mit_sig = u32_at(daten_ende).ok() == Some(0x0807_4b50);
            let e = daten_ende + if mit_sig { 16 } else { 12 };
            let d = if mit_sig { daten_ende + 4 } else { daten_ende };
            if e > cd_start || u32_at(d)? != crc || u32_at(d + 4)? as usize != gepackt || u32_at(d + 8)? as usize != groesse {
                return Err(kaputt(tr!("{a}: Datenbeschreiber widerspricht dem Inhaltsverzeichnis", a = name)));
            }
            e
        } else {
            daten_ende
        };
        if crc32(&data[start..daten_ende]) != crc {
            return Err(kaputt(tr!("{a}: Prüfsumme stimmt nicht — Inhalt verändert oder beschädigt", a = name)));
        }
        bereiche.push((kopf, belegt_bis, name.clone()));
        out.push(Eintrag { name, start, laenge: groesse });
    }
    if o != eocd {
        return Err(kaputt(tr!("Größe des Inhaltsverzeichnisses stimmt nicht")));
    }
    bereiche.sort();
    for w in bereiche.windows(2) {
        if w[1].0 < w[0].1 {
            return Err(kaputt(tr!("{a} und {b} überlappen sich", a = w[0].2, b = w[1].2)));
        }
    }
    Ok(out)
}

/// Ein (mit [`zip_dir`]) erzeugtes ZIP nach `dest` entpacken. Unterstützt nur
/// „stored“ (ohne Kompression) — genau das, was dieses Modul schreibt.
/// Die Datei wird zuerst ganz geprüft ([`pruefen`]); ist sie beschädigt, wird
/// **nichts** geschrieben. Gibt die geschriebenen relativen Pfade zurück.
/// `ueberschreiben=false` bricht ab, wenn eine Zieldatei schon existiert.
pub fn unzip_to(zip: &Path, dest: &Path, ueberschreiben: bool) -> Result<Vec<String>> {
    let data = std::fs::read(zip).with_context(|| format!("Lesen: {}", zip.display()))?;
    let eintraege = pruefen(&data)?;
    // vorab: nichts Vorhandenes überschreiben (sonst bliebe ein halber Stand)
    if !ueberschreiben {
        for e in &eintraege {
            if let Some(ziel) = ziel_sicher(dest, &e.name).filter(|z| z.exists() && !e.name.ends_with('/')) {
                anyhow::bail!(tr!("Gibt es schon: {a} (mit --ueberschreiben erzwingen)", a = ziel.display()));
            }
        }
    }
    let mut geschrieben = Vec::new();
    for e in eintraege {
        if e.name.ends_with('/') {
            continue; // Ordner-Eintrag
        }
        if let Some(ziel) = ziel_sicher(dest, &e.name) {
            if let Some(p) = ziel.parent() {
                std::fs::create_dir_all(p).with_context(|| crate::tr!("Ordner anlegen: {a}", a = p.display()))?;
            }
            std::fs::write(&ziel, &data[e.start..e.start + e.laenge]).with_context(|| format!("Schreiben: {}", ziel.display()))?;
            geschrieben.push(e.name);
        }
    }
    Ok(geschrieben)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn zip_roundtrip_with_unzip_tool() {
        let base = std::env::temp_dir().join(format!("vag-zip-{}", std::process::id()));
        let src = base.join("src");
        std::fs::create_dir_all(src.join("berichte")).unwrap();
        std::fs::write(src.join("fahrzeug.toml"), "kennzeichen = \"B XY 123\"\n").unwrap();
        std::fs::write(src.join("berichte/fehler.txt"), "Größe ü").unwrap();
        let out = base.join("a.zip");
        assert_eq!(zip_dir(&src, &out, "WVW").unwrap(), 2);
        // Gegenprobe mit python3 (falls vorhanden; unter Windows ist „python3“
        // oft nur ein Platzhalter, der mit Fehler endet — dort überspringen)
        let probe = if cfg!(unix) {
            std::process::Command::new("python3")
                .args(["-c", "import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print(sorted(z.namelist()))", out.to_str().unwrap()])
                .output()
                .ok()
        } else {
            None
        };
        if let Some(o) = probe {
            let txt = String::from_utf8_lossy(&o.stdout);
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert!(txt.contains("WVW/berichte/fehler.txt"), "{txt}");
        }
        // eigener Entpacker: Inhalt muss exakt zurückkommen
        let dest = base.join("out");
        let files = unzip_to(&out, &dest, false).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read_to_string(dest.join("WVW/fahrzeug.toml")).unwrap(), "kennzeichen = \"B XY 123\"\n");
        assert_eq!(std::fs::read_to_string(dest.join("WVW/berichte/fehler.txt")).unwrap(), "Größe ü");
        // ohne --ueberschreiben: zweiter Lauf bricht ab
        assert!(unzip_to(&out, &dest, false).is_err());
        assert!(unzip_to(&out, &dest, true).is_ok());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn beschaedigtes_zip_wird_vor_dem_entpacken_abgelehnt() {
        let base = std::env::temp_dir().join(format!("vag-zip-kaputt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.toml"), "a = 1\n").unwrap();
        std::fs::write(src.join("b.toml"), "b = 2\n").unwrap();
        let gut = base.join("gut.zip");
        zip_dir(&src, &gut, "X").unwrap();
        let roh = std::fs::read(&gut).unwrap();
        let fall = |name: &str, d: Vec<u8>, erwartet: &str| {
            let p = base.join(name);
            std::fs::write(&p, d).unwrap();
            let dest = base.join(format!("aus-{name}"));
            let e = unzip_to(&p, &dest, false).unwrap_err().to_string();
            assert!(e.contains("beschädigt") && e.contains(erwartet), "{name}: {e}");
            assert!(!dest.exists(), "{name}: nichts entpackt");
        };
        // ein Byte im Inhalt der zweiten Datei verändert → Prüfsumme
        let mut d = roh.clone();
        let pos = roh.windows(5).position(|w| w == b"b = 2").unwrap();
        d[pos + 4] = b'3';
        fall("crc.zip", d, "Prüfsumme");
        // abgeschnitten (z. B. Stick zu früh abgezogen) → Inhaltsverzeichnis fehlt
        fall("kurz.zip", roh[..roh.len() - 30].to_vec(), "Inhaltsverzeichnis");
        // Größe im Inhaltsverzeichnis verändert
        let mut d = roh.clone();
        let cd = roh.windows(4).position(|w| w == [0x50, 0x4b, 0x01, 0x02]).unwrap();
        d[cd + 24] ^= 0x01;
        fall("groesse.zip", d, "Größen");
        // ein fremdes, mit python erzeugtes ZIP („stored“) geht weiter
        if cfg!(unix)
            && std::process::Command::new("python3")
            .args(["-c", "import sys,zipfile; z=zipfile.ZipFile(sys.argv[1],'w',zipfile.ZIP_STORED); z.writestr('P/x.txt','hallo'); z.close()", base.join("py.zip").to_str().unwrap()])
            .status()
            .is_ok_and(|s| s.success())
        {
            let n = unzip_to(&base.join("py.zip"), &base.join("py"), false).unwrap();
            assert_eq!(n, vec!["P/x.txt".to_string()]);
        }
        let _ = std::fs::remove_dir_all(base);
    }

    /// Lokaler Kopf + Daten und Eintrag im Inhaltsverzeichnis von Hand (für Fehlerfälle).
    fn lokal(name: &str, inhalt: &[u8], methode: u16, flags: u16, crc: u32) -> Vec<u8> {
        let mut h = Vec::new();
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&flags.to_le_bytes());
        h.extend_from_slice(&methode.to_le_bytes());
        h.extend_from_slice(&[0; 4]);
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
        h.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        h.extend_from_slice(inhalt);
        h
    }

    fn zentral(name: &str, inhalt: &[u8], offset: u32) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&[0; 4]);
        c.extend_from_slice(&crc32(inhalt).to_le_bytes());
        c.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
        c.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
        c.extend_from_slice(&(name.len() as u16).to_le_bytes());
        c.extend_from_slice(&[0; 12]);
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name.as_bytes());
        c
    }

    fn mit_ende(mut lokal: Vec<u8>, zentral: Vec<u8>, n: u16) -> Vec<u8> {
        let start = lokal.len() as u32;
        lokal.extend_from_slice(&zentral);
        lokal.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        lokal.extend_from_slice(&[0; 4]);
        lokal.extend_from_slice(&n.to_le_bytes());
        lokal.extend_from_slice(&n.to_le_bytes());
        lokal.extend_from_slice(&(zentral.len() as u32).to_le_bytes());
        lokal.extend_from_slice(&start.to_le_bytes());
        lokal.extend_from_slice(&0u16.to_le_bytes());
        lokal
    }

    #[test]
    fn widersprueche_zwischen_kopf_und_inhaltsverzeichnis_werden_abgelehnt() {
        let a = b"a = 1\n";
        let ok = mit_ende(lokal("X/a.toml", a, 0, 0, crc32(a)), zentral("X/a.toml", a, 0), 1);
        assert_eq!(pruefen(&ok).unwrap().len(), 1, "Gegenprobe: von Hand gebaut ist gültig");
        let fehler = |d: Vec<u8>| format!("{:#}", pruefen(&d).err().expect("muss abgelehnt werden"));
        // lokaler Kopf: andere Methode, anderes Flag, andere Prüfsumme
        let e = fehler(mit_ende(lokal("X/a.toml", a, 8, 0, crc32(a)), zentral("X/a.toml", a, 0), 1));
        assert!(e.contains("Methode"), "{e}");
        let e = fehler(mit_ende(lokal("X/a.toml", a, 0, 0x0001, crc32(a)), zentral("X/a.toml", a, 0), 1));
        assert!(e.contains("Flags"), "{e}");
        let e = fehler(mit_ende(lokal("X/a.toml", a, 0, 0, 0x1234_5678), zentral("X/a.toml", a, 0), 1));
        assert!(e.contains("Prüfsumme/Größe"), "{e}");
        // ineinander verschachtelt: die Daten von A enthalten einen gültigen Eintrag B
        let b = b"b = 2\n";
        let innen = lokal("X/b.toml", b, 0, 0, crc32(b));
        let aussen = lokal("X/a.toml", &innen, 0, 0, crc32(&innen));
        let off_b = (30 + "X/a.toml".len()) as u32;
        let z = [zentral("X/a.toml", &innen, 0), zentral("X/b.toml", b, off_b)].concat();
        let e = fehler(mit_ende(aussen, z, 2));
        assert!(e.contains("überlappen"), "{e}");
        // Anzahl im Ende widersprüchlich; Müll hinter dem Ende
        let mut d = ok.clone();
        let n = d.len();
        d[n - 14] = 2; // Einträge auf diesem Teil ≠ gesamt
        assert!(fehler(d).contains("Anzahl"));
        let mut d = ok.clone();
        d.extend_from_slice(b"Muell");
        assert!(fehler(d).contains("Inhaltsverzeichnis"));
    }

    #[test]
    fn gueltige_fremde_zips_mit_datenbeschreiber_gehen() {
        // python schreibt in einen Datenstrom: Bit 3, Prüfsumme/Größen im Datenbeschreiber
        if !cfg!(unix) {
            return;
        }
        let Ok(o) = std::process::Command::new("python3")
            .args(["-c", "import sys,zipfile; z=zipfile.ZipFile(sys.stdout.buffer,'w',zipfile.ZIP_STORED); z.writestr('P/x.txt','hallo'); z.writestr('P/y.txt','welt'); z.close()"])
            .output()
        else {
            return;
        };
        if !o.status.success() {
            return;
        }
        let e = pruefen(&o.stdout).unwrap();
        assert_eq!(e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["P/x.txt", "P/y.txt"]);
        assert_eq!(&o.stdout[e[1].start..e[1].start + e[1].laenge], b"welt");
        // Datenbeschreiber verfälscht → abgelehnt
        let mut d = o.stdout.clone();
        let pos = d.windows(4).position(|w| w == [0x50, 0x4b, 0x07, 0x08]).expect("Datenbeschreiber");
        d[pos + 8] ^= 0x01;
        assert!(pruefen(&d).is_err());
    }

    #[test]
    fn unzip_wehrt_pfad_ausbruch_ab() {
        let dest = std::env::temp_dir().join(format!("vag-unzip-{}", std::process::id()));
        assert_eq!(ziel_sicher(&dest, "../../etc/passwd"), None);
        assert_eq!(ziel_sicher(&dest, "a/../../b"), None);
        assert_eq!(ziel_sicher(&dest, "WVW/ok.txt"), Some(dest.join("WVW/ok.txt")));
    }
}
