//! Freigabe für einen schreibenden Eingriff (gilt nur im eigenen Thread, solange sie lebt).
//!
//! Wer ans Auto schreiben will, holt sich zuerst eine [`Freigabe`]: Dabei wird
//! die Stufe geprüft und der Eingriff ins Protokoll geschrieben. Das
//! Sicherheitsnetz an den Bus-Engstellen ([`super::netz`]) lässt schreibende
//! Anfragen nur durch, wenn im sendenden Thread eine passende Freigabe lebt.
//! Eine Freigabe lässt sich nicht an einen anderen Thread weitergeben.

use super::protokoll::{self, Art, Eintrag};
use super::{sitzung, Aktion, Stufe};
use crate::tr;
use anyhow::{bail, Result};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Steuergerät, an dem geschrieben wird.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ziel {
    /// UDS-Anfrage-ID („0x7E0“), TP-2.0-Adresse („01“) o. ä.
    pub adresse: String,
    pub teilenummer: Option<String>,
    /// Fahrzeug (Ordnername) fürs Protokoll; sonst das der Sitzung
    pub fahrzeug: Option<String>,
}

impl Ziel {
    pub fn neu(adresse: impl Into<String>) -> Ziel {
        Ziel { adresse: adresse.into(), teilenummer: None, fahrzeug: None }
    }

    pub fn uds(tx: u16) -> Ziel {
        Ziel::neu(format!("{tx:#05X}").replace("0X", "0x"))
    }

    pub fn tp20(adresse: u8) -> Ziel {
        Ziel::neu(format!("{adresse:02X}"))
    }

    pub fn im_fahrzeug(mut self, key: &str) -> Ziel {
        self.fahrzeug = Some(key.to_string()).filter(|k| !k.trim().is_empty());
        self
    }

    pub fn mit_teilenummer(mut self, tn: Option<String>) -> Ziel {
        self.teilenummer = tn.filter(|t| !t.trim().is_empty());
        self
    }
}

/// Was das Sicherheitsnetz über eine aktive Freigabe wissen muss.
#[derive(Clone, Debug, PartialEq)]
pub struct Aktiv {
    pub id: u64,
    pub aktion: Aktion,
    /// Für die Simulation geholt: gilt nicht an einer echten Verbindung
    pub sim: bool,
    /// Login am Steuergerät (0x27) gehört zu dieser Aktion
    pub login: bool,
    /// Nur Tests: ohne Stufe und Protokoll
    pub test: bool,
}

thread_local! {
    static AKTIV: RefCell<Vec<Aktiv>> = const { RefCell::new(Vec::new()) };
    /// Ist die zuletzt in diesem Thread geöffnete Verbindung eine Simulation?
    static VERBINDUNG_SIM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Prozessweit: wie viele Freigaben leben gerade (für den Leerlauf).
static ANZAHL: AtomicUsize = AtomicUsize::new(0);
static NAECHSTE_ID: AtomicU64 = AtomicU64::new(1);

/// Aktive Freigaben dieses Threads.
pub fn aktive() -> Vec<Aktiv> {
    AKTIV.with(|a| a.borrow().clone())
}

/// Lebt irgendwo eine Freigabe? (In Test-Sitzungen nur dieser Thread.)
pub fn eine_aktiv() -> bool {
    if sitzung::ist_test_sitzung() {
        return AKTIV.with(|a| !a.borrow().is_empty());
    }
    ANZAHL.load(Ordering::SeqCst) > 0
}

/// Beim Öffnen einer Verbindung merken, ob sie zur Simulation führt (dieser Thread).
pub fn verbindung_merken(sim: bool) {
    VERBINDUNG_SIM.with(|v| v.set(sim));
}

/// Führt die zuletzt in diesem Thread geöffnete Verbindung zur Simulation?
pub fn verbindung_ist_sim() -> bool {
    VERBINDUNG_SIM.with(|v| v.get())
}

/// id aus Sekunde, Prozess und Zähler: Oberfläche und Kommandozeile, die in
/// derselben Sekunde schreiben, bekommen verschiedene ids.
fn id_aus(sek: u64, pid: u32, n: u64) -> u64 {
    (sek << 20) | ((u64::from(pid) & 0xFF) << 12) | (n & 0xFFF)
}

fn neue_id() -> u64 {
    id_aus(crate::report::unix_now(), std::process::id(), NAECHSTE_ID.fetch_add(1, Ordering::Relaxed))
}

/// Erlaubnis für einen Eingriff. Gilt, solange das Objekt lebt, nur in diesem Thread.
pub struct Freigabe {
    id: u64,
    aktion: Aktion,
    ziel: Ziel,
    name: String,
    stufe: Stufe,
    /// Protokollieren? (nicht in der Simulation, nicht in Tests)
    protokoll: bool,
    fahrzeug: Option<String>,
    alt: Option<String>,
    neu: Option<String>,
    ergebnis: Option<String>,
    _nicht_send: PhantomData<*const ()>,
}

impl std::fmt::Debug for Freigabe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Freigabe({:?} an {})", self.aktion, self.ziel.adresse)
    }
}

