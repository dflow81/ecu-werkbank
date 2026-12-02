//! Messwerte als CSV protokollieren (z. B. Probefahrt).
//!
//! Format für deutsche Tabellenprogramme: Trennzeichen `;`, Dezimalkomma.
//! Erste Spalte: Zeit in Sekunden seit Aufzeichnungsbeginn.

use crate::tr;
use anyhow::{Context, Result};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct CsvLog {
    w: BufWriter<File>,
    path: PathBuf,
    start: Instant,
    header: Option<Vec<String>>,
    rows: usize,
}

impl CsvLog {
    pub fn create(path: &Path) -> Result<Self> {
        let f = File::create(path).with_context(|| tr!("CSV anlegen: {a}", a = path.display()))?;
        Ok(Self { w: BufWriter::new(f), path: path.to_path_buf(), start: Instant::now(), header: None, rows: 0 })
    }

    /// Eine Zeile schreiben. `cols` = (Spaltenname, Wert). Die Kopfzeile wird
    /// aus der ersten Zeile gebildet.
    pub fn write(&mut self, cols: &[(String, String)]) -> Result<()> {
        let t = self.start.elapsed().as_secs_f64();
        self.write_at(t, cols)
    }

    /// Zeile mit vorgegebener Zeit `t` schreiben (z. B. Scope-Zeitachse).
    ///
    /// Die Spalten stehen nach der ersten Zeile fest. Jeder Wert kommt in die Spalte
    /// mit seinem Namen — auch wenn spätere Zeilen eine andere Reihenfolge haben oder
    /// Spalten fehlen (dann bleibt das Feld leer). Spalten, die erst später dazukommen,
    /// haben keinen Platz in der Kopfzeile und werden nicht geschrieben.
    pub fn write_at(&mut self, t: f64, cols: &[(String, String)]) -> Result<()> {
        if self.header.is_none() {
            let names: Vec<String> = cols.iter().map(|(n, _)| n.clone()).collect();
            let mut line = String::from("Zeit [s]");
            for n in &names {
                line.push(';');
                line.push_str(&escape(n));
            }
            writeln!(self.w, "{line}")?;
            self.header = Some(names);
        }
        let header = self.header.as_ref().expect("Kopfzeile gesetzt");
        let mut line = num(t);
        let mut benutzt = vec![false; cols.len()];
        for name in header {
            // gleicher Name mehrfach: der Reihe nach zuordnen
            let i = cols.iter().enumerate().position(|(i, (n, _))| !benutzt[i] && n == name);
            line.push(';');
            if let Some(i) = i {
                benutzt[i] = true;
                line.push_str(&escape(&cols[i].1));
            }
        }
        writeln!(self.w, "{line}")?;
        // Sofort schreiben: bei Abbruch (Strg-C, Stecker gezogen) bleiben die Daten.
        self.w.flush()?;
        self.rows += 1;
        Ok(())
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Eine Spalte einer CSV-Aufzeichnung.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Column {
    pub name: String,
    pub unit: String,
    /// (Zeit [s], Wert)
    pub points: Vec<[f64; 2]>,
    /// Sollwert-Bereich (für Grenzlinien im PDF)
    pub soll: Option<crate::limits::Range>,
}

/// Name der Textspalte mit Ereignismarkern („Ruckeln“, „Warnlampe“ …) einer Aufzeichnung.
pub const EREIGNIS: &str = "Ereignis";

/// Trennt mehrere Marker in derselben Zeile.
pub const EREIGNIS_TRENNER: &str = " · ";

/// Ein markiertes Ereignis einer Aufzeichnung.
#[derive(Debug, Clone, PartialEq)]
pub struct Ereignis {
    /// Zeit [s] wie die erste Spalte
    pub t: f64,
    pub text: String,
}

/// Ereignismarker über die Tastatur (Terminal-Aufzeichnung): jede eingegebene Zeile ist ein
/// Marker, eine leere Zeile (nur Enter) heißt „Markierung“. None, wenn keine Tastatur da ist.
pub fn marker_von_tastatur() -> Option<std::sync::mpsc::Receiver<String>> {
    use std::io::{BufRead, IsTerminal};
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for zeile in std::io::stdin().lock().lines() {
            let Ok(z) = zeile else { break };
            let t = z.trim();
            let t = if t.is_empty() { tr!("Markierung") } else { t.to_string() };
            if tx.send(t).is_err() {
                break;
            }
        }
    });
    Some(rx)
}

