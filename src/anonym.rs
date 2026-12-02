//! Anonymisierter Diagnoseexport (Forum, Support): Fahrgestellnummern, Kennzeichen, Notizen,
//! Benutzernamen in Pfaden, Seriennummern/Wegfahrsperren-Nummern, Werkstattdaten und
//! E-Mail-Adressen werden ersetzt. Die Vorschau ([`Ergebnis::vorschau`]) zeigt vorher,
//! was ersetzt wird. Teilenummern, Fehlercodes, Messwerte und km bleiben — die braucht
//! man zum Helfen.

use crate::report::ScanReport;
use crate::tr;

/// Was ersetzt wurde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Art {
    Vin,
    Kennzeichen,
    Notiz,
    Seriennummer,
    Werkstatt,
    Pfad,
    EMail,
}

impl Art {
    pub fn text(self) -> String {
        match self {
            Art::Vin => tr!("Fahrgestellnummer"),
            Art::Kennzeichen => tr!("Kennzeichen"),
            Art::Notiz => tr!("Notiz"),
            Art::Seriennummer => tr!("Seriennummer/Wegfahrsperre"),
            Art::Werkstatt => tr!("Werkstattdaten"),
            Art::Pfad => tr!("Benutzername im Pfad"),
            Art::EMail => tr!("E-Mail-Adresse"),
        }
    }
}

/// Ein ersetzter Wert mit Ersatz und Anzahl der Stellen.
#[derive(Debug, Clone, PartialEq)]
pub struct Fund {
    pub art: Art,
    pub original: String,
    pub ersatz: String,
    pub anzahl: usize,
}

/// Anonymisierter Text und was ersetzt wurde.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ergebnis {
    pub text: String,
    pub funde: Vec<Fund>,
    /// Was stehen bleibt, aber privat sein könnte (z. B. eine Fahrzeug-Bezeichnung mit Namen)
    pub pruefen: Vec<String>,
}

impl Ergebnis {
    /// Vorschau: je Fund eine Zeile „Art: Original → Ersatz (n×)“. Nur zum Ansehen hier —
    /// enthält die Originale, gehört also nicht in den Export.
    pub fn vorschau(&self) -> Vec<String> {
        let mut z = if self.funde.is_empty() {
            vec![tr!("Nichts gefunden, was ersetzt werden müsste.")]
        } else {
            let mut f = self.funde.clone();
            f.sort_by(|a, b| a.art.cmp(&b.art).then(a.original.cmp(&b.original)));
            f.iter().map(|f| format!("{}: {} → {} ({}×)", f.art.text(), kurz(&f.original), f.ersatz, f.anzahl)).collect()
        };
        z.extend(self.pruefen.iter().map(|p| tr!("Bleibt stehen, bitte prüfen: {a}", a = p)));
        z
    }
}

/// Lange Notizen in der Vorschau kürzen.
fn kurz(s: &str) -> String {
    let s = s.replace('\n', " ⏎ ");
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s
    }
}

/// Bekannte private Werte (aus allen Fahrzeugen, Firmenkopf und Benutzerkonto).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bekannt {
    pub vins: Vec<String>,
    pub kennzeichen: Vec<String>,
    pub notizen: Vec<String>,
    pub werkstatt: Vec<String>,
    /// Heimatordner (wird zu „~“)
    pub heim: Option<String>,
}

/// Alles, was hier als privat bekannt ist: Fahrzeuge (VIN, Kennzeichen, Ordner, Notiz),
/// Firmenkopf und Heimatordner.
pub fn bekannt() -> Bekannt {
    let mut b = Bekannt::default();
    for v in crate::vehicle::list() {
        b.vins.push(v.vin.clone());
        b.kennzeichen.push(v.kennzeichen.clone());
        b.notizen.push(v.notiz.clone());
    }
    let f = crate::firmenkopf::laden();
    b.werkstatt.extend([f.name, f.telefon, f.email, f.zusatz, f.werkstattcode]);
    b.werkstatt.extend(f.adresse.lines().map(str::to_string));
    b.heim = std::env::var("HOME").ok().or_else(|| std::env::var("USERPROFILE").ok()).filter(|h| h.len() > 3);
    b
}