impl Freigabe {
    /// Prüft die Stufe und schreibt den Beginn ins Protokoll (außer in der Simulation).
    /// `sim`: das Ziel ist die Simulation ([`crate::transport::Backend::ist_simulation`]).
    pub fn holen(aktion: Aktion, ziel: Ziel, sim: bool) -> Result<Freigabe> {
        let (name, _, stufe) = sitzung::angemeldet();
        let fahrzeug = ziel.fahrzeug.clone().or_else(sitzung::fahrzeug);
        let mut e = Eintrag {
            id: neue_id(),
            zeit: crate::report::unix_now(),
            anzeige: crate::report::now_local(),
            name: name.clone(),
            stufe,
            aktion: Some(aktion),
            ziel: ziel.adresse.clone(),
            teilenummer: ziel.teilenummer.clone(),
            alt: None,
            neu: None,
            ergebnis: tr!("begonnen"),
            art: Art::Eingriff,
        };
        if !sitzung::darf(aktion, sim) {
            let text = if aktion == Aktion::Flashen && !sitzung::FLASH_ABLAUF_VORHANDEN {
                tr!("Flashen ist noch nicht freigeschaltet.")
            } else {
                tr!("{a} braucht Stufe „{b}“ (angemeldet: {c}, Stufe „{d}“).", a = aktion.name(), b = aktion.mindeststufe().name(), c = name, d = stufe.name())
            };
            if !sim {
                e.art = Art::Gesperrt;
                e.ergebnis = text.clone();
                let _ = protokoll::anhaengen(fahrzeug.as_deref(), &e);
            }
            bail!(text);
        }
        if !sim {
            protokoll::anhaengen(fahrzeug.as_deref(), &e).map_err(|err| anyhow::anyhow!(tr!("Ohne Eingriffsprotokoll wird nicht geschrieben: {a}", a = format!("{err:#}"))))?;
        }
        Ok(Self::eintragen(e.id, aktion, ziel, name, stufe, !sim, fahrzeug, sim, false))
    }

    #[allow(clippy::too_many_arguments)]
    fn eintragen(id: u64, aktion: Aktion, ziel: Ziel, name: String, stufe: Stufe, protokoll: bool, fahrzeug: Option<String>, sim: bool, test: bool) -> Freigabe {
        AKTIV.with(|a| a.borrow_mut().push(Aktiv { id, aktion, sim, login: false, test }));
        ANZAHL.fetch_add(1, Ordering::SeqCst);
        Freigabe { id, aktion, ziel, name, stufe, protokoll, fahrzeug, alt: None, neu: None, ergebnis: None, _nicht_send: PhantomData }
    }

    /// Nur Tests: Freigabe ohne Stufe und Protokoll (für Tests mit Test-Steuergeräten).
    #[cfg(test)]
    pub fn test(aktion: Aktion) -> Freigabe {
        Self::eintragen(neue_id(), aktion, Ziel::neu("test"), "Test".into(), Stufe::Flashen, false, None, false, true)
    }

    pub fn aktion(&self) -> Aktion {
        self.aktion
    }

    /// Login am Steuergerät (0x27) gehört zu dieser Aktion (Verfahren ist hinterlegt).
    pub fn mit_login(&mut self) -> &mut Self {
        let id = self.id;
        AKTIV.with(|a| a.borrow_mut().iter_mut().filter(|x| x.id == id).for_each(|x| x.login = true));
        self
    }

    /// Alter und neuer Wert fürs Protokoll.
    pub fn werte(&mut self, alt: &str, neu: &str) -> &mut Self {
        self.alt = Some(alt.to_string());
        self.neu = Some(neu.to_string());
        self
    }