/// Bisher eingegebene Marker abholen und als Spalte [`EREIGNIS`] anhängen.
pub fn marker_anhaengen(cols: &mut Vec<(String, String)>, marker: Option<&std::sync::mpsc::Receiver<String>>) -> Vec<String> {
    let ev: Vec<String> = marker.map(|r| r.try_iter().collect()).unwrap_or_default();
    cols.push((EREIGNIS.to_string(), ev.join(EREIGNIS_TRENNER)));
    ev
}

/// Ereignismarker einer CSV-Aufzeichnung (Spalte [`EREIGNIS`]); leer, wenn es keine gibt.
pub fn read_ereignisse(path: &Path) -> Result<Vec<Ereignis>> {
    let text = std::fs::read_to_string(path).with_context(|| tr!("CSV lesen: {a}", a = path.display()))?;
    Ok(ereignisse(&text))
}

/// Wie [`read_ereignisse`], aus dem Text.
pub fn ereignisse(text: &str) -> Vec<Ereignis> {
    let mut lines = text.lines();
    let Some(header) = lines.next() else { return Vec::new() };
    let sep = if header.contains(';') { ';' } else { ',' };
    let Some(i) = felder(header, sep).iter().position(|n| n.trim() == EREIGNIS) else { return Vec::new() };
    let mut out = Vec::new();
    for line in lines {
        let f = felder(line, sep);
        let t = f.first().map(|x| x.trim()).map(|x| if sep == ';' { x.replace(',', ".") } else { x.to_string() }).and_then(|x| x.parse::<f64>().ok());
        let (Some(t), Some(zelle)) = (t, f.get(i)) else { continue };
        for teil in zelle.split(EREIGNIS_TRENNER).map(str::trim).filter(|x| !x.is_empty()) {
            out.push(Ereignis { t, text: teil.to_string() });
        }
    }
    out
}

/// CSV im ecu-werkbank-Format lesen (erste Spalte Zeit; `;` + Dezimalkomma oder `,` + Punkt).
pub fn read(path: &Path) -> Result<Vec<Column>> {
    let text = std::fs::read_to_string(path).with_context(|| tr!("CSV lesen: {a}", a = path.display()))?;
    parse(&text)
}

pub fn parse(text: &str) -> Result<Vec<Column>> {
    let mut lines = text.lines();
    let header = lines.next().ok_or_else(|| anyhow::anyhow!(tr!("leere Datei")))?;
    let sep = if header.contains(';') { ';' } else { ',' };
    let names = felder(header, sep);
    if names.len() < 2 {
        anyhow::bail!(tr!("keine Messwert-Spalten gefunden"));
    }
    let mut cols: Vec<Column> = names[1..]
        .iter()
        .map(|c| {
            let c = c.trim();
            let (name, unit) = match c.rsplit_once(" [") {
                Some((n, u)) => (n.to_string(), u.trim_end_matches(']').to_string()),
                None => (c.to_string(), String::new()),
            };
            Column { name, unit, points: Vec::new(), soll: None }
        })
        .collect();
    let num = |s: &str| -> Option<f64> {
        let s = s.trim();
        if sep == ';' { s.replace(',', ".").parse().ok() } else { s.parse().ok() }
    };
    for line in lines {
        let f = felder(line, sep);
        let Some(t) = f.first().and_then(|x| num(x)) else { continue };
        for (i, c) in cols.iter_mut().enumerate() {
            if let Some(v) = f.get(i + 1).and_then(|x| num(x)) {
                c.points.push([t, v]);
            }
        }
    }
    cols.retain(|c| !c.points.is_empty());
    if cols.is_empty() {
        anyhow::bail!(tr!("keine Zahlenwerte gefunden"));
    }
    Ok(cols)
}

/// Zahl mit Dezimalkomma, max. 3 Nachkommastellen.
pub fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

