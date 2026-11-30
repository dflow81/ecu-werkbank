//! Minimaler ZIP-Schreiber (ohne Kompression, „stored“) — für die Sicherung
//! eines Fahrzeugordners. Jedes Entpackprogramm kann die Datei öffnen.

use anyhow::{Context, Result};
use crate::tr;
use std::io::Write;
use std::path::Path;

fn crc32(data: &[u8]) -> u32 {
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

/// ZIP vollständig prüfen, **bevor** etwas entpackt wird: Inhaltsverzeichnis
/// am Ende vorhanden und stimmig, jeder Eintrag mit passendem Kopf, Größe und
/// Prüfsumme (CRC-32), keine doppelten Namen. Nur „stored“ (ohne Kompression).
fn pruefen(data: &[u8]) -> Result<Vec<Eintrag>> {
    let kaputt = |was: String| anyhow::anyhow!(tr!("ZIP beschädigt: {a}", a = was));
    let u16_at = |o: usize| -> Result<u16> { data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| kaputt(crate::trs!("abgeschnitten").into())) };
    let u32_at = |o: usize| -> Result<u32> { data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| kaputt(crate::trs!("abgeschnitten").into())) };
    // Ende des Inhaltsverzeichnisses (EOCD): von hinten suchen (Kommentar ≤ 64 KB)
    let min = data.len().saturating_sub(22 + 0xFFFF);
    let eocd = (min..=data.len().saturating_sub(22)).rev().find(|&o| data.len() >= 22 && u32_at(o).ok() == Some(0x0605_4b50));
    let Some(eocd) = eocd else {
        return Err(kaputt(tr!("das Inhaltsverzeichnis am Ende fehlt — ist die Datei abgeschnitten oder unvollständig kopiert?")));
    };
    let anzahl = u16_at(eocd + 10)? as usize;
    let cd_groesse = u32_at(eocd + 12)? as usize;
    let cd_start = u32_at(eocd + 16)? as usize;
    if cd_start.checked_add(cd_groesse).is_none_or(|e| e > eocd) {
        return Err(kaputt(tr!("Inhaltsverzeichnis liegt außerhalb der Datei")));
    }
    let mut out = Vec::with_capacity(anzahl);
    let mut namen = std::collections::BTreeSet::new();
    let mut o = cd_start;
    for _ in 0..anzahl {
        if u32_at(o)? != 0x0201_4b50 {
            return Err(kaputt(tr!("Eintrag im Inhaltsverzeichnis fehlt oder ist zerstört")));
        }
        let methode = u16_at(o + 10)?;
        let crc = u32_at(o + 16)?;
        let gepackt = u32_at(o + 20)? as usize;
        let groesse = u32_at(o + 24)? as usize;
        let (nl, xl, kl) = (u16_at(o + 28)? as usize, u16_at(o + 30)? as usize, u16_at(o + 32)? as usize);
        let kopf = u32_at(o + 42)? as usize;
        let name_b = data.get(o + 46..o + 46 + nl).ok_or_else(|| kaputt(crate::trs!("abgeschnitten").into()))?;
        let name = String::from_utf8_lossy(name_b).into_owned();
        o += 46 + nl + xl + kl;
        if methode != 0 {
            anyhow::bail!(tr!("ZIP mit Kompression wird nicht unterstützt — bitte „stored“ (z. B. aus akte-zip)."));
        }
        if gepackt != groesse {
            return Err(kaputt(tr!("{a}: Größen passen nicht zusammen", a = name)));
        }
        if !namen.insert(name.clone()) {
            return Err(kaputt(tr!("{a} steht doppelt darin", a = name)));
        }
        // lokaler Kopf muss zum Inhaltsverzeichnis passen
        if u32_at(kopf)? != 0x0403_4b50 {
            return Err(kaputt(tr!("{a}: Dateikopf fehlt", a = name)));
        }
        let (lnl, lxl) = (u16_at(kopf + 26)? as usize, u16_at(kopf + 28)? as usize);
        if data.get(kopf + 30..kopf + 30 + lnl) != Some(name_b) {
            return Err(kaputt(tr!("{a}: Name im Dateikopf weicht ab", a = name)));
        }
        let start = kopf + 30 + lnl + lxl;
        let inhalt = start.checked_add(groesse).and_then(|e| data.get(start..e)).filter(|_| start + groesse <= cd_start);
        let Some(inhalt) = inhalt else {
            return Err(kaputt(tr!("{a}: Daten abgeschnitten", a = name)));
        };
        if crc32(inhalt) != crc {
            return Err(kaputt(tr!("{a}: Prüfsumme stimmt nicht — Inhalt verändert oder beschädigt", a = name)));
        }
        out.push(Eintrag { name, start, laenge: groesse });
    }
    if o != cd_start + cd_groesse {
        return Err(kaputt(tr!("Größe des Inhaltsverzeichnisses stimmt nicht")));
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

    #[test]
    fn unzip_wehrt_pfad_ausbruch_ab() {
        let dest = std::env::temp_dir().join(format!("vag-unzip-{}", std::process::id()));
        assert_eq!(ziel_sicher(&dest, "../../etc/passwd"), None);
        assert_eq!(ziel_sicher(&dest, "a/../../b"), None);
        assert_eq!(ziel_sicher(&dest, "WVW/ok.txt"), Some(dest.join("WVW/ok.txt")));
    }
}
