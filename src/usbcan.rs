//! CAN-Adapter mit gs_usb-Protokoll (candleLight, CANable, CANtact, …) direkt
//! über USB — der CAN-Zugang unter Windows und macOS.
//!
//! Unter Linux übernimmt das der Kernel (Treiber `gs_usb` → SocketCAN `can0`).
//! Auf den anderen Systemen spricht dieses Modul das Gerät selbst an (über
//! `nusb`, ohne Treiberinstallation: candleLight meldet sich unter Windows von
//! selbst als WinUSB-Gerät, macOS braucht keinen Treiber) und bildet die
//! Eigenschaften eines SocketCAN-Sockets nach:
//!
//! - beliebig viele Sockets gleichzeitig (z. B. Diagnose + Mitschnitt), jeder
//!   bekommt alle empfangenen Nachrichten
//! - was ein Socket sendet, sehen die anderen (wie SocketCAN mit Loopback),
//!   der Sender selbst nicht — sobald der Adapter es gesendet hat (Echo)
//! - höchstens [`TX_SLOTS`] Nachrichten unterwegs; ohne Bestätigung vom Bus
//!   (Zündung aus, Kabel ab) wartet Senden bis zum Schreib-Timeout
//!
//! Namen: „can0“ = erster gefundener Adapter, „can1“ = zweiter …; Bitrate
//! 500 kbit/s, anders mit „can0@250000“ oder `VAG_BITRATE`. Prüfmodus
//! (Adapter hört sich selbst, ohne Auto): `VAG_USBCAN_LOOPBACK=1`.
//!
//! Protokoll wie im Linux-Treiber `drivers/net/can/usb/gs_usb.c`.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use nusb::transfer::{Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient, TransferError};
use nusb::MaybeFuture;

/// Bekannte gs_usb-Geräte (Hersteller-ID, Produkt-ID) wie im Linux-Treiber.
pub const GERAETE: &[(u16, u16)] = &[
    (0x1d50, 0x606f), // candleLight / CANable / CANtact (OpenMoko-ID)
    (0x1209, 0x2323), // candleLight (pid.codes)
    (0x1cd2, 0x606f), // CES CANext FD
    (0x16d0, 0x10b8), // ABE CANdebugger FD
];

/// Nachrichten gleichzeitig unterwegs (wie der Linux-Treiber).
pub const TX_SLOTS: usize = 10;

const ECHO_RX: u32 = 0xFFFF_FFFF;
const CAN_EFF_FLAG: u32 = 0x8000_0000;
const CAN_RTR_FLAG: u32 = 0x4000_0000;
const CAN_ERR_FLAG: u32 = 0x2000_0000;
const CAN_ERR_CRTL: u32 = 0x0000_0004;
const CAN_ERR_BUSOFF: u32 = 0x0000_0040;
const CAN_ERR_RESTARTED: u32 = 0x0000_0100;

const BREQ_HOST_FORMAT: u8 = 0;
const BREQ_BITTIMING: u8 = 1;
const BREQ_MODE: u8 = 2;
const BREQ_BT_CONST: u8 = 4;
const BREQ_DEVICE_CONFIG: u8 = 5;

const MODE_RESET: u32 = 0;
const MODE_START: u32 = 1;
const FLAG_LOOP_BACK: u32 = 1 << 1;

/// Länge eines klassischen Rahmens ohne Zeitstempel.
const RAHMEN_LEN: usize = 20;

/// Eine klassische CAN-Nachricht (bis 8 Byte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rahmen {
    pub id: u32,
    pub erweitert: bool,
    pub daten: Vec<u8>,
}

// ---------------------------------------------------------------- Protokoll

/// Fähigkeiten des CAN-Controllers (Antwort auf BT_CONST).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtConst {
    pub feature: u32,
    pub fclk: u32,
    pub tseg1_min: u32,
    pub tseg1_max: u32,
    pub tseg2_min: u32,
    pub tseg2_max: u32,
    pub sjw_max: u32,
    pub brp_min: u32,
    pub brp_max: u32,
    pub brp_inc: u32,
}