/// Einen Scan anonymisieren (als Text wie `report`). Kennzeichen, VINs und Notizen des Scans
/// kommen zu den bekannten Werten dazu.
pub fn scan(r: &ScanReport, b: &Bekannt) -> Ergebnis {
    let mut b = b.clone();
    b.kennzeichen.push(r.kennzeichen.clone());
    b.vins.extend(r.vin.clone());
    b.vins.extend(r.modules.iter().filter_map(|m| m.vin.clone()));
    b.notizen.push(r.note.clone());
    b.notizen.push(r.reparatur.clone());
    let mut e = text(&r.to_text(), &b);
    // Die Bezeichnung nennt meist das Modell (hilfreich), manchmal aber auch einen Namen
    if !r.fahrzeug.trim().is_empty() && e.text.contains(r.fahrzeug.trim()) {
        e.pruefen.push(tr!("Fahrzeug-Bezeichnung „{a}“", a = r.fahrzeug.trim()));
    }
    e
}

/// Textdatei (auch ein Eintrag aus der Datenablage) anonymisieren. PDFs, ZIPs und andere
/// Binärdateien werden abgelehnt — die lassen sich nicht sicher bereinigen.
pub fn datei(p: &std::path::Path, b: &Bekannt) -> anyhow::Result<Ergebnis> {
    let roh = if crate::ablage::ist_daten(p) { crate::ablage::lesen(p)?.into_bytes() } else { std::fs::read(p)? };
    if roh.contains(&0) || roh.starts_with(b"%PDF") || roh.starts_with(b"PK") {
        anyhow::bail!(tr!(
            "{a} ist keine Textdatei. Bitte einen Text-Bericht, ein Protokoll oder eine CSV-Datei wählen (PDFs lassen sich nicht sicher bereinigen).",
            a = p.display()
        ));
    }
    Ok(text(&String::from_utf8_lossy(&roh), b))
}

