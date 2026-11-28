//! Minimaler PDF-Erzeuger (A4, Text, Linien) ohne externe Abhängigkeiten.
//!
//! Nutzt die PDF-Standardschriften Helvetica / Helvetica-Bold mit
//! WinAnsi-Kodierung — die zeigt jeder PDF-Betrachter an, inkl. ä ö ü ß €.
//! Zeichen außerhalb von WinAnsi werden ersetzt.

pub const A4_W: f32 = 595.0;
pub const A4_H: f32 = 842.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Regular,
    Bold,
}

/// Farbe (r, g, b in 0..1).
pub type Rgb = (f32, f32, f32);

/// Standard-Hausfarbe der Berichte (Blau).
pub const STANDARD_AKZENT: Rgb = (0.10, 0.32, 0.55);

/// Farben eines Berichts, abgeleitet aus der Hausfarbe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Farben {
    /// Titelbalken und Überschriften
    pub akzent: Rgb,
    /// Überschriften im Text: die Hausfarbe, bei sehr hellen Farben abgedunkelt
    pub ueberschrift: Rgb,
    /// Schrift im Titelbalken (weiß, bei heller Hausfarbe fast schwarz)
    pub balken_text: Rgb,
    /// zweite, schwächere Schrift im Titelbalken
    pub balken_text2: Rgb,
    /// heller Streifen hinter Tabellenköpfen
    pub hell: Rgb,
}

impl Farben {
    pub fn aus(akzent: Rgb) -> Self {
        let mische = |a: Rgb, b: Rgb, t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let hell_genug = helligkeit(akzent) > 0.55;
        let (balken_text, balken_text2) = if hell_genug { ((0.08, 0.08, 0.08), (0.22, 0.22, 0.22)) } else { ((1.0, 1.0, 1.0), mische(akzent, (1.0, 1.0, 1.0), 0.82)) };
        let ueberschrift = if helligkeit(akzent) > 0.45 { mische(akzent, (0.0, 0.0, 0.0), 0.45) } else { akzent };
        Self { akzent, ueberschrift, balken_text, balken_text2, hell: mische(akzent, (1.0, 1.0, 1.0), 0.90) }
    }
}

/// Wahrgenommene Helligkeit 0..1 (Gewichtung nach ITU-R BT.601).
pub fn helligkeit(c: Rgb) -> f32 {
    0.299 * c.0 + 0.587 * c.1 + 0.114 * c.2
}

/// „#1A5290“ oder „1A5290“ → Farbe.
pub fn farbe_lesen(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let k = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| f32::from(v) / 255.0);
    Some((k(0)?, k(2)?, k(4)?))
}

/// Farbe → „#1A5290“.
pub fn farbe_text(c: Rgb) -> String {
    let k = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", k(c.0), k(c.1), k(c.2))
}

/// Farben für Berichte aus der Hausfarbe im Firmenkopf (sonst Standardblau).
pub fn farben() -> Farben {
    Farben::aus(farbe_lesen(&crate::firmenkopf::laden().farbe).unwrap_or(STANDARD_AKZENT))
}

/// Ein Dokument aus Seiten mit Zeichenbefehlen.
#[derive(Default)]
pub struct Doc {
    pages: Vec<String>,
    /// Seite 1 hat einen farbigen Titelbalken (dort steht der Firmenkopf),
    /// mit dieser Farbe
    banner: Option<Rgb>,
}

/// Höhe des Titelbalkens oben auf Seite 1.
pub const BANNER_H: f32 = 70.0;

impl Doc {
    pub fn new() -> Self {
        Self::default()
    }