impl BtConst {
    fn aus(b: &[u8]) -> Option<Self> {
        let w = |i: usize| b.get(4 * i..4 * i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
        Some(Self {
            feature: w(0)?,
            fclk: w(1)?,
            tseg1_min: w(2)?,
            tseg1_max: w(3)?,
            tseg2_min: w(4)?,
            tseg2_max: w(5)?,
            sjw_max: w(6)?,
            brp_min: w(7)?,
            brp_max: w(8)?,
            brp_inc: w(9)?.max(1),
        })
    }
}

/// Bit-Timing für den Adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub prop_seg: u32,
    pub phase_seg1: u32,
    pub phase_seg2: u32,
    pub sjw: u32,
    pub brp: u32,
}

impl Timing {
    fn bytes(&self) -> [u8; 20] {
        let mut b = [0u8; 20];
        for (i, v) in [self.prop_seg, self.phase_seg1, self.phase_seg2, self.sjw, self.brp].iter().enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// Abtastpunkt in Promille.
    pub fn abtastpunkt(&self) -> u32 {
        let tq = 1 + self.prop_seg + self.phase_seg1 + self.phase_seg2;
        1000 * (tq - self.phase_seg2) / tq
    }
}

/// Bit-Timing für `bitrate` mit Abtastpunkt möglichst nahe 87,5 % (CiA,
/// wie Linux bei 500 kbit/s). Nur exakt treffbare Bitraten.
pub fn timing(c: &BtConst, bitrate: u32) -> Option<Timing> {
    let ziel = 875u32;
    let mut best: Option<(u32, Timing)> = None;
    let mut brp = c.brp_min.max(1);
    while brp <= c.brp_max {
        let teiler = u64::from(brp) * u64::from(bitrate);
        if teiler > 0 && u64::from(c.fclk) % teiler == 0 {
            let tq = (u64::from(c.fclk) / teiler) as u32;
            if tq >= 1 + c.tseg1_min + c.tseg2_min && tq <= 1 + c.tseg1_max + c.tseg2_max {
                let mut tseg2 = (tq * (1000 - ziel) + 500) / 1000;
                tseg2 = tseg2.clamp(c.tseg2_min, c.tseg2_max);
                let mut tseg1 = tq - 1 - tseg2;
                if tseg1 > c.tseg1_max {
                    tseg1 = c.tseg1_max;
                    tseg2 = tq - 1 - tseg1;
                }
                if tseg1 >= c.tseg1_min && tseg2 >= c.tseg2_min && tseg2 <= c.tseg2_max {
                    let prop = tseg1 / 2;
                    let t = Timing { prop_seg: prop, phase_seg1: tseg1 - prop, phase_seg2: tseg2, sjw: tseg2.min(c.sjw_max).max(1), brp };
                    let abw = t.abtastpunkt().abs_diff(ziel);
                    // gleich gut: kleinerer Vorteiler (feinere Zeitquanten)
                    if best.as_ref().is_none_or(|(b, _)| abw < *b) {
                        best = Some((abw, t));
                    }
                }
            }
        }
        brp += c.brp_inc;
    }
    best.map(|(_, t)| t)
}

/// Rahmen zum Senden (Host → Adapter).
pub fn rahmen_bauen(echo_id: u32, r: &Rahmen) -> [u8; RAHMEN_LEN] {
    let mut b = [0u8; RAHMEN_LEN];
    let id = if r.erweitert { (r.id & 0x1FFF_FFFF) | CAN_EFF_FLAG } else { r.id & 0x7FF };
    let n = r.daten.len().min(8);
    b[0..4].copy_from_slice(&echo_id.to_le_bytes());
    b[4..8].copy_from_slice(&id.to_le_bytes());
    b[8] = n as u8; // DLC
    b[9] = 0; // Kanal
    b[12..12 + n].copy_from_slice(&r.daten[..n]);
    b
}

/// Was vom Adapter kommt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Eingang {
    /// vom Bus empfangen
    Empfangen(Rahmen),
    /// eigene Nachricht wurde gesendet (Echo mit der beim Senden vergebenen Nummer)
    Gesendet(u32, Rahmen),
    /// Zustand des Controllers hat sich geändert
    Zustand(&'static str),
}

/// Einen Rahmen (Adapter → Host) lesen.
pub fn rahmen_lesen(b: &[u8]) -> Option<Eingang> {
    if b.len() < RAHMEN_LEN {
        return None;
    }
    let echo = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let can_id = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let dlc = usize::from(b[8]).min(8);
    let daten = b[12..12 + dlc].to_vec();
    if can_id & CAN_ERR_FLAG != 0 {
        let z = if can_id & CAN_ERR_BUSOFF != 0 {
            "BUS-OFF"
        } else if can_id & CAN_ERR_CRTL != 0 && daten.get(1).is_some_and(|f| f & 0x30 != 0) {
            "ERROR-PASSIVE"
        } else if can_id & CAN_ERR_CRTL != 0 && daten.get(1).is_some_and(|f| f & 0x0C != 0) {
            "ERROR-WARNING"
        } else if can_id & CAN_ERR_RESTARTED != 0 || (can_id & CAN_ERR_CRTL != 0 && daten.get(1).is_some_and(|f| f & 0x40 != 0)) {
            "ERROR-ACTIVE"
        } else {
            return None;
        };
        return Some(Eingang::Zustand(z));
    }
    if can_id & CAN_RTR_FLAG != 0 {
        return None; // Remote-Frames kommen in der Diagnose nicht vor
    }
    let erweitert = can_id & CAN_EFF_FLAG != 0;
    let r = Rahmen { id: if erweitert { can_id & 0x1FFF_FFFF } else { can_id & 0x7FF }, erweitert, daten };
    Some(if echo == ECHO_RX { Eingang::Empfangen(r) } else { Eingang::Gesendet(echo, r) })
}

/// „can0“, „can1@250000“ → (Nummer, Bitrate).
pub fn name_lesen(iface: &str) -> Option<(usize, u32)> {
    let (name, rate) = match iface.split_once('@') {
        Some((n, r)) => (n, Some(r.trim().parse::<u32>().ok()?)),
        None => (iface, None),
    };
    let nr = name.trim().strip_prefix("can")?.parse::<usize>().ok()?;
    let rate = rate.or_else(|| std::env::var("VAG_BITRATE").ok().and_then(|v| v.trim().parse().ok())).unwrap_or(500_000);
    (rate > 0).then_some((nr, rate))
}

// ---------------------------------------------------------------- Gerät

fn passt(vid: u16, pid: u16) -> bool {
    GERAETE.contains(&(vid, pid))
}

/// Gefundene Adapter, in fester Reihenfolge (→ can0, can1 …): (Name, Beschreibung).
pub fn liste() -> Vec<(String, String)> {
    let mut v: Vec<nusb::DeviceInfo> = match nusb::list_devices().wait() {
        Ok(it) => it.filter(|d| passt(d.vendor_id(), d.product_id())).collect(),
        Err(_) => return Vec::new(),
    };
    v.sort_by(|a, b| (a.bus_id(), a.serial_number()).cmp(&(b.bus_id(), b.serial_number())));
    v.iter()
        .enumerate()
        .map(|(i, d)| {
            let mut t = d.product_string().unwrap_or("gs_usb").to_string();
            if let Some(s) = d.serial_number() {
                t.push_str(&format!(" ({s})"));
            }
            (format!("can{i}"), t)
        })
        .collect()
}

/// STM32 im Update-Modus (0483:df11)? Liefert die Seriennummer.
pub fn dfu_geraet() -> Option<String> {
    nusb::list_devices().wait().ok()?.find(|d| d.vendor_id() == 0x0483 && d.product_id() == 0xdf11).map(|d| d.serial_number().unwrap_or_default().to_string())
}

struct Postfach {
    q: Mutex<VecDeque<Rahmen>>,
    cv: Condvar,
}

struct Gemeinsam {
    postfaecher: Mutex<Vec<(u64, Arc<Postfach>)>>,
    /// Echo-Nummer → sendender Socket
    slots: Mutex<[Option<u64>; TX_SLOTS]>,
    slot_cv: Condvar,
    tot: AtomicBool,
    stopp: AtomicBool,
    zustand: Mutex<&'static str>,
    loopback: bool,
}

impl Gemeinsam {
    fn verteilen(&self, r: &Rahmen, ausser: Option<u64>) {
        for (id, p) in self.postfaecher.lock().unwrap().iter() {
            if Some(*id) == ausser {
                continue;
            }
            let mut q = p.q.lock().unwrap();
            if q.len() >= 50_000 {
                q.pop_front(); // liest keiner mehr: Speicher begrenzen
            }
            q.push_back(r.clone());
            p.cv.notify_all();
        }
    }

