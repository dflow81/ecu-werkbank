//! Wer gerade angemeldet ist und welche Stufe wirkt (prozessweit).
//!
//! Ohne Anmeldung (Kommandozeile) gilt „Kommandozeile“ mit Stufe Lesen.
//! Nach Leerlauf fällt die wirksame Stufe auf Lesen; der Name bleibt, und
//! [`anheben`] holt die Stufe mit der PIN zurück. Solange irgendwo eine
//! Freigabe lebt, wird nie herabgestuft.

use super::{Aktion, Konto, Stufe};
use crate::tr;
use anyhow::{bail, Result};
use std::sync::Mutex;
use std::time::Duration;

/// Gibt es schon einen Flash-Ablauf? Bis dahin ist Flashen immer gesperrt.
pub const FLASH_ABLAUF_VORHANDEN: bool = false;

#[derive(Clone, Debug)]
pub struct Sitzung {
    pub name: String,
    konto: Option<Konto>,
    /// Stufe des Kontos
    pub konto_stufe: Stufe,
    /// Wirksame Stufe (nach Leerlauf ggf. niedriger)
    pub wirksam: Stufe,
    /// Schlüssel des aktuellen Fahrzeugs (Ordnername), falls bekannt
    pub fahrzeug: Option<String>,
}

impl Default for Sitzung {
    fn default() -> Self {
        Sitzung { name: "Kommandozeile".into(), konto: None, konto_stufe: Stufe::Lesen, wirksam: Stufe::Lesen, fahrzeug: None }
    }
}

static SITZUNG: Mutex<Option<Sitzung>> = Mutex::new(None);

