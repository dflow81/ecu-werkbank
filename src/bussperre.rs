//! Ein Diagnoseauftrag je Adapter.
//!
//! Zwei Aufträge gleichzeitig auf demselben Adapter (z. B. Suchlauf und
//! Messwertblöcke, oder die automatische Fahrzeugerkennung mitten in einer
//! Codierung) können sich gegenseitig die Antworten wegnehmen, TP-2.0-Kanäle
//! stören oder — beim Schreiben — ein Steuergerät in einem halben Zustand
//! lassen. Darum belegt jeder Auftrag den Adapter für seine ganze Dauer
//! ([`belegen`]); ein zweiter bekommt sofort eine klare Meldung statt
//! dazwischenzufunken. Die Sperre gibt sich beim Ende des Auftrags selbst frei
//! (auch bei einem Fehler oder panic).
//!
//! Die automatische Erkennung (CAN **und** DoIP auf allen Netzwerkkarten)
//! belegt alle Adapter auf einmal ([`alle_belegen`]).
//!
//! Passives Mitschneiden (`record`) sendet nichts und belegt keinen Adapter.

use crate::tr;
use crate::transport::Backend;
use anyhow::Result;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Schlüssel für „alle Adapter“ (automatische Erkennung).
const ALLE: &str = "*";

/// Belegte Adapter → Name des laufenden Auftrags.
static BELEGT: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn belegt_map() -> std::sync::MutexGuard<'static, BTreeMap<String, String>> {
    BELEGT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Welcher Adapter ist gemeint? (gleiche Beschreibung = gleicher Adapter)
pub fn adapter(be: &Backend) -> String {
    be.describe()
}

/// Belegung eines Adapters; gibt ihn beim Fallenlassen frei.
#[derive(Debug)]
pub struct Sperre {
    schluessel: String,
}

impl Drop for Sperre {
    fn drop(&mut self) {
        belegt_map().remove(&self.schluessel);
    }
}

/// Wer belegt den Adapter gerade? `None` = frei.
pub fn belegt_von(be: &Backend) -> Option<String> {
    let m = belegt_map();
    m.get(ALLE).or_else(|| m.get(&adapter(be))).cloned()
}

fn meldung(wer: &str) -> anyhow::Error {
    anyhow::anyhow!(tr!("Der Adapter ist gerade belegt: „{a}“ läuft noch — bitte warten, bis es fertig ist, oder es beenden. Es wurde nichts gesendet.", a = wer))
}

/// Adapter für `auftrag` belegen. Belegt → Fehler mit dem laufenden Auftrag.
pub fn belegen(be: &Backend, auftrag: &str) -> Result<Sperre> {
    let schluessel = adapter(be);
    let mut m = belegt_map();
    if let Some(wer) = m.get(ALLE).or_else(|| m.get(&schluessel)) {
        return Err(meldung(wer));
    }
    m.insert(schluessel.clone(), auftrag.to_string());
    Ok(Sperre { schluessel })
}

/// Wie [`belegen`], wartet aber bis `max`, falls der Adapter belegt ist.
pub fn belegen_warten(be: &Backend, auftrag: &str, max: Duration) -> Result<Sperre> {
    let bis = Instant::now() + max;
    loop {
        match belegen(be, auftrag) {
            Ok(s) => return Ok(s),
            Err(e) if Instant::now() >= bis => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Alle Adapter belegen (automatische Erkennung). Geht nur, wenn keiner belegt ist.
pub fn alle_belegen(auftrag: &str) -> Result<Sperre> {
    let mut m = belegt_map();
    if let Some(wer) = m.values().next() {
        return Err(meldung(wer));
    }
    m.insert(ALLE.to_string(), auftrag.to_string());
    Ok(Sperre { schluessel: ALLE.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    // die Sperren gelten prozessweit: Tests dieses Moduls nacheinander
    static NACHEINANDER: Mutex<()> = Mutex::new(());

    fn can(n: &str) -> Backend {
        Backend::SocketCan { iface: format!("sperre-{n}") }
    }

    #[test]
    fn ein_auftrag_je_adapter() {
        let _n = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
        let a = can("a1");
        let s = belegen(&a, "Suchlauf").unwrap();
        let e = belegen(&a, "Fehler lesen").unwrap_err().to_string();
        assert!(e.contains("Suchlauf") && e.contains("nichts gesendet"), "{e}");
        assert_eq!(belegt_von(&a).as_deref(), Some("Suchlauf"));
        // anderer Adapter ist frei
        let b = belegen(&can("b1"), "Messwerte").unwrap();
        drop(s);
        assert!(belegt_von(&a).is_none());
        assert!(belegen(&a, "Fehler lesen").is_ok());
        drop(b);
    }

    #[test]
    fn freigabe_auch_bei_panic_und_warten() {
        let _n = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
        let a = can("a2");
        let a2 = a.clone();
        let t = std::thread::spawn(move || {
            let _s = belegen(&a2, "kaputt").unwrap();
            panic!("absichtlich");
        });
        assert!(t.join().is_err());
        assert!(belegt_von(&a).is_none(), "nach panic wieder frei");
        let s = belegen(&a, "kurz").unwrap();
        let a3 = a.clone();
        let t = std::thread::spawn(move || belegen_warten(&a3, "danach", Duration::from_secs(5)).map(|_| ()));
        std::thread::sleep(Duration::from_millis(150));
        drop(s);
        assert!(t.join().unwrap().is_ok(), "wartet, bis frei");
    }

    #[test]
    fn erkennung_belegt_alle() {
        let _n = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
        let a = can("a3");
        let s = belegen(&a, "Codierung").unwrap();
        assert!(alle_belegen("Erkennung").unwrap_err().to_string().contains("Codierung"));
        drop(s);
        let alle = alle_belegen("Erkennung").unwrap();
        assert!(belegen(&can("x3"), "Fehler").unwrap_err().to_string().contains("Erkennung"));
        drop(alle);
        assert!(belegen(&can("x3"), "Fehler").is_ok());
    }
}