    fn beenden(&self) {
        self.tot.store(true, Ordering::Relaxed);
        for (_, p) in self.postfaecher.lock().unwrap().iter() {
            let _g = p.q.lock().unwrap();
            p.cv.notify_all();
        }
        let _g = self.slots.lock().unwrap();
        self.slot_cv.notify_all();
    }
}

/// Ein geöffneter Adapter; gemeinsam für alle Sockets mit demselben Namen.
pub struct Geraet {
    g: Arc<Gemeinsam>,
    intf: nusb::Interface,
    aus: Mutex<nusb::Endpoint<Bulk, Out>>,
    faden: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub bitrate: u32,
}

impl Drop for Geraet {
    fn drop(&mut self) {
        self.g.stopp.store(true, Ordering::Relaxed);
        if let Some(f) = self.faden.lock().unwrap().take() {
            let _ = f.join();
        }
        let _ = modus(&self.intf, MODE_RESET, 0);
    }
}

fn steuern_aus(intf: &nusb::Interface, request: u8, data: &[u8]) -> Result<(), TransferError> {
    intf.control_out(
        ControlOut { control_type: ControlType::Vendor, recipient: Recipient::Interface, request, value: 0, index: u16::from(intf.interface_number()), data },
        Duration::from_millis(1000),
    )
    .wait()
}

fn steuern_ein(intf: &nusb::Interface, request: u8, laenge: u16) -> Result<Vec<u8>, TransferError> {
    intf.control_in(
        ControlIn { control_type: ControlType::Vendor, recipient: Recipient::Interface, request, value: 0, index: u16::from(intf.interface_number()), length: laenge },
        Duration::from_millis(1000),
    )
    .wait()
}

fn modus(intf: &nusb::Interface, mode: u32, flags: u32) -> Result<(), TransferError> {
    let mut b = [0u8; 8];
    b[0..4].copy_from_slice(&mode.to_le_bytes());
    b[4..8].copy_from_slice(&flags.to_le_bytes());
    steuern_aus(intf, BREQ_MODE, &b)
}

fn io_fehler(was: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{was}: {e}"))
}

fn offen() -> &'static Mutex<HashMap<usize, Weak<Geraet>>> {
    static M: OnceLock<Mutex<HashMap<usize, Weak<Geraet>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Prüfmodus (Adapter hört sich selbst)?
pub fn loopback_gewuenscht() -> bool {
    std::env::var("VAG_USBCAN_LOOPBACK").is_ok_and(|v| v == "1")
}

impl Geraet {
    /// Adapter öffnen oder den schon offenen nehmen.
    pub fn holen(iface: &str) -> io::Result<Arc<Geraet>> {
        let (nr, bitrate) = name_lesen(iface).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, crate::tr!("Unbekannter Adaptername '{a}' — erwartet can0, can1 … (Bitrate z. B. can0@250000)", a = iface))
        })?;
        let mut m = offen().lock().unwrap();
        if let Some(g) = m.get(&nr).and_then(Weak::upgrade) {
            if !g.g.tot.load(Ordering::Relaxed) {
                if g.bitrate != bitrate {
                    return Err(io::Error::other(crate::tr!(
                        "can{a} läuft schon mit {b} kbit/s — andere Bitrate erst, wenn alle Abfragen beendet sind",
                        a = nr,
                        b = g.bitrate / 1000
                    )));
                }
                return Ok(g);
            }
        }
        let g = Arc::new(Self::oeffnen(nr, bitrate)?);
        m.insert(nr, Arc::downgrade(&g));
        Ok(g)
    }

    fn oeffnen(nr: usize, bitrate: u32) -> io::Result<Geraet> {
        let mut infos: Vec<nusb::DeviceInfo> = nusb::list_devices().wait()?.filter(|d| passt(d.vendor_id(), d.product_id())).collect();
        infos.sort_by(|a, b| (a.bus_id(), a.serial_number()).cmp(&(b.bus_id(), b.serial_number())));
        let Some(info) = infos.get(nr) else {
            let msg = if infos.is_empty() {
                crate::tr!("Kein USB-CAN-Adapter (candleLight/gs_usb) gefunden. Adapter eingesteckt? Für ELM327-Adapter oben „ELM327“ wählen.")
            } else {
                crate::tr!("can{a} gibt es nicht — {b} Adapter gefunden (can0 …)", a = nr, b = infos.len())
            };
            return Err(io::Error::new(io::ErrorKind::NotFound, msg));
        };
        let dev = info.open().wait().map_err(|e| {
            io_fehler(
                &crate::tr!("USB-CAN-Adapter öffnen"),
                if cfg!(windows) { crate::tr!("{e} — unter Windows braucht der Adapter den WinUSB-Treiber (candleLight-Firmware bringt ihn mit; sonst mit Zadig zuweisen)", e = e) } else { e.to_string() },
            )
        })?;
        let intf = dev.detach_and_claim_interface(0).wait().map_err(|e| io_fehler(&crate::tr!("Adapter ist belegt (anderes Programm?)"), e))?;
        let desc = intf.descriptor().ok_or_else(|| io::Error::other("USB: keine Schnittstellenbeschreibung"))?;
        let mut ein_ep = None;
        let mut aus_ep = None;
        for ep in desc.endpoints() {
            if ep.transfer_type() != nusb::descriptors::TransferType::Bulk {
                continue;
            }
            if ep.address() & 0x80 != 0 {
                ein_ep.get_or_insert(ep.address());
            } else {
                aus_ep.get_or_insert(ep.address());
            }
        }
        let (Some(ein_ep), Some(aus_ep)) = (ein_ep, aus_ep) else {
            return Err(io::Error::other(crate::tr!("Das USB-Gerät hat keine CAN-Endpunkte — kein gs_usb-Adapter?")));
        };

        // Älterer Firmware das Byte-Format mitteilen (neuere ignorieren es)
        let _ = steuern_aus(&intf, BREQ_HOST_FORMAT, &0x0000_beefu32.to_le_bytes());
        let _ = steuern_ein(&intf, BREQ_DEVICE_CONFIG, 12);
        let bt = steuern_ein(&intf, BREQ_BT_CONST, 40).map_err(|e| io_fehler("gs_usb BT_CONST", e))?;
        let bt = BtConst::aus(&bt).ok_or_else(|| io::Error::other("gs_usb: BT_CONST zu kurz"))?;
        let t = timing(&bt, bitrate)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, crate::tr!("Bitrate {a} mit diesem Adapter (Takt {b} MHz) nicht einstellbar", a = bitrate, b = bt.fclk / 1_000_000)))?;
        let _ = modus(&intf, MODE_RESET, 0);
        steuern_aus(&intf, BREQ_BITTIMING, &t.bytes()).map_err(|e| io_fehler("gs_usb Bitrate", e))?;
        let loopback = loopback_gewuenscht();
        modus(&intf, MODE_START, if loopback { FLAG_LOOP_BACK } else { 0 }).map_err(|e| io_fehler("gs_usb Start", e))?;

        let aus = intf.endpoint::<Bulk, Out>(aus_ep)?;
        let ein = intf.endpoint::<Bulk, In>(ein_ep)?;
        let g = Arc::new(Gemeinsam {
            postfaecher: Mutex::new(Vec::new()),
            slots: Mutex::new([None; TX_SLOTS]),
            slot_cv: Condvar::new(),
            tot: AtomicBool::new(false),
            stopp: AtomicBool::new(false),
            zustand: Mutex::new("ERROR-ACTIVE"),
            loopback,
        });
        let g2 = g.clone();
        let faden = std::thread::Builder::new().name("usbcan-lesen".into()).spawn(move || lesen(ein, g2))?;
        Ok(Geraet { g, intf, aus: Mutex::new(aus), faden: Mutex::new(Some(faden)), bitrate })
    }

    pub fn zustand(&self) -> &'static str {
        *self.g.zustand.lock().unwrap()
    }
}

