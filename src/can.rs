//! Roher CAN-Zugang. Unter Linux SocketCAN; auf anderen Systemen (Windows, macOS)
//! gleichnamige Typen, hinter denen ein gs_usb-Adapter (candleLight & Co.)
//! direkt über USB steht ([`crate::usbcan`]). Der übrige Code merkt keinen
//! Unterschied: ISO-TP, TP 2.0, Mitschnitt, Monitor laufen überall gleich.

#[cfg(target_os = "linux")]
pub use socketcan::{CanFrame, CanSocket, EmbeddedFrame, ExtendedId, Id, Socket, StandardId};

#[cfg(not(target_os = "linux"))]
pub use ersatz::*;

/// Gibt es auf diesem System direkten CAN-Zugang? Linux: SocketCAN, sonst gs_usb über USB.
pub const VERFUEGBAR: bool = true;

/// Name des direkten CAN-Zugangs für die Auswahl oben.
pub fn anzeigename() -> String {
    if cfg!(target_os = "linux") {
        crate::tr!("CAN-Adapter")
    } else {
        crate::tr!("USB-CAN (candleLight)")
    }
}

#[cfg(not(target_os = "linux"))]
mod ersatz {
    use std::io;
    use std::time::Duration;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct StandardId(u16);
    impl StandardId {
        pub fn new(raw: u16) -> Option<Self> {
            (raw <= 0x7FF).then_some(Self(raw))
        }
        pub fn as_raw(&self) -> u16 {
            self.0
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ExtendedId(u32);
    impl ExtendedId {
        pub fn new(raw: u32) -> Option<Self> {
            (raw <= 0x1FFF_FFFF).then_some(Self(raw))
        }
        pub fn as_raw(&self) -> u32 {
            self.0
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Id {
        Standard(StandardId),
        Extended(ExtendedId),
    }
    impl From<StandardId> for Id {
        fn from(s: StandardId) -> Self {
            Id::Standard(s)
        }
    }
    impl From<ExtendedId> for Id {
        fn from(e: ExtendedId) -> Self {
            Id::Extended(e)
        }
    }

    #[derive(Debug, Clone)]
    pub struct CanFrame {
        id: Id,
        data: Vec<u8>,
    }

    pub trait EmbeddedFrame: Sized {
        fn new(id: impl Into<Id>, data: &[u8]) -> Option<Self>;
        fn id(&self) -> Id;
        fn data(&self) -> &[u8];
    }
    impl EmbeddedFrame for CanFrame {
        fn new(id: impl Into<Id>, data: &[u8]) -> Option<Self> {
            (data.len() <= 8).then(|| CanFrame { id: id.into(), data: data.to_vec() })
        }
        fn id(&self) -> Id {
            self.id
        }
        fn data(&self) -> &[u8] {
            &self.data
        }
    }

    /// Socket auf einem USB-CAN-Adapter (gs_usb).
    pub struct CanSocket(crate::usbcan::Sockel);

    impl CanSocket {
        /// CAN-Zustand des Adapters („ERROR-ACTIVE“, „BUS-OFF“ …).
        pub fn zustand(&self) -> &'static str {
            self.0.zustand()
        }
    }

    fn zeit(t: Duration) -> Option<Duration> {
        (!t.is_zero()).then_some(t)
    }

    pub trait Socket: Sized {
        fn open(iface: &str) -> io::Result<Self>;
        fn read_frame(&self) -> io::Result<CanFrame>;
        fn write_frame(&self, frame: &CanFrame) -> io::Result<()>;
        fn set_read_timeout(&self, t: Duration) -> io::Result<()>;
        fn set_write_timeout(&self, t: Duration) -> io::Result<()>;
        fn set_nonblocking(&self, an: bool) -> io::Result<()>;
    }
    impl Socket for CanSocket {
        fn open(iface: &str) -> io::Result<Self> {
            crate::usbcan::Sockel::oeffnen(iface).map(CanSocket)
        }
        fn read_frame(&self) -> io::Result<CanFrame> {
            let r = self.0.lesen()?;
            let id: Id = if r.erweitert { ExtendedId(r.id).into() } else { StandardId(r.id as u16).into() };
            Ok(CanFrame { id, data: r.daten })
        }
        fn write_frame(&self, frame: &CanFrame) -> io::Result<()> {
            let (id, erweitert) = match frame.id {
                Id::Standard(s) => (u32::from(s.0), false),
                Id::Extended(e) => (e.0, true),
            };
            self.0.schreiben(&crate::usbcan::Rahmen { id, erweitert, daten: frame.data.clone() })
        }
        fn set_read_timeout(&self, t: Duration) -> io::Result<()> {
            self.0.set_lese_timeout(zeit(t));
            Ok(())
        }
        fn set_write_timeout(&self, t: Duration) -> io::Result<()> {
            self.0.set_schreib_timeout(zeit(t));
            Ok(())
        }
        fn set_nonblocking(&self, an: bool) -> io::Result<()> {
            self.0.set_nicht_blockieren(an);
            Ok(())
        }
    }
}