/// Eine CSV-Zeile in Felder teilen — mit Anführungszeichen wie [`escape`] sie schreibt
/// (`"a;b"`, `""` für ein Anführungszeichen im Feld).
fn felder(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut f = String::new();
    let mut in_q = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if in_q && it.peek() == Some(&'"') => {
                f.push('"');
                it.next();
            }
            '"' if in_q => in_q = false,
            '"' if f.trim().is_empty() => {
                f.clear();
                in_q = true;
            }
            c if c == sep && !in_q => out.push(std::mem::take(&mut f)),
            c => f.push(c),
        }
    }
    out.push(f);
    out
}

fn escape(s: &str) -> String {
    if s.contains(';') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_number_format() {
        assert_eq!(num(14.1), "14,1");
        assert_eq!(num(800.0), "800");
        assert_eq!(num(-3.25), "-3,25");
    }

    #[test]
    fn writes_header_once() {
        let p = std::env::temp_dir().join(format!("ecu-werkbank-test-{}.csv", std::process::id()));
        let mut log = CsvLog::create(&p).unwrap();
        let row = vec![("Drehzahl [1/min]".to_string(), num(800.0)), ("Text".into(), "a;b".into())];
        log.write(&row).unwrap();
        log.write(&row).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "Zeit [s];Drehzahl [1/min];Text");
        assert!(lines[1].ends_with(";800;\"a;b\""));
        let cols = read(&p).unwrap();
        assert_eq!(cols.len(), 1); // Textspalte hat keine Zahlen
        assert_eq!((cols[0].name.as_str(), cols[0].unit.as_str(), cols[0].points.len()), ("Drehzahl", "1/min", 2));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn ereignisse_lesen() {
        let p = std::env::temp_dir().join(format!("ecu-werkbank-test-ereignis-{}.csv", std::process::id()));
        let mut log = CsvLog::create(&p).unwrap();
        let c = |n: &str, v: &str| (n.to_string(), v.to_string());
        log.write_at(0.0, &[c("Drehzahl [1/min]", "800"), c(EREIGNIS, "")]).unwrap();
        log.write_at(1.5, &[c("Drehzahl [1/min]", "2000"), c(EREIGNIS, &format!("Ruckeln{EREIGNIS_TRENNER}Lastwechsel; stark"))]).unwrap();
        log.write_at(2.0, &[c("Drehzahl [1/min]", "2100"), c(EREIGNIS, "")]).unwrap();
        let cols = read(&p).unwrap();
        let ev = read_ereignisse(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(cols.len(), 1, "Textspalte ist keine Kurve");
        assert_eq!(ev, vec![Ereignis { t: 1.5, text: "Ruckeln".into() }, Ereignis { t: 1.5, text: "Lastwechsel; stark".into() }]);
        assert!(ereignisse("Zeit [s];Drehzahl\n0;800\n").is_empty());
    }

    #[test]
    fn spalten_nach_namen_und_semikolon_im_namen() {
        let p = std::env::temp_dir().join(format!("ecu-werkbank-test-spalten-{}.csv", std::process::id()));
        let mut log = CsvLog::create(&p).unwrap();
        let c = |n: &str, v: &str| (n.to_string(), v.to_string());
        log.write_at(0.0, &[c("Drehzahl [1/min]", "800"), c("Temp; Kühlmittel [°C]", "90")]).unwrap();
        // andere Reihenfolge, dann eine fehlende und eine neue Spalte
        log.write_at(1.0, &[c("Temp; Kühlmittel [°C]", "91"), c("Drehzahl [1/min]", "850")]).unwrap();
        log.write_at(2.0, &[c("Neu", "5"), c("Temp; Kühlmittel [°C]", "92")]).unwrap();
        let cols = read(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(cols.len(), 2);
        assert_eq!((cols[0].name.as_str(), cols[0].points.clone()), ("Drehzahl", vec![[0.0, 800.0], [1.0, 850.0]]));
        assert_eq!((cols[1].name.as_str(), cols[1].unit.as_str()), ("Temp; Kühlmittel", "°C"));
        assert_eq!(cols[1].points, vec![[0.0, 90.0], [1.0, 91.0], [2.0, 92.0]]);
        assert_eq!(felder(r#"a;"b;""c""";d"#, ';'), ["a", "b;\"c\"", "d"]);
    }
}