    /// Ergebnis fürs Protokoll (ohne Aufruf: „abgebrochen“).
    pub fn ergebnis(&mut self, text: &str) -> &mut Self {
        self.ergebnis = Some(text.to_string());
        self
    }

    /// Ergebnis aus einem `Result` übernehmen („ok“ oder der Fehlertext).
    pub fn ergebnis_aus<T>(&mut self, r: &Result<T>) -> &mut Self {
        let t = match r {
            Ok(_) => "ok".to_string(),
            Err(e) => format!("{e:#}"),
        };
        self.ergebnis(&t)
    }
}

/// Freigabe holen, `f` ausführen und das Ergebnis ins Protokoll eintragen
/// (`Ok` → „ok“, sofern `f` nichts anderes eingetragen hat; `Err` → Fehlertext).
/// `login`: der Eingriff darf sich am Steuergerät anmelden (Verfahren hinterlegt).
pub fn mit_freigabe<T>(aktion: Aktion, ziel: Ziel, sim: bool, login: bool, f: impl FnOnce(&mut Freigabe) -> Result<T>) -> Result<T> {
    let mut fr = Freigabe::holen(aktion, ziel, sim)?;
    if login {
        fr.mit_login();
    }
    let r = f(&mut fr);
    if r.is_err() || fr.ergebnis.is_none() {
        fr.ergebnis_aus(&r);
    }
    r
}