/// Lesefaden: hält einige Übertragungen offen und verteilt, was kommt.
fn lesen(mut ein: nusb::Endpoint<Bulk, In>, g: Arc<Gemeinsam>) {
    let groesse = ein.max_packet_size().max(RAHMEN_LEN);
    let groesse = groesse.div_ceil(ein.max_packet_size().max(1)) * ein.max_packet_size().max(1);
    for _ in 0..8 {
        ein.submit(Buffer::new(groesse));
    }
    while !g.stopp.load(Ordering::Relaxed) {
        let Some(c) = ein.wait_next_complete(Duration::from_millis(100)) else { continue };
        match c.status {
            Ok(()) => {
                let daten = &c.buffer[..c.actual_len.min(c.buffer.len())];
                for stueck in daten.chunks(RAHMEN_LEN) {
                    match rahmen_lesen(stueck) {
                        Some(Eingang::Empfangen(r)) => g.verteilen(&r, None),
                        Some(Eingang::Gesendet(echo, r)) => {
                            let sender = {
                                let mut s = g.slots.lock().unwrap();
                                let x = s.get_mut(echo as usize).and_then(Option::take);
                                g.slot_cv.notify_all();
                                x
                            };
                            // im Prüfmodus kommt die Nachricht ohnehin als Empfang
                            if !g.loopback {
                                g.verteilen(&r, sender);
                            }
                        }
                        Some(Eingang::Zustand(z)) => *g.zustand.lock().unwrap() = z,
                        None => {}
                    }
                }
                let mut b = c.buffer;
                b.clear();
                b.set_requested_len(groesse);
                ein.submit(b);
            }
            Err(TransferError::Cancelled) if g.stopp.load(Ordering::Relaxed) => break,
            Err(TransferError::Stall) => {
                let _ = ein.clear_halt().wait();
                ein.submit(Buffer::new(groesse));
            }
            Err(_) => {
                // Adapter abgezogen o. Ä.
                g.beenden();
                break;
            }
        }
    }
    ein.cancel_all();
    while ein.pending() > 0 {
        if ein.wait_next_complete(Duration::from_millis(500)).is_none() {
            break;
        }
    }
}

