//! Transport-Abstraktion: UDS/ISO-TP über austauschbare „Drähte".
//!
//! - **SocketCAN** (nativer CAN-Adapter, z. B. CANable) — schnell, voller
//!   Buszugriff, der leistungsstarke Standard.
//! - **ELM327** über Seriell (USB/Bluetooth) oder TCP (WiFi) — billig und
//!   bequem, aber langsamer und ohne TP 2.0. Braucht Hardware-Verifikation.
//!
//! Die UDS-Schicht spricht nur mit diesem Trait und weiß nichts vom Adapter.

use anyhow::Result;

/// Standard-Transport: unter Linux SocketCAN, sonst (Windows) ELM327.
/// (Windows/macOS: ELM327 ist dort der häufigere Adapter; USB-CAN oben wählbar.)
pub const STANDARD_TRANSPORT: &str = if cfg!(target_os = "linux") { "socketcan" } else { "elm327" };
/// Standard-Port für ELM327 über USB.
/// (macOS: Name hängt vom USB-Chip ab, z. B. /dev/cu.usbserial-110 — im Feld anpassen.)
pub const STANDARD_PORT: &str = if cfg!(windows) {
    "COM3"
} else if cfg!(target_os = "macos") {
    "/dev/cu.usbserial"
} else {
    "/dev/ttyUSB0"
};

/// Eine Punkt-zu-Punkt-ISO-TP-Verbindung zu einem Steuergerät (feste tx/rx).
pub trait Transport {
    /// Vollständige Service-Nutzlast senden (ISO-TP intern).
    fn send(&self, data: &[u8]) -> Result<()>;
    /// Nächste vollständige Antwort-Nutzlast empfangen.
    fn recv(&self) -> Result<Vec<u8>>;
    /// Spannung, die der Adapter selbst misst (Volt), über **diese** offene Verbindung —
    /// nie über eine zweite. `None`: der Adapter kann das nicht (Standard).
    fn spannung(&self) -> Option<f64> {
        None
    }
}

/// Verbindung mit Sicherheitsnetz: auch wer `send` direkt ruft, schreibt nur
/// mit Freigabe ([`crate::rechte::netz`]).
struct Geprueft {
    tp: Box<dyn Transport>,
    tx: Option<u16>,
}

impl Transport for Geprueft {
    fn send(&self, data: &[u8]) -> Result<()> {
        crate::rechte::netz_pruefen(crate::rechte::Protokoll::Uds, data, self.tx)?;
        self.tp.send(data)
    }
    fn recv(&self) -> Result<Vec<u8>> {
        self.tp.recv()
    }
    // Adapter-Befehl (ELM327 `ATRV`), geht nicht auf den Bus
    fn spannung(&self) -> Option<f64> {
        self.tp.spannung()
    }
}

/// Welcher Adapter/„Draht" genutzt wird.
#[derive(Clone, Debug)]
pub enum Backend {
    /// Nativer CAN über SocketCAN (iface z. B. "can0", "vcan0").
    SocketCan { iface: String },
    /// ELM327 über seriellen Port (USB /dev/ttyUSB0 oder BT /dev/rfcomm0).
    Elm327Serial { port: String, baud: u32 },
    /// ELM327 über TCP (WiFi-Adapter, "host:port").
    Elm327Tcp { addr: String },
    /// DoIP (Diagnose über Ethernet, ISO 13400) zum Gateway "IP" oder "IP:Port";
    /// die Anfrage-ID ist die logische Adresse des Steuergeräts.
    Doip { addr: String },
    /// J2534-Pass-Thru-Adapter (nur Windows): DLL-Pfad oder Adaptername.
    J2534 { port: String },
    /// Eingebautes Demo-Fahrzeug (ohne Adapter), siehe [`crate::sim`].
    Demo,
}

impl Backend {
    /// Öffnet eine Verbindung zu einem Steuergerät mit den gegebenen 11-Bit-CAN-IDs.
    pub fn open(&self, tx: u16, rx: u16) -> Result<Box<dyn Transport>> {
        self.open_id(u32::from(tx), u32::from(rx))
    }

