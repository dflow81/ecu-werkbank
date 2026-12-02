//! Zwei Fahrten (CSV-Aufzeichnungen) an einem markierten Ereignis ausrichten und
//! übereinanderlegen — z. B. „Ruckeln“ vor und nach der Reparatur.
//!
//! Beide Zeitachsen werden so verschoben, dass das gewählte Ereignis bei t = 0 liegt.

use crate::csvlog::{Column, Ereignis};

/// Erstes Ereignis, dessen Text `suche` enthält (ohne Groß/klein); leere Suche = erstes Ereignis.
pub fn finden<'a>(ev: &'a [Ereignis], suche: &str) -> Option<&'a Ereignis> {
    let s = suche.trim().to_lowercase();
    ev.iter().find(|e| s.is_empty() || e.text.to_lowercase().contains(&s))
}

/// Kurven beider Fahrten, die es in beiden gibt (gleicher Name und Einheit), als Paare
/// „Name (A)“ / „Name (B)“; Zeit relativ zum Ereignis (`ta` bzw. `tb`).
pub fn ueberlagern(a: &[Column], ta: f64, b: &[Column], tb: f64) -> Vec<Column> {
    let schieben = |c: &Column, t: f64, kennung: &str| Column {
        name: format!("{} ({kennung})", c.name),
        unit: c.unit.clone(),
        points: c.points.iter().map(|p| [p[0] - t, p[1]]).collect(),
        soll: c.soll,
    };
    let mut out = Vec::new();
    for ca in a {
        if let Some(cb) = b.iter().find(|cb| cb.name == ca.name && cb.unit == ca.unit) {
            out.push(schieben(ca, ta, "A"));
            out.push(schieben(cb, tb, "B"));
        }
    }
    out
}

/// Ereignisse beider Fahrten auf der gemeinsamen Zeitachse, mit „A:“/„B:“ davor.
pub fn ereignisse_ueberlagern(a: &[Ereignis], ta: f64, b: &[Ereignis], tb: f64) -> Vec<Ereignis> {
    let mut v: Vec<Ereignis> = a
        .iter()
        .map(|e| Ereignis { t: e.t - ta, text: format!("A: {}", e.text) })
        .chain(b.iter().map(|e| Ereignis { t: e.t - tb, text: format!("B: {}", e.text) }))
        .collect();
    v.sort_by(|x, y| x.t.total_cmp(&y.t));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, pts: &[(f64, f64)]) -> Column {
        Column { name: name.into(), unit: "1/min".into(), points: pts.iter().map(|(t, v)| [*t, *v]).collect(), soll: None }
    }

    #[test]
    fn am_ereignis_ausrichten() {
        let ea = vec![Ereignis { t: 3.0, text: "Lastwechsel".into() }, Ereignis { t: 10.0, text: "Ruckeln".into() }];
        let eb = vec![Ereignis { t: 25.0, text: "ruckeln leicht".into() }];
        let ta = finden(&ea, "Ruckeln").unwrap().t;
        let tb = finden(&eb, "Ruckeln").unwrap().t;
        assert_eq!((ta, tb), (10.0, 25.0));
        assert_eq!(finden(&ea, "").unwrap().t, 3.0);
        assert!(finden(&eb, "Warnlampe").is_none());
        let a = vec![col("Drehzahl", &[(9.0, 1000.0), (10.0, 2000.0)]), col("Nur A", &[(0.0, 1.0)])];
        let b = vec![col("Drehzahl", &[(25.0, 1900.0), (26.0, 2500.0)])];
        let u = ueberlagern(&a, ta, &b, tb);
        assert_eq!(u.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Drehzahl (A)", "Drehzahl (B)"]);
        assert_eq!(u[0].points, vec![[-1.0, 1000.0], [0.0, 2000.0]]);
        assert_eq!(u[1].points, vec![[0.0, 1900.0], [1.0, 2500.0]]);
        let e = ereignisse_ueberlagern(&ea, ta, &eb, tb);
        assert_eq!(e.iter().map(|x| (x.t, x.text.as_str())).collect::<Vec<_>>(), [(-7.0, "A: Lastwechsel"), (0.0, "A: Ruckeln"), (0.0, "B: ruckeln leicht")]);
    }
}