// ---------------------------------------------------------------- Socket

/// Ein „Socket“ auf einem Adapter — Verhalten wie ein SocketCAN-Rohsocket.
pub struct Sockel {
    geraet: Arc<Geraet>,
    id: u64,
    postfach: Arc<Postfach>,
    lese_timeout: Mutex<Option<Duration>>,
    schreib_timeout: Mutex<Option<Duration>>,
    nicht_blockieren: AtomicBool,
}

fn getrennt() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, crate::tr!("CAN-Adapter getrennt (No such device)"))
}

impl Sockel {
    pub fn oeffnen(iface: &str) -> io::Result<Self> {
        static NR: AtomicU64 = AtomicU64::new(1);
        let geraet = Geraet::holen(iface)?;
        let postfach = Arc::new(Postfach { q: Mutex::new(VecDeque::new()), cv: Condvar::new() });
        let id = NR.fetch_add(1, Ordering::Relaxed);
        geraet.g.postfaecher.lock().unwrap().push((id, postfach.clone()));
        Ok(Self { geraet, id, postfach, lese_timeout: Mutex::new(None), schreib_timeout: Mutex::new(None), nicht_blockieren: AtomicBool::new(false) })
    }

    pub fn lesen(&self) -> io::Result<Rahmen> {
        let ende = if self.nicht_blockieren.load(Ordering::Relaxed) { Some(Duration::ZERO) } else { *self.lese_timeout.lock().unwrap() }.map(|d| Instant::now() + d);
        let mut q = self.postfach.q.lock().unwrap();
        loop {
            if let Some(r) = q.pop_front() {
                return Ok(r);
            }
            if self.geraet.g.tot.load(Ordering::Relaxed) {
                return Err(getrennt());
            }
            match ende {
                None => q = self.postfach.cv.wait(q).unwrap(),
                Some(e) => {
                    let jetzt = Instant::now();
                    if jetzt >= e {
                        return Err(io::Error::new(io::ErrorKind::WouldBlock, "timeout"));
                    }
                    q = self.postfach.cv.wait_timeout(q, e - jetzt).unwrap().0;
                }
            }
        }
    }