    /// Wie [`Backend::open`], auch mit 29-Bit-IDs: IDs über 0x7FF werden als
    /// erweiterte Frames gesendet (ISO 15765-4, z. B. 0x18DA10F1 / 0x18DAF110).
    pub fn open_id(&self, tx: u32, rx: u32) -> Result<Box<dyn Transport>> {
        let erweitert = (tx | rx) & crate::isotp::ERW_ADR != 0;
        if !erweitert && (tx > 0x1FFF_FFFF || rx > 0x1FFF_FFFF) {
            anyhow::bail!(crate::tr!("CAN-ID zu groß (höchstens 29 Bit)"));
        }
        if erweitert && !matches!(self, Backend::SocketCan { .. }) {
            anyhow::bail!(crate::trs!("Erweiterte Adressierung (BMW/Mini) geht nur mit einem CAN-Adapter"));
        }
        crate::rechte::verbindung_merken(self.ist_simulation());
        let tp: Box<dyn Transport> = match self {
            Backend::SocketCan { iface } => Box::new(crate::isotp::IsoTp::open(iface, tx, rx)?),
            Backend::Elm327Serial { port, baud } => Box::new(crate::elm327::Elm327::open_serial(port, *baud, tx, rx)?),
            Backend::Elm327Tcp { addr } => Box::new(crate::elm327::Elm327::open_tcp(addr, tx, rx)?),
            Backend::Doip { addr } => {
                let ziel = u16::try_from(tx).map_err(|_| anyhow::anyhow!(crate::tr!("DoIP: logische Adresse höchstens 16 Bit")))?;
                Box::new(crate::doip::DoIp::verbinden(addr, ziel)?)
            }
            Backend::J2534 { port } => Box::new(crate::j2534::J2534::oeffnen(port, tx, rx)?),
            Backend::Demo => Box::new(crate::sim::DemoUds::new(crate::sim::demo_tx(tx))),
        };
        Ok(Box::new(Geprueft { tp, tx: u16::try_from(tx).ok() }))
    }

    /// Führt dieses Backend zur Simulation statt zu einem echten Auto?
    /// Demo-Fahrzeug und virtuelle CAN-Schnittstellen (`vcan*`, Prüfstand mit `mockecu`).
    pub fn ist_simulation(&self) -> bool {
        match self {
            Backend::Demo => true,
            Backend::SocketCan { iface } => iface.trim().starts_with("vcan"),
            _ => false,
        }
    }

    /// Spannung, die der Adapter selbst misst (Volt); `None`, wenn er das nicht kann.
    /// ELM327: `ATRV`. Demo/SocketCAN/DoIP/J2534: `None` (J2534 `READ_VBATT` ist nicht angebunden);
    /// die Spannung kommt dann vom Steuergerät (OBD PID 0x42).
    ///
    /// Achtung: beim ELM327 öffnet das eine **eigene** Verbindung (mit `ATZ` und neuem Kopf).
    /// Nur aufrufen, solange keine andere Verbindung zum Adapter offen ist — während einer
    /// laufenden Sitzung [`Transport::spannung`] auf der offenen Verbindung nutzen.
    pub fn adapter_spannung(&self) -> Option<f64> {
        #[cfg(test)]
        if matches!(self, Backend::Demo) {
            if let Some(v) = TEST_SPANNUNG.with(|t| {
                let mut t = t.borrow_mut();
                (!t.is_empty()).then(|| t.remove(0))
            }) {
                return Some(v);
            }
        }
        match self {
            Backend::Elm327Serial { port, baud } => crate::elm327::Elm327::open_serial(port, *baud, 0x7E0, 0x7E8).ok()?.adapter_spannung().ok(),
            Backend::Elm327Tcp { addr } => crate::elm327::Elm327::open_tcp(addr, 0x7E0, 0x7E8).ok()?.adapter_spannung().ok(),
            _ => None,
        }
    }

    /// Kann dieses Backend TP 2.0? (ELM327 nicht.)
    pub fn supports_tp20(&self) -> bool {
        matches!(self, Backend::SocketCan { .. } | Backend::Demo)
    }

