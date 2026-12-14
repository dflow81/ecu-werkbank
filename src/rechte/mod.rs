//! Benutzer und Stufen: wer darf was am Auto schreiben.
//!
//! Siehe `docs/superpowers/specs/2026-12-14-benutzer-rollen-design.md`.

pub mod freigabe;
pub mod konten;
pub mod netz;
pub mod protokoll;
pub mod sitzung;

use crate::tr;
use serde::{Deserialize, Serialize};

pub use freigabe::{mit_freigabe, verbindung_ist_sim, verbindung_merken, Freigabe, Ziel};
pub use konten::{konten_pfad, Konten, Konto};
pub use netz::{ist_gesperrt, netz_pruefen, Protokoll};
pub use protokoll::protokoll_lesen;
pub use sitzung::{abmelden, angemeldet, anheben, anmelden, darf, fahrzeug_setzen, hat_konto, kommandozeile, konto_aktualisieren, leerlauf, pin_anmelden};

/// Was ein Konto am Auto darf. Jede Stufe darf alles, was die darunter darf.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug, Hash)]
pub enum Stufe {
    /// Lesen und Werkstattarbeiten (Fehler löschen, Service, Stellglieder, Grundeinstellung)
    Lesen = 1,
    /// Codierung, Anpassungen, Login am Steuergerät, Speicher lesen
    Codieren = 2,
    /// Software aufspielen (Flashen: freie Dateien und eigene unverschlüsselte ODX/PDX)
    Flashen = 3,
}

impl Stufe {
    pub const ALLE: [Stufe; 3] = [Stufe::Lesen, Stufe::Codieren, Stufe::Flashen];

    pub fn name(self) -> String {
        match self {
            Stufe::Lesen => tr!("Lesen & Werkstatt"),
            Stufe::Codieren => tr!("Codieren"),
            Stufe::Flashen => tr!("Flashen"),
        }
    }
}

/// Ein schreibender Eingriff, für den eine Freigabe nötig ist.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum Aktion {
    FehlerLoeschen,
    ServiceReset,
    /// Stellglied aus dem Katalog des Programms
    Stellglied,
    /// Grundeinstellung aus dem Katalog des Programms
    Grundeinstellung,
    Codieren,
    Anpassen,
    SteuergeraetLogin,
    SpeicherLesen,
    /// Freie Routine/Stellglied mit beliebiger ID (Experten-Bereich)
    Experte,
    /// Neuen Service-Reset anlernen und speichern
    ServiceAnlernen,
    /// Steuergerät neu starten
    Neustart,
    Flashen,
}

impl Aktion {
    pub fn mindeststufe(self) -> Stufe {
        use Aktion::*;
        match self {
            FehlerLoeschen | ServiceReset | Stellglied | Grundeinstellung => Stufe::Lesen,
            Flashen => Stufe::Flashen,
            Codieren | Anpassen | SteuergeraetLogin | SpeicherLesen | Experte | ServiceAnlernen | Neustart => Stufe::Codieren,
        }
    }

    pub fn name(self) -> String {
        use Aktion::*;
        match self {
            FehlerLoeschen => tr!("Fehler löschen"),
            ServiceReset => tr!("Service zurücksetzen"),
            Stellglied => tr!("Stellglied"),
            Grundeinstellung => tr!("Grundeinstellung"),
            Codieren => tr!("Codieren"),
            Anpassen => tr!("Anpassen"),
            SteuergeraetLogin => tr!("Login am Steuergerät"),
            SpeicherLesen => tr!("Speicher lesen"),
            Experte => tr!("Freie Routine/Stellglied"),
            ServiceAnlernen => tr!("Service-Reset anlernen"),
            Neustart => tr!("Steuergerät neu starten"),
            Flashen => tr!("Flashen"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aktion_mindeststufen() {
        use Aktion::*;
        for a in [FehlerLoeschen, ServiceReset, Stellglied, Grundeinstellung] {
            assert_eq!(a.mindeststufe(), Stufe::Lesen, "{a:?}");
        }
        for a in [Codieren, Anpassen, SteuergeraetLogin, SpeicherLesen, Experte, ServiceAnlernen, Neustart] {
            assert_eq!(a.mindeststufe(), Stufe::Codieren, "{a:?}");
        }
        assert_eq!(Flashen.mindeststufe(), Stufe::Flashen);
        assert!(Stufe::Lesen < Stufe::Codieren && Stufe::Codieren < Stufe::Flashen);
    }
}
