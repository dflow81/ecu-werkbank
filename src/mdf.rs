//! Messwerte als MDF4 (ASAM MDF 4.1, Endung `.mf4`) — das Austauschformat
//! vieler Mess- und Auswerteprogramme. Ohne fremde Bibliothek.
//!
//! Aufbau: Jede Kurve bekommt eine eigene Datengruppe (DG) mit einer
//! Kanalgruppe (CG) aus zwei Kanälen: Zeit in Sekunden (Masterkanal) und
//! Wert, beide als 64-Bit-Gleitkommazahl. So bleiben Kurven mit
//! unterschiedlichen Zeitpunkten (verschiedene Abfragetakte) unverändert.
//! Name und Einheit stehen als Text am Kanal.

use crate::csvlog::Column;

/// Blockkopf (24 Byte) + Verweise + Daten, auf 8 Byte aufgefüllt.
struct Block {
    id: [u8; 4],
    links: Vec<u64>,
    daten: Vec<u8>,
}

impl Block {
    fn new(id: &[u8; 4], links: Vec<u64>, daten: Vec<u8>) -> Self {
        let mut daten = daten;
        while !daten.len().is_multiple_of(8) {
            daten.push(0);
        }
        Self { id: *id, links, daten }
    }

    fn laenge(&self) -> u64 {
        (24 + 8 * self.links.len() + self.daten.len()) as u64
    }

    fn bytes(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(self.laenge() as usize);
        o.extend_from_slice(b"##");
        o.extend_from_slice(&self.id[2..]);
        o.extend_from_slice(&[0; 4]);
        o.extend_from_slice(&self.laenge().to_le_bytes());
        o.extend_from_slice(&(self.links.len() as u64).to_le_bytes());
        for l in &self.links {
            o.extend_from_slice(&l.to_le_bytes());
        }
        o.extend_from_slice(&self.daten);
        o
    }
}

/// Sammelt Blöcke und vergibt ihre Positionen in der Datei.
struct Datei {
    bloecke: Vec<Block>,
    pos: u64,
}

impl Datei {
    /// Block anhängen, Position zurückgeben. Verweise auf später angelegte
    /// Blöcke werden mit [`Datei::verweis`] nachgetragen.
    fn neu(&mut self, b: Block) -> (usize, u64) {
        let p = self.pos;
        self.pos += b.laenge();
        self.bloecke.push(b);
        (self.bloecke.len() - 1, p)
    }

    fn verweis(&mut self, block: usize, nr: usize, ziel: u64) {
        self.bloecke[block].links[nr] = ziel;
    }