    /// Öffnet einen TP-2.0-Kanal; `setup_timeout` gilt für den Kanalaufbau,
    /// danach 1 s.
    pub fn open_tp20(&self, address: u8, setup_timeout: std::time::Duration) -> Result<crate::tp20::Channel> {
        use crate::tp20::{CanIo, Tp20};
        crate::rechte::verbindung_merken(self.ist_simulation());
        let io: Box<dyn CanIo + Send> = match self {
            Backend::SocketCan { iface } => Box::new(crate::tp20::SocketIo::open(iface, setup_timeout)?),
            Backend::Demo => Box::new(crate::sim::DemoCanIo::new()),
            _ => anyhow::bail!(crate::trs!("TP 2.0 braucht einen CAN-Adapter (oder Demo) — ELM327 kann es nicht")),
        };
        let ch = Tp20::connect_io(io, address)?;
        ch.set_timeout(std::time::Duration::from_millis(1000))?;
        Ok(ch)
    }

    /// Bus für die K-Leitung im Tunnel des Gateways ([`crate::ktunnel`]).
    pub fn tunnel_io(&self) -> Result<Box<dyn crate::tp20::CanIo + Send>> {
        crate::rechte::verbindung_merken(self.ist_simulation());
        match self {
            Backend::SocketCan { iface } => Ok(Box::new(crate::tp20::SocketIo::open(iface, std::time::Duration::from_millis(500))?)),
            Backend::Demo => Ok(Box::new(crate::sim::DemoCanIo::new())),
            _ => anyhow::bail!(crate::trs!("Der Tunnel braucht einen CAN-Adapter.")),
        }
    }

    /// Kurzer Klartext fürs Log.
    pub fn describe(&self) -> String {
        match self {
            Backend::SocketCan { iface } => format!("{} ({iface})", crate::can::anzeigename()),
            Backend::Elm327Serial { port, baud } => format!("ELM327 seriell ({port} @ {baud})"),
            Backend::Elm327Tcp { addr } => format!("ELM327 TCP ({addr})"),
            Backend::Doip { addr } => format!("DoIP ({addr})"),
            Backend::J2534 { port } => format!("J2534 ({port})"),
            Backend::Demo => match crate::sim::modell() {
                crate::sim::Modell::Demo => crate::tr!("Demo-Fahrzeug (ohne Adapter)"),
                m => crate::tr!("Simulation {a} (ohne Adapter)", a = m.name()),
            },
        }
    }
}

// SocketCAN-ISO-TP ist bereits ein Transport.
impl Transport for crate::isotp::IsoTp {
    fn send(&self, data: &[u8]) -> Result<()> {
        crate::isotp::IsoTp::send(self, data)
    }
    fn recv(&self) -> Result<Vec<u8>> {
        crate::isotp::IsoTp::recv(self)
    }
}

#[cfg(test)]
thread_local! {
    /// Nur Tests: Messwerte, die das Demo-Backend als Adapterspannung nacheinander liefert.
    static TEST_SPANNUNG: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Nur Tests: Adapterspannungen für Demo setzen (leer = keine).
#[cfg(test)]
pub fn test_adapter_spannung(werte: &[f64]) {
    TEST_SPANNUNG.with(|t| *t.borrow_mut() = werte.to_vec());
}

/// Nur Tests: wie viele der mit [`test_adapter_spannung`] gesetzten Werte noch übrig sind.
#[cfg(test)]
pub fn test_adapter_spannung_rest() -> usize {
    TEST_SPANNUNG.with(|t| t.borrow().len())
}

#[cfg(test)]
thread_local! {
    /// Nur Tests: Messwerte, die eine offene Demo-Verbindung ([`Transport::spannung`]) liefert.
    static TEST_VERBINDUNG_SPANNUNG: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Nur Tests: Spannungen, die eine offene Demo-Verbindung nacheinander meldet (leer = keine).
#[cfg(test)]
pub fn test_verbindung_spannung(werte: &[f64]) {
    TEST_VERBINDUNG_SPANNUNG.with(|t| *t.borrow_mut() = werte.to_vec());
}

/// Nur Tests: nächster Messwert der offenen Demo-Verbindung.
#[cfg(test)]
pub(crate) fn test_verbindung_spannung_naechste() -> Option<f64> {
    TEST_VERBINDUNG_SPANNUNG.with(|t| {
        let mut t = t.borrow_mut();
        (!t.is_empty()).then(|| t.remove(0))
    })
}