    /// Neue leere Seite anhängen; weitere Befehle landen dort.
    pub fn new_page(&mut self) {
        self.pages.push(String::new());
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn cur(&mut self) -> &mut String {
        if self.pages.is_empty() {
            self.pages.push(String::new());
        }
        self.pages.last_mut().expect("Seite vorhanden")
    }

    /// Text an Position (x, y = Grundlinie, Ursprung unten links).
    pub fn text(&mut self, x: f32, y: f32, size: f32, font: Font, s: &str) {
        self.text_on(None, x, y, size, font, s, None);
    }

    /// Text in Grau oder Farbe (r, g, b in 0..1).
    pub fn text_rgb(&mut self, x: f32, y: f32, size: f32, font: Font, s: &str, rgb: (f32, f32, f32)) {
        self.text_on(None, x, y, size, font, s, Some(rgb));
    }

    /// Text auf eine bestimmte Seite (0-basiert), z. B. für Fußzeilen.
    pub fn text_on_page(&mut self, page: usize, x: f32, y: f32, size: f32, font: Font, s: &str) {
        self.text_on(Some(page), x, y, size, font, s, Some((0.4, 0.4, 0.4)));
    }

    #[allow(clippy::too_many_arguments)]
    fn text_on(&mut self, page: Option<usize>, x: f32, y: f32, size: f32, font: Font, s: &str, rgb: Option<(f32, f32, f32)>) {
        let f = if font == Font::Bold { "F2" } else { "F1" };
        let color = rgb.map(|(r, g, b)| format!("{r:.2} {g:.2} {b:.2} rg ")).unwrap_or_else(|| "0 g ".into());
        let op = format!("BT {color}/{f} {size:.1} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", escape(s));
        match page {
            Some(p) => self.pages[p].push_str(&op),
            None => self.cur().push_str(&op),
        }
    }

    /// Linie von (x1,y1) nach (x2,y2).
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, gray: f32) {
        let op = format!("{gray:.2} G {width:.2} w {x1:.1} {y1:.1} m {x2:.1} {y2:.1} l S\n");
        self.cur().push_str(&op);
    }

    /// Linienzug durch die Punkte (für Diagramme).
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, rgb: (f32, f32, f32)) {
        if pts.len() < 2 {
            return;
        }
        let (r, g, b) = rgb;
        let mut op = format!("{r:.3} {g:.3} {b:.3} RG {width:.2} w 1 J 1 j {:.2} {:.2} m", pts[0].0, pts[0].1);
        for (x, y) in &pts[1..] {
            op.push_str(&format!(" {x:.2} {y:.2} l"));
        }
        op.push_str(" S\n");
        self.cur().push_str(&op);
    }

    /// Rechteck-Rahmen.
    pub fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, gray: f32) {
        let op = format!("{gray:.2} G {width:.2} w {x:.1} {y:.1} {w:.1} {h:.1} re S\n");
        self.cur().push_str(&op);
    }

    /// Farbiger Titelbalken oben auf der aktuellen Seite (Seite 1 der Berichte).
    /// Ein eingetragener Firmenkopf erscheint rechts darin.
    pub fn banner(&mut self, rgb: (f32, f32, f32)) {
        self.rect(0.0, A4_H - BANNER_H, A4_W, BANNER_H, rgb);
        if self.pages.len() <= 1 {
            self.banner = Some(rgb);
        }
    }

    /// Titelbalken in der Hausfarbe mit Titel und Unterzeile (Seite 1 der Berichte).
    pub fn titel_balken(&mut self, f: &Farben, titel: &str, unterzeile: &str) {
        self.banner(f.akzent);
        self.text_rgb(50.0, A4_H - 42.0, 20.0, Font::Bold, titel, f.balken_text);
        self.text_rgb(50.0, A4_H - 58.0, 9.0, Font::Regular, unterzeile, f.balken_text2);
    }

    /// Gefülltes Rechteck (x, y = unten links).
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: (f32, f32, f32)) {
        let (r, g, b) = rgb;
        let op = format!("{r:.2} {g:.2} {b:.2} rg {x:.1} {y:.1} {w:.1} {h:.1} re f\n");
        self.cur().push_str(&op);
    }

    /// Fertiges PDF als Bytes; ein eingetragener Firmenkopf steht oben auf jeder Seite.
    pub fn to_bytes(&self, title: &str) -> Vec<u8> {
        self.to_bytes_mit(title, crate::firmenkopf::fuer_pdf().as_ref())
    }

    /// Wie [`Doc::to_bytes`] mit ausdrücklichem Firmenkopf (None = ohne).
    pub fn to_bytes_mit(&self, title: &str, kopf: Option<&crate::firmenkopf::Firmenkopf>) -> Vec<u8> {
        let kopf = kopf.filter(|k| !k.ist_leer());
        let logo = kopf.and_then(|k| k.logo_bild());
        let mit_kopf: Vec<String> = self
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| match kopf {
                Some(k) => format!("{p}{}", kopf_ops(k, logo.as_ref(), if i == 0 { self.banner } else { None })),
                None => p.clone(),
            })
            .collect();
        let pages: Vec<&String> = mit_kopf.iter().collect();
        let n = pages.len().max(1);
        // Objekte: 1 Katalog, 2 Seitenbaum, 3/4 Schriften, 5 Info, dann je Seite: Seite + Inhalt
        let mut objs: Vec<Vec<u8>> = Vec::new();
        objs.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 6 + i * 2)).collect();
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
        objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
        objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
        let mut info = b"<< /Producer (ECUWerkbank) /Title (".to_vec();
        info.extend(latin1_bytes(&escape(title)));
        info.extend(b") >>");
        objs.push(info);
        let empty = String::new();
        // Logo als Bild-Objekt nach den Seiten (eins für alle Seiten), ggf. mit Transparenzmaske
        let bild_nr = 6 + n * 2;
        let xobj = if logo.is_some() { format!(" /XObject << /Logo {bild_nr} 0 R >>") } else { String::new() };
        for i in 0..n {
            let content = pages.get(i).copied().unwrap_or(&empty);
            objs.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {A4_W} {A4_H}] \
                     /Resources << /Font << /F1 3 0 R /F2 4 0 R >>{xobj} >> /Contents {} 0 R >>",
                    7 + i * 2
                )
                .into_bytes(),
            );
            let bytes = latin1_bytes(content);
            let mut stream = format!("<< /Length {} >>\nstream\n", bytes.len()).into_bytes();
            stream.extend_from_slice(&bytes);
            stream.extend_from_slice(b"\nendstream");
            objs.push(stream);
        }
        if let Some(b) = &logo {
            let maske = b.maske.as_ref().map(|_| format!(" /SMask {} 0 R", bild_nr + 1)).unwrap_or_default();
            let mut o = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{} /BitsPerComponent 8 /Filter /{}{maske} /Length {} >>\nstream\n",
                b.breite, b.hoehe, b.farbraum, b.filter, b.daten.len()
            )
            .into_bytes();
            o.extend_from_slice(&b.daten);
            o.extend_from_slice(b"\nendstream");
            objs.push(o);
            if let Some(m) = &b.maske {
                let mut o = format!(
                    "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                    b.breite, b.hoehe, m.len()
                )
                .into_bytes();
                o.extend_from_slice(m);
                o.extend_from_slice(b"\nendstream");
                objs.push(o);
            }
        }

        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(objs.len());
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).into_bytes());
        for off in offsets {
            out.extend(format!("{off:010} 00000 n \n").into_bytes());
        }
        out.extend(
            format!("trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1)
                .into_bytes(),
        );
        out
    }
}