    pub fn schreiben(&self, r: &Rahmen) -> io::Result<()> {
        let g = &self.geraet.g;
        let ende = if self.nicht_blockieren.load(Ordering::Relaxed) { Some(Duration::ZERO) } else { *self.schreib_timeout.lock().unwrap() }.map(|d| Instant::now() + d);
        // freien Platz für das Echo belegen
        let echo = {
            let mut s = g.slots.lock().unwrap();
            loop {
                if g.tot.load(Ordering::Relaxed) {
                    return Err(getrennt());
                }
                if let Some(i) = s.iter().position(Option::is_none) {
                    s[i] = Some(self.id);
                    break i as u32;
                }
                match ende {
                    None => s = g.slot_cv.wait(s).unwrap(),
                    Some(e) => {
                        let jetzt = Instant::now();
                        if jetzt >= e {
                            return Err(io::Error::other(crate::tr!(
                                "Sendepuffer voll — niemand bestätigt die Nachrichten (Zündung an? Stecker richtig? Bitrate?)"
                            )));
                        }
                        s = g.slot_cv.wait_timeout(s, e - jetzt).unwrap().0;
                    }
                }
            }
        };
        let mut b = Buffer::new(RAHMEN_LEN);
        b.extend_from_slice(&rahmen_bauen(echo, r));
        let c = self.geraet.aus.lock().unwrap().transfer_blocking(b, Duration::from_millis(1000));
        if let Err(e) = c.status {
            g.slots.lock().unwrap()[echo as usize] = None;
            if e == TransferError::Disconnected {
                g.beenden();
                return Err(getrennt());
            }
            return Err(io_fehler("USB senden", e));
        }
        Ok(())
    }