/// Beliebigen Text anonymisieren (Protokoll, Bericht, CSV …).
pub fn text(t: &str, b: &Bekannt) -> Ergebnis {
    let mut s = Sammler::default();
    let mut t = t.replace("\r\n", "\n");

    // 1. Notizen und Werkstattdaten: wörtlich (ganze Notiz und jede längere Zeile davon)
    let mut notizen: Vec<String> = Vec::new();
    for n in &b.notizen {
        let n = n.trim();
        if n.chars().count() >= 4 {
            notizen.push(n.to_string());
        }
        notizen.extend(n.lines().map(str::trim).filter(|z| z.chars().count() >= 6).map(str::to_string));
    }
    notizen.sort_by_key(|n| std::cmp::Reverse(n.len()));
    notizen.dedup();
    for n in &notizen {
        t = woertlich(&t, n, &tr!("<Notiz>"), Art::Notiz, &mut s);
    }
    let mut werkstatt: Vec<String> = b.werkstatt.iter().map(|w| w.trim().to_string()).filter(|w| w.chars().count() >= 4).collect();
    werkstatt.sort_by_key(|w| std::cmp::Reverse(w.len()));
    werkstatt.dedup();
    for w in &werkstatt {
        t = woertlich(&t, w, &tr!("<Werkstatt>"), Art::Werkstatt, &mut s);
    }

    // 2. Werte hinter Beschriftungen
    for (label, art, ersatz) in [
        ("Seriennummer", Art::Seriennummer, &tr!("<Seriennummer>")),
        ("Serial number", Art::Seriennummer, &tr!("<Seriennummer>")),
        ("Wegfahrsperren-ID", Art::Seriennummer, &tr!("<Seriennummer>")),
        ("Immobilizer ID", Art::Seriennummer, &tr!("<Seriennummer>")),
        ("WFS-ID", Art::Seriennummer, &tr!("<Seriennummer>")),
        ("Werkstattcode", Art::Werkstatt, &tr!("<Werkstattcode>")),
        ("Betriebsnummer", Art::Werkstatt, &tr!("<Werkstattcode>")),
        ("Workshop code", Art::Werkstatt, &tr!("<Werkstattcode>")),
    ] {
        t = beschriftet(&t, label, ersatz, art, &mut s);
    }

    // 3. Fahrgestellnummern: bekannte auch als Hex-Bytes (Rohdaten in Protokollen)
    for v in b.vins.iter().map(|v| v.trim().to_ascii_uppercase()).filter(|v| ist_vin(v)) {
        let ersatz = vin_ersatz(&v);
        let hex: Vec<String> = v.bytes().map(|c| format!("{c:02X}")).collect();
        for form in [hex.join(" "), hex.join(" ").to_lowercase(), hex.join(""), hex.join("").to_lowercase()] {
            t = woertlich(&t, &form, &tr!("<{a} als Hex>", a = ersatz), Art::Vin, &mut s);
        }
    }
    t = muster(&t, 17, ist_vin, |v| vin_ersatz(&v.to_ascii_uppercase()), Art::Vin, &mut s);

    // 4. Wegfahrsperren-Nummern wie „VWZ9Z9X0001234“ (…Z + 11 Zeichen)
    t = muster(&t, 14, ist_wfs, |w| format!("{}***********", &w[..3]), Art::Seriennummer, &mut s);

    // 5. Kennzeichen, auch mit anderen Trennzeichen („M AB 123“, „M-AB-123“, „MAB123“)
    let mut kz: Vec<String> = b.kennzeichen.iter().map(|k| k.trim().to_string()).filter(|k| k.chars().filter(|c| c.is_alphanumeric()).count() >= 3).collect();
    kz.sort_by_key(|k| std::cmp::Reverse(k.len()));
    kz.dedup();
    for k in &kz {
        t = kennzeichen(&t, k, &mut s);
    }

    // 6. Benutzername in Pfaden, E-Mail-Adressen
    if let Some(h) = &b.heim {
        t = woertlich(&t, h.trim_end_matches(['/', '\\']), "~", Art::Pfad, &mut s);
    }
    for start in ["/home/", "/media/", "/run/media/", "/Users/", "\\Users\\", "\\users\\"] {
        t = pfad_nutzer(&t, start, &mut s);
    }
    t = emails(&t, &mut s);

    Ergebnis { text: t, funde: s.funde, pruefen: Vec::new() }
}

#[derive(Default)]
struct Sammler {
    funde: Vec<Fund>,
}

impl Sammler {
    fn merken(&mut self, art: Art, original: &str, ersatz: &str) {
        match self.funde.iter_mut().find(|f| f.art == art && f.original == original) {
            Some(f) => f.anzahl += 1,
            None => self.funde.push(Fund { art, original: original.to_string(), ersatz: ersatz.to_string(), anzahl: 1 }),
        }
    }
}