/// Text kürzen, bis er in `breite` passt (mit „…“).
fn passend(s: &str, size: f32, font: Font, breite: f32) -> String {
    if text_width(s, size, font) <= breite {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && text_width(&format!("{t}…"), size, font) > breite {
        t.pop();
    }
    format!("{}…", t.trim_end())
}

/// Zeichenbefehle für den Firmenkopf oben rechts. Auf der Seite mit
/// Titelbalken in Weiß (Logo auf weißem Feld), sonst klein in Grau über dem Inhalt.
fn kopf_ops(k: &crate::firmenkopf::Firmenkopf, logo: Option<&crate::bild::Bild>, banner: Option<Rgb>) -> String {
    let rechts = A4_W - 25.0;
    let mut op = String::new();
    let text = |op: &mut String, x_rechts: f32, y: f32, size: f32, font: Font, s: &str, rgb: (f32, f32, f32)| {
        let x = x_rechts - text_width(s, size, font);
        let f = if font == Font::Bold { "F2" } else { "F1" };
        let (r, g, b) = rgb;
        op.push_str(&format!("BT {r:.2} {g:.2} {b:.2} rg /{f} {size:.1} Tf {x:.1} {y:.1} Td ({}) Tj ET\n", escape(s)));
    };
    let zeilen = k.zeilen();
    if let Some(balken) = banner {
        let farben = Farben::aus(balken);
        // Logo rechts im Balken, höchstens 46 pt hoch / 100 pt breit
        let mut x_text = rechts;
        if let Some(b) = logo {
            let (mut h, mut w) = (46.0f32, 46.0 * b.verhaeltnis());
            if w > 100.0 {
                w = 100.0;
                h = w / b.verhaeltnis();
            }
            let (x, y) = (rechts - w, A4_H - BANNER_H / 2.0 - h / 2.0);
            // weißes Kästchen nur für Logos ohne Transparenz — ein durchsichtiger
            // Hintergrund soll durchsichtig bleiben (Logo direkt auf dem Balken)
            if b.maske.is_none() {
                op.push_str(&format!("1 1 1 rg {:.1} {:.1} {:.1} {:.1} re f\n", x - 4.0, y - 4.0, w + 8.0, h + 8.0));
            }
            op.push_str(&format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Logo Do Q\n"));
            x_text = x - 14.0;
        }
        // Platz bis zum Titel links (Berichtstitel 20 pt enden spätestens bei etwa 270 pt)
        let breite = (x_text - 280.0).max(110.0);
        let mut y = A4_H - 22.0;
        for (i, z) in zeilen.iter().take(4).enumerate() {
            let (size, font, rgb) = if i == 0 { (10.0, Font::Bold, farben.balken_text) } else { (7.5, Font::Regular, farben.balken_text2) };
            text(&mut op, x_text, y, size, font, &passend(z, size, font, breite), rgb);
            y -= if i == 0 { 12.0 } else { 9.5 };
        }
    } else {
        // Folgeseiten: klein oben rechts, Logo höchstens 24 pt hoch
        let mut x_text = rechts;
        if let Some(b) = logo {
            let (mut h, mut w) = (24.0f32, 24.0 * b.verhaeltnis());
            if w > 80.0 {
                w = 80.0;
                h = w / b.verhaeltnis();
            }
            let (x, y) = (rechts - w, A4_H - 14.0 - h);
            op.push_str(&format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Logo Do Q\n"));
            x_text = x - 10.0;
        }
        let breite = x_text - 60.0;
        if let Some(name) = zeilen.first() {
            text(&mut op, x_text, A4_H - 22.0, 8.0, Font::Bold, &passend(name, 8.0, Font::Bold, breite), (0.35, 0.35, 0.35));
        }
        let rest = zeilen.iter().skip(1).cloned().collect::<Vec<_>>().join("  ·  ");
        if !rest.is_empty() {
            text(&mut op, x_text, A4_H - 31.0, 6.5, Font::Regular, &passend(&rest, 6.5, Font::Regular, breite), (0.45, 0.45, 0.45));
        }
    }
    op
}

/// Text → WinAnsi-Bytes, PDF-String-sicher maskiert. Inhaltsströme bestehen
/// aus Bytes; die Seiteninhalte werden als String gesammelt, daher hier als
/// Latin-1-Zeichen zurück in einen String gelegt.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let b: u8 = match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                ch as u8
            }
            ' '..='~' => ch as u8,
            '\u{A0}'..='\u{FF}' => ch as u32 as u8,
            '€' => 0x80,
            '‚' => 0x82,
            '„' => 0x84,
            '…' => 0x85,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '✓' => {
                out.push_str("OK");
                continue;
            }
            '→' => {
                out.push_str("->");
                continue;
            }
            '\t' => b' ',
            _ => b'?',
        };
        // Als Zeichen ≤ U+00FF ablegen; to_bytes schreibt es 1:1 (latin1_bytes).
        out.push(b as char);
    }
    out
}

/// Inhalt besteht nur aus Zeichen ≤ U+00FF (siehe `escape`) → 1 Byte je Zeichen.
fn latin1_bytes(s: &str) -> Vec<u8> {
    s.chars().map(|c| u32::from(c).min(0xFF) as u8).collect()
}

/// Ungefähre Textbreite in Punkt (Helvetica-Metrik, vereinfacht).
pub fn text_width(s: &str, size: f32, font: Font) -> f32 {
    let em: f32 = s
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' | 'I' => 0.28,
            ' ' | 'f' | 't' | 'r' | '(' | ')' | '-' | '/' => 0.33,
            'm' | 'w' | 'M' | 'W' | '@' => 0.85,
            'A'..='Z' | 'Ä' | 'Ö' | 'Ü' => 0.68,
            _ => 0.556,
        })
        .sum();
    em * size * if font == Font::Bold { 1.06 } else { 1.0 }
}

/// Text auf eine Breite umbrechen (an Leerzeichen; zu lange Wörter hart).
pub fn wrap(s: &str, width: f32, size: f32, font: Font) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if text_width(&candidate, size, font) <= width || cur.is_empty() {
            cur = candidate;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}