    pub fn set_lese_timeout(&self, t: Option<Duration>) {
        *self.lese_timeout.lock().unwrap() = t;
    }

    pub fn set_schreib_timeout(&self, t: Option<Duration>) {
        *self.schreib_timeout.lock().unwrap() = t;
    }

    pub fn set_nicht_blockieren(&self, an: bool) {
        self.nicht_blockieren.store(an, Ordering::Relaxed);
    }

    pub fn zustand(&self) -> &'static str {
        self.geraet.zustand()
    }
}

impl Drop for Sockel {
    fn drop(&mut self) {
        self.geraet.g.postfaecher.lock().unwrap().retain(|(i, _)| *i != self.id);
    }
}

/// Zustand eines geöffneten Adapters („ERROR-ACTIVE“ …), sonst `None`.
pub fn zustand(iface: &str) -> Option<&'static str> {
    let (nr, _) = name_lesen(iface)?;
    offen().lock().unwrap().get(&nr).and_then(Weak::upgrade).map(|g| g.zustand())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Werte des Adapters hier (candleLight-FD auf STM32G4, 170 MHz), wie `ip -details` sie zeigt.
    fn g4() -> BtConst {
        BtConst { feature: 0, fclk: 170_000_000, tseg1_min: 2, tseg1_max: 256, tseg2_min: 2, tseg2_max: 128, sjw_max: 128, brp_min: 1, brp_max: 512, brp_inc: 1 }
    }

    /// klassischer candleLight (STM32F0, 48 MHz) wie im Linux-Treiber
    fn f0() -> BtConst {
        BtConst { feature: 0, fclk: 48_000_000, tseg1_min: 1, tseg1_max: 16, tseg2_min: 1, tseg2_max: 8, sjw_max: 4, brp_min: 1, brp_max: 1024, brp_inc: 1 }
    }

    #[test]
    fn bittiming() {
        for c in [g4(), f0()] {
            for rate in [500_000u32, 250_000, 125_000, 1_000_000] {
                let t = timing(&c, rate).unwrap_or_else(|| panic!("{rate} bei {} Hz", c.fclk));
                let tq = 1 + t.prop_seg + t.phase_seg1 + t.phase_seg2;
                assert_eq!(c.fclk / (t.brp * tq), rate, "{t:?}");
                assert!((850..=900).contains(&t.abtastpunkt()), "{rate}: {t:?} {}", t.abtastpunkt());
                assert!(t.prop_seg + t.phase_seg1 <= c.tseg1_max && t.phase_seg2 <= c.tseg2_max && t.sjw <= c.sjw_max);
            }
        }
        // 500 kbit/s bei 170 MHz: 170 Zeitquanten mit brp 2 wie Linux
        let t = timing(&g4(), 500_000).unwrap();
        assert_eq!((t.brp, t.phase_seg2), (2, 21));
        assert!(timing(&f0(), 33_333).is_none());
    }

    #[test]
    fn rahmen_hin_und_zurueck() {
        let r = Rahmen { id: 0x7E0, erweitert: false, daten: vec![0x02, 0x10, 0x03] };
        let b = rahmen_bauen(3, &r);
        assert_eq!(&b[0..4], &[3, 0, 0, 0]);
        assert_eq!(&b[4..8], &[0xE0, 0x07, 0, 0]);
        assert_eq!(b[8], 3);
        assert_eq!(rahmen_lesen(&b), Some(Eingang::Gesendet(3, r.clone())));
        let mut e = b;
        e[0..4].copy_from_slice(&ECHO_RX.to_le_bytes());
        assert_eq!(rahmen_lesen(&e), Some(Eingang::Empfangen(r)));
        let x = Rahmen { id: 0x18DA_F110, erweitert: true, daten: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        let b = rahmen_bauen(ECHO_RX, &x);
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 0x98DA_F110);
        assert_eq!(rahmen_lesen(&b), Some(Eingang::Empfangen(x)));
        assert_eq!(rahmen_lesen(&b[..19]), None);
    }

    #[test]
    fn fehlerrahmen() {
        let mut b = [0u8; RAHMEN_LEN];
        b[0..4].copy_from_slice(&ECHO_RX.to_le_bytes());
        b[4..8].copy_from_slice(&(CAN_ERR_FLAG | CAN_ERR_BUSOFF).to_le_bytes());
        b[8] = 8;
        assert_eq!(rahmen_lesen(&b), Some(Eingang::Zustand("BUS-OFF")));
        b[4..8].copy_from_slice(&(CAN_ERR_FLAG | CAN_ERR_CRTL).to_le_bytes());
        b[13] = 0x20;
        assert_eq!(rahmen_lesen(&b), Some(Eingang::Zustand("ERROR-PASSIVE")));
        b[13] = 0x08;
        assert_eq!(rahmen_lesen(&b), Some(Eingang::Zustand("ERROR-WARNING")));
    }

    #[test]
    fn namen() {
        assert_eq!(name_lesen("can0").map(|x| x.0), Some(0));
        assert_eq!(name_lesen("can1@250000"), Some((1, 250_000)));
        assert_eq!(name_lesen("vcan0"), None);
        assert_eq!(name_lesen("can0@x"), None);
    }

    /// Mit echtem Adapter im Prüfmodus (Linux: nimmt dem Kernel den Adapter weg,
    /// danach neu einstecken):  VAG_USBCAN_LOOPBACK=1 cargo test --release usbcan::tests::hardware -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hardware() {
        assert!(loopback_gewuenscht(), "nur im Prüfmodus");
        println!("Adapter: {:?}", liste());
        let a = Sockel::oeffnen("can0").unwrap();
        let b = Sockel::oeffnen("can0").unwrap();
        a.set_lese_timeout(Some(Duration::from_millis(500)));
        b.set_lese_timeout(Some(Duration::from_millis(500)));
        let r = Rahmen { id: 0x7E0, erweitert: false, daten: vec![0x02, 0x10, 0x03, 0, 0, 0, 0, 0] };
        a.schreiben(&r).unwrap();
        assert_eq!(b.lesen().unwrap(), r);
        assert_eq!(a.lesen().unwrap(), r, "Prüfmodus: Adapter hört sich selbst");
        let t = Instant::now();
        for i in 0..200u32 {
            a.schreiben(&Rahmen { id: 0x700 + (i % 16), erweitert: false, daten: vec![i as u8] }).unwrap();
        }
        let mut n = 0;
        while b.lesen().is_ok() {
            n += 1;
        }
        println!("200 gesendet, {n} gelesen in {:?}, Zustand {}", t.elapsed(), a.zustand());
        assert_eq!(n, 200);
    }
}