    fn text(&mut self, id: &[u8; 4], s: &str) -> u64 {
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        self.neu(Block::new(id, vec![], d)).1
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Kurven als MDF4-Datei (Bytes). `kommentar` steht im Dateikopf (z. B.
/// Fahrzeug und Datum); `start_ns` = Startzeit in ns seit 1970 (UTC).
pub fn schreiben(kurven: &[Column], kommentar: &str, start_ns: u64) -> Vec<u8> {
    let mut f = Datei { bloecke: Vec::new(), pos: 64 };
    // HD: dg_first, fh_first, ch_first, at_first, ev_first, md_comment
    let mut hd_daten = Vec::with_capacity(32);
    hd_daten.extend_from_slice(&start_ns.to_le_bytes());
    hd_daten.extend_from_slice(&0i16.to_le_bytes()); // Zeitzone
    hd_daten.extend_from_slice(&0i16.to_le_bytes()); // Sommerzeit
    hd_daten.extend_from_slice(&[0, 0, 0, 0]); // time_flags (UTC), time_class, flags, reserviert
    hd_daten.extend_from_slice(&0f64.to_le_bytes());
    hd_daten.extend_from_slice(&0f64.to_le_bytes());
    let (hd, _) = f.neu(Block::new(b"##HD", vec![0; 6], hd_daten));
    let hd_md = f.text(b"##MD", &format!("<HDcomment><TX>{}</TX></HDcomment>", xml(kommentar)));
    f.verweis(hd, 5, hd_md);

    // FH (Pflicht): wer die Datei geschrieben hat
    let mut fh_daten = start_ns.to_le_bytes().to_vec();
    fh_daten.extend_from_slice(&[0; 8]);
    let (fh, fh_pos) = f.neu(Block::new(b"##FH", vec![0; 2], fh_daten));
    f.verweis(hd, 1, fh_pos);
    let fh_md = f.text(
        b"##MD",
        &format!(
            "<FHcomment><TX>{}</TX><tool_id>ECUWerkbank</tool_id><tool_vendor>ECUWerkbank</tool_vendor><tool_version>{}</tool_version></FHcomment>",
            xml(&crate::tr!("Messwert-Aufzeichnung")),
            env!("CARGO_PKG_VERSION")
        ),
    );
    f.verweis(fh, 1, fh_md);

    let mut letzte_dg: Option<usize> = None;
    for k in kurven.iter().filter(|k| !k.points.is_empty()) {
        // DG: dg_next, cg_first, data, md_comment
        let (dg, dg_pos) = f.neu(Block::new(b"##DG", vec![0; 4], vec![0; 8]));
        match letzte_dg {
            Some(v) => f.verweis(v, 0, dg_pos),
            None => f.verweis(hd, 0, dg_pos),
        }
        letzte_dg = Some(dg);
        // CG: cg_next, cn_first, tx_acq_name, si_acq_source, sr_first, md_comment
        let mut cg_daten = Vec::with_capacity(32);
        cg_daten.extend_from_slice(&0u64.to_le_bytes()); // record_id
        cg_daten.extend_from_slice(&(k.points.len() as u64).to_le_bytes()); // cycle_count
        cg_daten.extend_from_slice(&0u16.to_le_bytes()); // flags
        cg_daten.extend_from_slice(&u16::from(b'.').to_le_bytes()); // path_separator
        cg_daten.extend_from_slice(&[0; 4]);
        cg_daten.extend_from_slice(&16u32.to_le_bytes()); // data_bytes
        cg_daten.extend_from_slice(&0u32.to_le_bytes()); // inval_bytes
        let (cg, cg_pos) = f.neu(Block::new(b"##CG", vec![0; 6], cg_daten));
        f.verweis(dg, 1, cg_pos);
        let cg_name = f.text(b"##TX", &k.name);
        f.verweis(cg, 2, cg_name);
        // zwei Kanäle: Zeit (Master) und Wert
        let mut vorher: Option<usize> = None;
        for (nr, (name, einheit, master)) in [("t".to_string(), "s".to_string(), true), (k.name.clone(), k.unit.clone(), false)].into_iter().enumerate() {
            let mut cn = Vec::with_capacity(72);
            cn.push(if master { 2 } else { 0 }); // cn_type: 2 = Master
            cn.push(if master { 1 } else { 0 }); // sync_type: 1 = Zeit
            cn.push(4); // data_type: Gleitkomma, Little Endian
            cn.push(0); // bit_offset
            cn.extend_from_slice(&(nr as u32 * 8).to_le_bytes()); // byte_offset
            cn.extend_from_slice(&64u32.to_le_bytes()); // bit_count
            cn.extend_from_slice(&0u32.to_le_bytes()); // flags
            cn.extend_from_slice(&0u32.to_le_bytes()); // inval_bit_pos
            cn.extend_from_slice(&[0, 0]); // precision, reserviert
            cn.extend_from_slice(&0u16.to_le_bytes()); // attachment_count
            cn.extend_from_slice(&[0; 48]); // Wert- und Grenzbereiche (ungenutzt)
            // CN: cn_next, composition, tx_name, si_source, cc_conversion, data, md_unit, md_comment
            let (c, c_pos) = f.neu(Block::new(b"##CN", vec![0; 8], cn));
            match vorher {
                Some(v) => f.verweis(v, 0, c_pos),
                None => f.verweis(cg, 1, c_pos),
            }
            vorher = Some(c);
            let n = f.text(b"##TX", &name);
            f.verweis(c, 2, n);
            if !einheit.is_empty() {
                let e = f.text(b"##TX", &einheit);
                f.verweis(c, 6, e);
            }
        }
        // DT: Datensätze (Zeit, Wert)
        let mut dt = Vec::with_capacity(k.points.len() * 16);
        for [t, v] in &k.points {
            dt.extend_from_slice(&t.to_le_bytes());
            dt.extend_from_slice(&v.to_le_bytes());
        }
        let (_, dt_pos) = f.neu(Block::new(b"##DT", vec![], dt));
        f.verweis(dg, 2, dt_pos);
    }

    // ID-Block (64 Byte)
    let mut out = Vec::with_capacity(f.pos as usize);
    out.extend_from_slice(b"MDF     4.10    ECUWerkb");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&410u16.to_le_bytes());
    out.extend_from_slice(&[0; 30]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    debug_assert_eq!(out.len(), 64);
    for b in &f.bloecke {
        out.extend_from_slice(&b.bytes());
    }
    out
}

/// Aktuelle Zeit in ns seit 1970 (für die Startzeit im Dateikopf).
pub fn jetzt_ns() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kurve(name: &str, unit: &str, n: usize) -> Column {
        Column { name: name.into(), unit: unit.into(), points: (0..n).map(|i| [i as f64 * 0.25, i as f64 * 10.0]).collect(), soll: None }
    }

    #[test]
    fn aufbau_stimmt() {
        let d = schreiben(&[kurve("Drehzahl", "1/min", 4), kurve("Leer", "", 0), kurve("Temp & <Öl>", "°C", 2)], "Test", 1_700_000_000_000_000_000);
        assert_eq!(&d[..8], b"MDF     ");
        assert_eq!(&d[8..16], b"4.10    ");
        assert_eq!(u16::from_le_bytes([d[28], d[29]]), 410);
        assert_eq!(&d[64..68], b"##HD");
        assert_eq!(d.len() % 8, 0);
        // alle Blöcke liegen hintereinander und haben gültige Kennungen
        let mut p = 64;
        let mut ids = Vec::new();
        while p < d.len() {
            ids.push(String::from_utf8_lossy(&d[p + 2..p + 4]).to_string());
            let len = u64::from_le_bytes(d[p + 8..p + 16].try_into().unwrap()) as usize;
            assert_eq!(len % 8, 0);
            p += len;
        }
        assert_eq!(p, d.len());
        assert_eq!(ids.iter().filter(|i| *i == "DG").count(), 2, "leere Kurve fällt weg");
        assert_eq!(ids.iter().filter(|i| *i == "CN").count(), 4);
        // Werte als f64 im DT-Block
        let dt = d.windows(4).position(|w| w == b"##DT").unwrap();
        let wert = f64::from_le_bytes(d[dt + 24 + 24..dt + 24 + 32].try_into().unwrap());
        assert_eq!(wert, 10.0, "zweiter Datensatz");
        assert!(String::from_utf8_lossy(&d).contains("Temp &amp; &lt;Öl&gt;") || String::from_utf8_lossy(&d).contains("Temp & <Öl>"));
    }
}
