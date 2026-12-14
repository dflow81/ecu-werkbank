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
use std::time::{Duration, Instant};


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
    /// Falsche PINs in Folge (bleibt über An- und Abmelden erhalten)
    fehl: u32,
    /// Bis wann nach zu vielen falschen PINs keine PIN geprüft wird
    gesperrt_bis: Option<Instant>,
}

impl Default for Sitzung {
    fn default() -> Self {
        Sitzung { name: "Kommandozeile".into(), konto: None, konto_stufe: Stufe::Lesen, wirksam: Stufe::Lesen, fahrzeug: None, fehl: 0, gesperrt_bis: None }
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
        let alt = std::mem::take(s);
        *s = Sitzung { name: konto.name.clone(), konto: Some(konto.clone()), konto_stufe: konto.stufe, wirksam: konto.stufe, ..alt };
    });
}

/// Abmelden: zurück zur Sitzung ohne Konto (Stufe Lesen).
pub fn abmelden() {
    mit(|s| {
        let alt = std::mem::take(s);
        *s = Sitzung { fahrzeug: alt.fahrzeug, fehl: alt.fehl, gesperrt_bis: alt.gesperrt_bis, ..Sitzung::default() };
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

/// Wartezeit nach `fehl` falschen PINs in Folge: die ersten zwei frei, dann
/// 5 s, 10 s, 20 s … höchstens 5 Minuten.
pub fn wartezeit(fehl: u32) -> Duration {
    if fehl < 3 {
        return Duration::ZERO;
    }
    let faktor = 1u64.checked_shl(fehl - 3).unwrap_or(u64::MAX);
    Duration::from_secs(5u64.saturating_mul(faktor).min(300))
}

/// PIN-Prüfung mit Wartezeit nach Fehlversuchen.
fn pin_gedrosselt(s: &mut Sitzung, pruefen: impl FnOnce() -> bool) -> Result<()> {
    if let Some(bis) = s.gesperrt_bis {
        let jetzt = Instant::now();
        if jetzt < bis {
            bail!(tr!("Zu viele falsche PINs — bitte {a} s warten.", a = (bis - jetzt).as_secs() + 1));
        }
    }
    if pruefen() {
        s.fehl = 0;
        s.gesperrt_bis = None;
        return Ok(());
    }
    s.fehl = s.fehl.saturating_add(1);
    let w = wartezeit(s.fehl);
    s.gesperrt_bis = (!w.is_zero()).then(|| Instant::now() + w);
    bail!(tr!("PIN falsch."))
}

/// Mit PIN anmelden (mit Wartezeit nach Fehlversuchen).
pub fn pin_anmelden(konto: &Konto, pin: &str) -> Result<()> {
    mit(|s| pin_gedrosselt(s, || konto.pin_pruefen(pin)))?;
    anmelden(konto);
    Ok(())
}

/// Nach Leerlauf die wirksame Stufe wieder auf die des Kontos heben.
pub fn anheben(pin: &str) -> Result<()> {
    mit(|s| {
        let Some(k) = s.konto.clone() else { bail!(tr!("Niemand angemeldet.")) };
        pin_gedrosselt(s, || k.pin_pruefen(pin))?;
        s.wirksam = s.konto_stufe;
        Ok(())
    })
}

/// Angemeldetes Konto nach einer Änderung der Kontendatei nachführen: neue PIN
/// und Stufe gelten sofort; ist das Konto weg, wird abgemeldet.
pub fn konto_aktualisieren(konten: &super::Konten) {
    let Some(name) = mit(|s| s.konto.as_ref().map(|k| k.name.clone())) else { return };
    match konten.finden(&name) {
        None => abmelden(),
        Some(neu) => mit(|s| {
            let voll = s.wirksam >= s.konto_stufe;
            s.konto = Some(neu.clone());
            s.konto_stufe = neu.stufe;
            s.wirksam = if voll { neu.stufe } else { s.wirksam.min(neu.stufe) };
        }),
    }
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
    // Simulation fasst nie das echte Auto an: dort ist alles erlaubt.
    sim || mit(|s| s.wirksam >= aktion.mindeststufe())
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
    fn flashen_braucht_stufe_flashen() {
        {
            let _w = test_sitzung("M", Stufe::Codieren);
            assert!(!darf(Aktion::Flashen, false));
        }
        {
            let _w = test_sitzung("F", Stufe::Flashen);
            assert!(darf(Aktion::Flashen, false));
            assert!(darf(Aktion::Codieren, false));
        }
        let _w = test_sitzung("L", Stufe::Lesen);
        assert!(!darf(Aktion::Flashen, false));
        assert!(darf(Aktion::Flashen, true), "Simulation erlaubt alles");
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
    fn falsche_pins_sperren_eine_weile() {
        assert_eq!(wartezeit(2), Duration::ZERO);
        assert_eq!(wartezeit(3), Duration::from_secs(5));
        assert_eq!(wartezeit(4), Duration::from_secs(10));
        assert_eq!(wartezeit(40), Duration::from_secs(300));
        let _w = test_sitzung("Meister", Stufe::Codieren);
        leerlauf(Duration::from_secs(901), Duration::from_secs(900));
        for _ in 0..3 {
            assert!(anheben("0000").is_err());
        }
        let e = anheben("4711").unwrap_err();
        assert_eq!(angemeldet().2, Stufe::Lesen, "auch die richtige PIN wartet: {e:#}");
    }

    #[test]
    fn pin_anmelden_prueft_und_zaehlt() {
        let _w = test_sitzung("Gast", Stufe::Lesen);
        let k = super::super::Konten::erstes_anlegen("Meister", "4711").unwrap();
        let m = k.finden("Meister").unwrap();
        assert!(pin_anmelden(m, "0000").is_err());
        assert_eq!(angemeldet().0, "Gast");
        pin_anmelden(m, "4711").unwrap();
        assert_eq!(angemeldet(), ("Meister".into(), Stufe::Codieren, Stufe::Codieren));
    }

    #[test]
    fn konto_folgt_der_kontendatei() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        // neue PIN für Meister
        let mut k = super::super::Konten::erstes_anlegen("Verwalter", "4711").unwrap();
        k.anlegen("Meister", Stufe::Codieren, false, Some("9999")).unwrap();
        konto_aktualisieren(&k);
        leerlauf(Duration::from_secs(901), Duration::from_secs(900));
        assert!(anheben("4711").is_err(), "alte PIN gilt nicht mehr");
        anheben("9999").unwrap();
        // auf Lesen gesetzt
        k.stufe_setzen("Meister", Stufe::Lesen).unwrap();
        konto_aktualisieren(&k);
        assert_eq!(angemeldet().2, Stufe::Lesen);
        // gelöscht: abgemeldet
        k.loeschen("Meister").unwrap();
        konto_aktualisieren(&k);
        assert!(!hat_konto());
    }

    #[test]
    fn ohne_anmeldung_kommandozeile_stufe_lesen() {
        let s = Sitzung::default();
        assert_eq!(s.name, "Kommandozeile");
        assert_eq!(s.wirksam, Stufe::Lesen);
    }
}