thread_local! {
    /// Nur Tests: eigene Sitzung je Thread, damit parallele Tests sich nicht stören.
    static TEST: std::cell::RefCell<Option<Sitzung>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn ist_test_sitzung() -> bool {
    TEST.with(|t| t.borrow().is_some())
}

fn mit<R>(f: impl FnOnce(&mut Sitzung) -> R) -> R {
    let mut f = Some(f);
    if let Some(r) = TEST.with(|t| t.borrow_mut().as_mut().map(|s| (f.take().unwrap())(s))) {
        return r;
    }
    let mut g = SITZUNG.lock().unwrap_or_else(|e| e.into_inner());
    (f.take().unwrap())(g.get_or_insert_with(Sitzung::default))
}

/// Anmelden (die PIN prüft der Aufrufer mit [`Konto::pin_pruefen`]).
pub fn anmelden(konto: &Konto) {
    mit(|s| {
        let fahrzeug = s.fahrzeug.take();
        *s = Sitzung { name: konto.name.clone(), konto: Some(konto.clone()), konto_stufe: konto.stufe, wirksam: konto.stufe, fahrzeug };
    });
}

/// Abmelden: zurück zur Sitzung ohne Konto (Stufe Lesen).
pub fn abmelden() {
    mit(|s| {
        let fahrzeug = s.fahrzeug.take();
        *s = Sitzung { fahrzeug, ..Sitzung::default() };
    });
}

/// Sitzung der Kommandozeile: ohne Konto, Stufe Lesen.
pub fn kommandozeile() {
    abmelden();
}

/// (Name, Stufe des Kontos, wirksame Stufe)
pub fn angemeldet() -> (String, Stufe, Stufe) {
    mit(|s| (s.name.clone(), s.konto_stufe, s.wirksam))
}

/// Ist jemand mit Konto angemeldet?
pub fn hat_konto() -> bool {
    mit(|s| s.konto.is_some())
}

/// Nach Leerlauf die wirksame Stufe wieder auf die des Kontos heben.
pub fn anheben(pin: &str) -> Result<()> {
    mit(|s| match &s.konto {
        Some(k) if k.pin_pruefen(pin) => {
            s.wirksam = s.konto_stufe;
            Ok(())
        }
        Some(_) => bail!(tr!("PIN falsch.")),
        None => bail!(tr!("Niemand angemeldet.")),
    })
}

/// Leerlauf melden: ab `grenze` fällt die wirksame Stufe auf Lesen,
/// außer eine Freigabe ist gerade aktiv.
pub fn leerlauf(seit: Duration, grenze: Duration) {
    if seit < grenze || super::freigabe::eine_aktiv() {
        return;
    }
    mit(|s| s.wirksam = Stufe::Lesen);
}

/// Darf die angemeldete Person diese Aktion jetzt? `sim`: gegen die Simulation.
pub fn darf(aktion: Aktion, sim: bool) -> bool {
    if aktion == Aktion::Flashen && !FLASH_ABLAUF_VORHANDEN {
        return false;
    }
    if sim {
        return aktion.mindeststufe() <= Stufe::Codieren;
    }
    mit(|s| s.wirksam >= aktion.mindeststufe())
}

/// Aktuelles Fahrzeug (Ordnername) für das Eingriffsprotokoll.
pub fn fahrzeug_setzen(key: Option<String>) {
    mit(|s| s.fahrzeug = key.filter(|k| !k.trim().is_empty()));
}

pub fn fahrzeug() -> Option<String> {
    mit(|s| s.fahrzeug.clone())
}

/// Nur Tests: Sitzung für diesen Thread. Konten ab Codieren haben die PIN „4711“.
#[cfg(test)]
pub fn test_sitzung(name: &str, stufe: Stufe) -> TestWache {
    let mut k = super::Konten::erstes_anlegen("Verwalter", "4711").unwrap();
    let pin = (stufe >= Stufe::Codieren).then_some("4711");
    k.anlegen(name, stufe, false, pin).unwrap();
    let konto = k.finden(name).unwrap().clone();
    TEST.with(|t| *t.borrow_mut() = Some(Sitzung::default()));
    anmelden(&konto);
    TestWache
}

/// Nur Tests: Fahrzeug in der Test-Sitzung setzen.
#[cfg(test)]
pub fn test_fahrzeug(key: &str) -> TestWache {
    fahrzeug_setzen(Some(key.into()));
    TestWache
}

#[cfg(test)]
pub struct TestWache;

#[cfg(test)]
impl Drop for TestWache {
    fn drop(&mut self) {
        TEST.with(|t| *t.borrow_mut() = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rechte::{Aktion, Stufe};
    use std::time::Duration;

    #[test]
    fn lese_konto_darf_nicht_codieren_ausser_simulation() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        assert!(darf(Aktion::FehlerLoeschen, false));
        assert!(!darf(Aktion::Codieren, false));
        assert!(!darf(Aktion::Experte, false));
        assert!(darf(Aktion::Codieren, true));
        assert!(darf(Aktion::SpeicherLesen, true));
    }

    #[test]
    fn flashen_nie_auch_simulation() {
        let _w = test_sitzung("Chef", Stufe::Flashen);
        assert!(!darf(Aktion::Flashen, false));
        assert!(!darf(Aktion::Flashen, true));
        assert!(darf(Aktion::Codieren, false));
    }

    #[test]
    fn leerlauf_stuft_herab_und_anheben_holt_zurueck() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        assert_eq!(angemeldet().2, Stufe::Codieren);
        leerlauf(Duration::from_secs(60), Duration::from_secs(900));
        assert_eq!(angemeldet().2, Stufe::Codieren, "noch nicht lange genug");
        leerlauf(Duration::from_secs(901), Duration::from_secs(900));
        let (name, konto, wirksam) = angemeldet();
        assert_eq!((name.as_str(), konto, wirksam), ("Meister", Stufe::Codieren, Stufe::Lesen));
        assert!(!darf(Aktion::Codieren, false));
        assert!(anheben("falsch").is_err());
        anheben("4711").unwrap();
        assert_eq!(angemeldet().2, Stufe::Codieren);
    }

    #[test]
    fn leerlauf_stuft_nicht_waehrend_freigabe() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let _p = crate::rechte::protokoll::test_ordner();
        let f = crate::rechte::Freigabe::holen(Aktion::Codieren, crate::rechte::Ziel::neu("0x7E0"), false).unwrap();
        leerlauf(Duration::from_secs(5000), Duration::from_secs(900));
        assert_eq!(angemeldet().2, Stufe::Codieren);
        drop(f);
        leerlauf(Duration::from_secs(5000), Duration::from_secs(900));
        assert_eq!(angemeldet().2, Stufe::Lesen);
    }

    #[test]
    fn ohne_anmeldung_kommandozeile_stufe_lesen() {
        let s = Sitzung::default();
        assert_eq!(s.name, "Kommandozeile");
        assert_eq!(s.wirksam, Stufe::Lesen);
    }
}