impl Drop for Freigabe {
    fn drop(&mut self) {
        let id = self.id;
        AKTIV.with(|a| a.borrow_mut().retain(|x| x.id != id));
        ANZAHL.fetch_sub(1, Ordering::SeqCst);
        if self.protokoll {
            let e = Eintrag {
                id,
                zeit: crate::report::unix_now(),
                anzeige: crate::report::now_local(),
                name: self.name.clone(),
                stufe: self.stufe,
                aktion: Some(self.aktion),
                ziel: self.ziel.adresse.clone(),
                teilenummer: self.ziel.teilenummer.clone(),
                alt: self.alt.take(),
                neu: self.neu.take(),
                ergebnis: self.ergebnis.take().unwrap_or_else(|| tr!("abgebrochen")),
                art: Art::Eingriff,
            };
            let _ = protokoll::anhaengen(self.fahrzeug.as_deref(), &e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rechte::{protokoll, sitzung::test_sitzung, Aktion, Stufe};

    #[test]
    fn ids_zweier_programme_in_derselben_sekunde_verschieden() {
        // Oberfläche und Kommandozeile zählen beide ab 1
        assert_ne!(id_aus(1_800_000_000, 4711, 1), id_aus(1_800_000_000, 4712, 1));
        assert_ne!(id_aus(1_800_000_000, 4711, 1), id_aus(1_800_000_000, 4711, 2));
        assert!(id_aus(1_800_000_001, 0, 0) > id_aus(1_800_000_000, u32::MAX, u64::MAX), "Zeit zuerst");
    }

    #[test]
    fn freigabe_schreibt_eintrag_mit_name_und_ergebnis() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        {
            let mut f = Freigabe::holen(Aktion::Codieren, Ziel { adresse: "0x714".into(), teilenummer: Some("5K0 920 871".into()), fahrzeug: None }, false).unwrap();
            f.werte("0001", "0003");
            f.ergebnis("ok");
        }
        let e = protokoll::lesen_datei(&p.ohne_fahrzeug()).unwrap();
        let letzte = e.last().unwrap();
        assert_eq!(letzte.name, "Meister");
        assert_eq!(letzte.aktion, Some(Aktion::Codieren));
        assert_eq!(letzte.ergebnis, "ok");
        assert_eq!((letzte.alt.as_deref(), letzte.neu.as_deref()), (Some("0001"), Some("0003")));
        assert_eq!(letzte.teilenummer.as_deref(), Some("5K0 920 871"));
        let roh = std::fs::read_to_string(p.ohne_fahrzeug()).unwrap();
        assert!(roh.contains("\"name\":\"Meister\""), "{roh}");
    }

    #[test]
    fn ohne_ergebnis_steht_abgebrochen() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        drop(Freigabe::holen(Aktion::Anpassen, Ziel::neu("01"), false).unwrap());
        let e = protokoll::lesen_datei(&p.ohne_fahrzeug()).unwrap();
        assert_eq!(e.last().unwrap().ergebnis, crate::tr!("abgebrochen"));
    }

    #[test]
    fn stufe_reicht_nicht_wird_gesperrt_und_protokolliert() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let p = protokoll::test_ordner();
        assert!(Freigabe::holen(Aktion::Codieren, Ziel::neu("0x7E0"), false).is_err());
        let e = protokoll::lesen_datei(&p.ohne_fahrzeug()).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].art, protokoll::Art::Gesperrt);
    }

    #[test]
    fn simulation_schreibt_kein_protokoll() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let p = protokoll::test_ordner();
        let f = Freigabe::holen(Aktion::Codieren, Ziel::neu("0x7E0"), true).unwrap();
        drop(f);
        assert!(!p.ohne_fahrzeug().exists());
    }

    #[test]
    fn mit_fahrzeug_landet_im_fahrzeugordner() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        let _fz = crate::rechte::sitzung::test_fahrzeug("WVWZZZ1KZAW000001");
        drop(Freigabe::holen(Aktion::FehlerLoeschen, Ziel::neu("0x7E0"), false).unwrap());
        assert!(!p.ohne_fahrzeug().exists());
        let e = protokoll::lesen_datei(&p.fahrzeug("WVWZZZ1KZAW000001")).unwrap();
        assert_eq!(e.last().unwrap().aktion, Some(Aktion::FehlerLoeschen));
    }

    #[test]
    fn ohne_protokoll_keine_freigabe() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        // Ordner des Protokolls ist eine Datei → nicht schreibbar
        std::fs::remove_dir_all(p.wurzel()).unwrap();
        std::fs::write(p.wurzel(), b"x").unwrap();
        assert!(Freigabe::holen(Aktion::Codieren, Ziel::neu("0x7E0"), false).is_err());
        assert!(aktive().is_empty());
    }

    #[test]
    fn freigabe_gilt_nicht_in_anderem_thread() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let _p = protokoll::test_ordner();
        let _f = Freigabe::holen(Aktion::Codieren, Ziel::neu("0x7E0"), false).unwrap();
        assert_eq!(aktive().len(), 1);
        let anderer = std::thread::spawn(|| aktive().len()).join().unwrap();
        assert_eq!(anderer, 0);
    }

    #[test]
    fn mit_login_merkt_sich_das() {
        let _w = test_sitzung("Azubi", Stufe::Lesen);
        let _p = protokoll::test_ordner();
        let mut f = Freigabe::holen(Aktion::Grundeinstellung, Ziel::neu("0x7E0"), false).unwrap();
        assert!(!aktive()[0].login);
        f.mit_login();
        assert!(aktive()[0].login);
    }

    #[test]
    fn mit_freigabe_traegt_ergebnis_und_fahrzeug_ein() {
        let _w = test_sitzung("Meister", Stufe::Codieren);
        let p = protokoll::test_ordner();
        let ziel = Ziel::uds(0x714).im_fahrzeug("B-XY-123");
        let r: anyhow::Result<u8> = mit_freigabe(Aktion::Codieren, ziel.clone(), false, false, |f| {
            f.werte("01", "03");
            assert_eq!(aktive().len(), 1);
            Ok(7)
        });
        assert_eq!(r.unwrap(), 7);
        assert!(aktive().is_empty());
        let e = protokoll::lesen_datei(&p.fahrzeug("B-XY-123")).unwrap();
        assert_eq!(e.len(), 2, "Beginn und Ende");
        assert_eq!((e[1].ergebnis.as_str(), e[1].ziel.as_str(), e[1].neu.as_deref()), ("ok", "0x714", Some("03")));
        let r: anyhow::Result<()> = mit_freigabe(Aktion::Codieren, ziel, false, true, |_| {
            assert!(aktive()[0].login);
            anyhow::bail!("NRC 0x33")
        });
        assert!(r.is_err());
        let e = protokoll::lesen_datei(&p.fahrzeug("B-XY-123")).unwrap();
        assert_eq!(e.last().unwrap().ergebnis, "NRC 0x33");
    }

    #[test]
    fn vcan_und_demo_sind_simulation_can0_nicht() {
        use crate::transport::Backend;
        assert!(Backend::Demo.ist_simulation());
        assert!(Backend::SocketCan { iface: "vcan0".into() }.ist_simulation());
        assert!(!Backend::SocketCan { iface: "can0".into() }.ist_simulation());
        assert!(!Backend::Elm327Tcp { addr: "192.168.0.10:35000".into() }.ist_simulation());
    }
}