fn wortzeichen(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// Alle Stellen ersetzen, an denen `finde(rest)` eine Länge (in Bytes) und einen Ersatz liefert.
/// `rest` beginnt an einer Zeichengrenze; vor der Stelle steht kein Wortzeichen.
fn ersetzen(t: &str, art: Art, s: &mut Sammler, mut finde: impl FnMut(&str) -> Option<(usize, String)>) -> String {
    let mut aus = String::with_capacity(t.len());
    let mut i = 0;
    let mut vorher: Option<char> = None;
    while i < t.len() {
        let rest = &t[i..];
        if !wortzeichen(vorher) {
            if let Some((n, ersatz)) = finde(rest) {
                if n > 0 && !wortzeichen(rest[n..].chars().next()) {
                    s.merken(art, &rest[..n], &ersatz);
                    aus.push_str(&ersatz);
                    vorher = rest[..n].chars().last();
                    i += n;
                    continue;
                }
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        aus.push(c);
        vorher = Some(c);
        i += c.len_utf8();
    }
    aus
}

fn woertlich(t: &str, muster: &str, ersatz: &str, art: Art, s: &mut Sammler) -> String {
    if muster.is_empty() || !t.contains(muster) {
        return t.to_string();
    }
    // Wortgrenze nur prüfen, wo das Muster selbst mit einem Wortzeichen beginnt/endet
    let mut aus = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(p) = rest.find(muster) {
        let vor = rest[..p].chars().last().or_else(|| aus.chars().last());
        let nach = rest[p + muster.len()..].chars().next();
        let grenze_vorn = !wortzeichen(muster.chars().next()) || !wortzeichen(vor);
        let grenze_hinten = !wortzeichen(muster.chars().last()) || !wortzeichen(nach);
        aus.push_str(&rest[..p]);
        if grenze_vorn && grenze_hinten {
            s.merken(art, muster, ersatz);
            aus.push_str(ersatz);
        } else {
            aus.push_str(muster);
        }
        rest = &rest[p + muster.len()..];
    }
    aus.push_str(rest);
    aus
}

/// Feste Länge aus ASCII-Buchstaben/Ziffern, geprüft mit `ok`.
fn muster(t: &str, laenge: usize, ok: fn(&str) -> bool, ersatz: impl Fn(&str) -> String, art: Art, s: &mut Sammler) -> String {
    ersetzen(t, art, s, |rest| {
        let w = rest.get(..laenge)?;
        (w.bytes().all(|c| c.is_ascii_alphanumeric()) && ok(w)).then(|| (laenge, ersatz(w)))
    })
}

/// 17 Zeichen ohne I, O, Q, mit Buchstaben und Ziffern.
fn ist_vin(v: &str) -> bool {
    v.len() == 17
        && v.bytes().all(|c| c.is_ascii_digit() || (c.is_ascii_uppercase() && !matches!(c, b'I' | b'O' | b'Q')))
        && v.bytes().any(|c| c.is_ascii_digit())
        && v.bytes().filter(u8::is_ascii_uppercase).count() >= 3
}

/// Hersteller, Modell, Baujahr und Werk bleiben (Stellen 1–11), die laufende Nummer nicht.
fn vin_ersatz(v: &str) -> String {
    format!("{}******", &v[..11])
}

/// Wegfahrsperren-Nummer: zwei Großbuchstaben + „Z“ + 11 Zeichen mit mindestens 4 Ziffern.
fn ist_wfs(w: &str) -> bool {
    let b = w.as_bytes();
    w.len() == 14
        && b[0].is_ascii_uppercase()
        && b[1].is_ascii_uppercase()
        && b[2] == b'Z'
        && b[3..].iter().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && b[3..].iter().filter(|c| c.is_ascii_digit()).count() >= 4
}

/// „Seriennummer: XYZ“ → „Seriennummer: <Seriennummer>“ (bis Zeilenende, „|“ oder „;“).
fn beschriftet(t: &str, label: &str, ersatz: &str, art: Art, s: &mut Sammler) -> String {
    let mut aus = String::with_capacity(t.len());
    let mut rest = t;
    // Beschriftungen sind ASCII: Groß/klein egal, Fundstellen liegen immer auf Zeichengrenzen
    let finde = |h: &str| h.as_bytes().windows(label.len()).position(|w| w.eq_ignore_ascii_case(label.as_bytes()));
    while let Some(p) = finde(rest) {
        let nach = &rest[p + label.len()..];
        let Some(nach_doppelpunkt) = nach.strip_prefix(':').or_else(|| nach.trim_start_matches(' ').strip_prefix(':')) else {
            aus.push_str(&rest[..p + label.len()]);
            rest = nach;
            continue;
        };
        let doppelpunkt = nach.len() - nach_doppelpunkt.len();
        let wert_lang = nach_doppelpunkt.find(['\n', '|', ';', '"']).unwrap_or(nach_doppelpunkt.len());
        let wert = nach_doppelpunkt[..wert_lang].trim();
        aus.push_str(&rest[..p + label.len() + doppelpunkt]);
        if wert.chars().any(|c| c.is_alphanumeric()) && wert != ersatz {
            s.merken(art, wert, ersatz);
            aus.push(' ');
            aus.push_str(ersatz);
            // Leerzeichen am Ende (z. B. vor „|“) erhalten
            let ende = &nach_doppelpunkt[..wert_lang];
            aus.push_str(&ende[ende.trim_end().len()..]);
        } else {
            aus.push_str(&nach_doppelpunkt[..wert_lang]);
        }
        rest = &nach_doppelpunkt[wert_lang..];
    }
    aus.push_str(rest);
    aus
}

/// Kennzeichen: Buchstaben/Ziffern in derselben Reihenfolge, dazwischen beliebig „ “ oder „-“.
/// Kurze Kennzeichen (unter 5 Zeichen) nur wörtlich, damit nichts anderes getroffen wird.
fn kennzeichen(t: &str, k: &str, s: &mut Sammler) -> String {
    let zeichen: Vec<char> = k.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect();
    if zeichen.len() < 5 {
        return woertlich(t, k, &tr!("<Kennzeichen>"), Art::Kennzeichen, s);
    }
    ersetzen(t, Art::Kennzeichen, s, |rest| {
        let mut n = 0;
        let mut it = rest.char_indices().peekable();
        for (j, z) in zeichen.iter().enumerate() {
            if j > 0 {
                while let Some(&(_, c)) = it.peek() {
                    if c == ' ' || c == '-' {
                        it.next();
                    } else {
                        break;
                    }
                }
            }
            let (p, c) = it.next()?;
            if c.to_uppercase().next() != Some(*z) {
                return None;
            }
            n = p + c.len_utf8();
        }
        Some((n, tr!("<Kennzeichen>")))
    })
}

/// „/home/name/…“ → „/home/<Nutzer>/…“ (auch /media, /run/media, C:\Users).
fn pfad_nutzer(t: &str, start: &str, s: &mut Sammler) -> String {
    let mut aus = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(p) = rest.find(start) {
        let nach = &rest[p + start.len()..];
        let n = nach.find(['/', '\\', ' ', '\n', '\t', '"', '\'', ';', '|']).unwrap_or(nach.len());
        let name = &nach[..n];
        aus.push_str(&rest[..p + start.len()]);
        if !name.is_empty() && name != tr!("<Nutzer>") && name != "~" {
            s.merken(Art::Pfad, name, &tr!("<Nutzer>"));
            aus.push_str(&tr!("<Nutzer>"));
        } else {
            aus.push_str(name);
        }
        rest = &nach[n..];
    }
    aus.push_str(rest);
    aus
}

fn emails(t: &str, s: &mut Sammler) -> String {
    let teil = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+');
    ersetzen(t, Art::EMail, s, |rest| {
        let lokal = rest.find(|c: char| !teil(c)).unwrap_or(rest.len());
        if lokal == 0 || !rest[lokal..].starts_with('@') {
            return None;
        }
        let domain = &rest[lokal + 1..];
        let d = domain.find(|c: char| !teil(c)).unwrap_or(domain.len());
        let d = domain[..d].trim_end_matches('.').len();
        (domain[..d].contains('.') && d > 2).then(|| (lokal + 1 + d, tr!("<E-Mail>")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b() -> Bekannt {
        Bekannt {
            vins: vec!["WVWZZZ1KZAW000017".into()],
            kennzeichen: vec!["M AB 123".into(), "K X 1".into()],
            notizen: vec!["Kunde Meier, Tel 0171 555".into()],
            werkstatt: vec!["Autohaus Muster GmbH".into(), "12345".into()],
            heim: Some("/home/erika".into()),
        }
    }

    #[test]
    fn ersetzt_private_werte() {
        let t = "VIN: WVWZZZ1KZAW000017\nKennzeichen: M AB 123, Ordner M-AB-123, auch MAB123\n\
                 Notiz: Kunde Meier, Tel 0171 555\nWerkstatt: Autohaus Muster GmbH\n\
                 Kennung: 1K0907379CD | Seriennummer: VWZ9Z9X0001234 | HW 1K0907379AD\n\
                 Immo VWZ7Z0B1234567 im Text\nanderes Auto: TMBJB7NE5E0123456\n\
                 Rohdaten: 57 56 57 5A 5A 5A 31 4B 5A 41 57 30 30 30 30 31 37\n\
                 Datei /home/erika/ecu/x.pdf, Stick /media/erika/USB, C:\\Users\\Erika\\a.csv\n\
                 Mail an erika.m@example.org.\nK X 1 und KX1 und P0300 MAB1234 bleiben\n";
        let e = text(t, &b());
        let x = &e.text;
        for weg in ["000017", "M AB 123", "M-AB-123", "MAB123\n", "Meier", "Muster", "VWZ9Z9X0001234", "VWZ7Z0B1234567", "0123456", "57 56 57", "erika", "Erika"] {
            assert!(!x.contains(weg), "{weg} noch drin:\n{x}");
        }
        for bleibt in ["1K0907379CD", "HW 1K0907379AD", "WVWZZZ1KZAW******", "TMBJB7NE5E0******", "P0300", "MAB1234", "KX1", "~/ecu/x.pdf", "/media/<Nutzer>/USB", "C:\\Users\\<Nutzer>\\a.csv", "<E-Mail>."] {
            assert!(x.contains(bleibt), "{bleibt} fehlt:\n{x}");
        }
        assert!(x.contains("Seriennummer: <Seriennummer> | HW"), "{x}");
        assert!(x.contains("<Kennzeichen> und KX1"), "kurzes Kennzeichen nur wörtlich: {x}");
        let vin = e.funde.iter().find(|f| f.art == Art::Vin && f.original == "WVWZZZ1KZAW000017").unwrap();
        assert_eq!(vin.anzahl, 1);
        assert!(e.funde.iter().any(|f| f.art == Art::Vin && f.ersatz.contains("als Hex")));
        assert_eq!(e.funde.iter().filter(|f| f.art == Art::Kennzeichen).map(|f| f.anzahl).sum::<usize>(), 4);
        assert!(e.vorschau().iter().any(|z| z.starts_with("Notiz: Kunde Meier")));
        // zweimal anonymisieren ändert nichts mehr
        let zwei = text(x, &b());
        assert_eq!(&zwei.text, x);
        assert!(zwei.funde.is_empty(), "{:?}", zwei.funde);
    }

    #[test]
    fn scan_ohne_private_daten() {
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim::set_modell(crate::sim::Modell::Golf6);
        crate::sim::reset();
        let (be, db) = (crate::transport::Backend::Demo, crate::labels::LabelDb::default());
        let mut r = crate::report::scan(&be, &db, true, |_| {}).unwrap();
        r.kennzeichen = "B XY 99".into();
        r.note = "Kundin ruft zurück".into();
        r.reparatur = "Spule getauscht bei Fa. Beispiel".into();
        let vin = r.vin.clone().unwrap();
        let e = scan(&r, &Bekannt::default());
        assert!(!e.text.contains(&vin) && e.text.contains(&vin[..11]), "{}", e.text);
        for weg in ["B XY 99", "Kundin", "Beispiel"] {
            assert!(!e.text.contains(weg), "{weg}:\n{}", e.text);
        }
        assert!(e.text.contains("P2293"), "Fehlercodes bleiben");
        assert!(e.funde.iter().any(|f| f.art == Art::Kennzeichen));
        r.fahrzeug = "Golf Erika".into();
        let e = scan(&r, &Bekannt::default());
        assert!(e.vorschau().iter().any(|z| z.contains("bitte prüfen") && z.contains("Golf Erika")), "{:?}", e.vorschau());
        crate::sim::reset();
    }
}
