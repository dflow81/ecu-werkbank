//! Handy-Anzeige: kleiner Webserver im lokalen Netz, der die Live-Werte als
//! Seite zeigt (Browser auf dem Handy öffnen, gleiche WLAN).
//!
//! Nur lesend, keine Steuerung des Autos. Einzige Eingabe: bei laufender Messung
//! ein Ereignis aus einer festen Liste markieren (kommt in die Aufzeichnung).
//! Läuft in einem eigenen Thread, bis `stop`.
//! Die Adresse enthält einen zufälligen Schlüssel (`/<schlüssel>/`): wer ihn
//! nicht kennt (andere Geräte im WLAN), bekommt nur „404“.

use crate::tr;
use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Ein angezeigter Wert.
#[derive(Debug, Clone, Default)]
pub struct Tile {
    pub name: String,
    pub unit: String,
    pub value: Option<f64>,
    /// "gut" | "hinweis" | "warnung" | ""
    pub state: String,
}

#[derive(Debug, Clone, Default)]
pub struct LiveData {
    pub title: String,
    pub tiles: Vec<Tile>,
    pub alarm: String,
    /// Marker-Knöpfe auf dem Handy (leer = keine, z. B. weil keine Messung läuft)
    pub marker: Vec<String>,
    /// Vom Handy gesetzte Marker, die das Programm noch abholen muss
    pub markiert: Vec<String>,
}

pub type Shared = Arc<Mutex<LiveData>>;

pub struct Server {
    pub url: String,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Eigene IP im lokalen Netz (ohne etwas zu senden).
pub fn local_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.168.0.1:9")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// Titel der Handy-Seite: standardmäßig neutral. Kennzeichen/VIN nur, wenn
/// der Nutzer es ausdrücklich eingeschaltet hat (die Seite ist im WLAN erreichbar).
pub fn titel(fahrzeug: Option<&crate::vehicle::Vehicle>, fahrzeug_zeigen: bool) -> String {
    match fahrzeug {
        Some(v) if fahrzeug_zeigen => v.label(),
        _ => "ECUWerkbank".into(),
    }
}

/// Daten als JSON (sauber maskiert, auch Zeilenumbrüche und Steuerzeichen).
fn json(d: &LiveData) -> String {
    let tiles: Vec<serde_json::Value> = d
        .tiles
        .iter()
        .map(|t| {
            // nur bekannte Zustände (werden im Browser zur CSS-Klasse)
            let state = if matches!(t.state.as_str(), "gut" | "hinweis" | "warnung") { t.state.as_str() } else { "" };
            let value = t.value.filter(|v| v.is_finite()).map(|v| (v * 10.0).round() / 10.0);
            serde_json::json!({ "name": t.name, "unit": t.unit, "value": value, "state": state })
        })
        .collect();
    serde_json::json!({ "title": d.title, "alarm": d.alarm, "tiles": tiles, "marker": d.marker }).to_string()
}

const PAGE: &str = r#"<!doctype html><html lang="@LANG@"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>ECUWerkbank live</title>
<style>
body{margin:0;font-family:system-ui,sans-serif;background:#111;color:#eee}
h1{font-size:16px;font-weight:600;margin:12px 16px;color:#9cf}
#alarm{display:none;margin:0 16px 8px;padding:10px;border-radius:8px;background:#b22;font-weight:700}
#g{display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:10px;padding:0 16px 16px}
.t{background:#1d1f24;border-radius:12px;padding:12px;border-left:6px solid #444}
.t.gut{border-color:#2a8a45}.t.hinweis{border-color:#d98c0d}.t.warnung{border-color:#c0271f;background:#2a1414}
.n{font-size:13px;color:#aaa}.v{font-size:34px;font-weight:700;margin-top:4px}.u{font-size:14px;color:#aaa;margin-left:4px}
#s{font-size:11px;color:#666;margin:0 16px 16px}
#m{display:flex;flex-wrap:wrap;gap:8px;padding:0 16px 12px}
#m button{font-size:16px;padding:12px 14px;border-radius:10px;border:0;background:#5a2a78;color:#fff}
</style></head><body><h1 id="h">ECUWerkbank</h1><div id="alarm"></div><div id="m"></div><div id="g"></div><div id="s">@VERBINDE@</div>
<script>
let mk='';
async function marke(i,b){try{const r=await fetch('marker?n='+i,{method:'POST',cache:'no-store'});b.textContent=(r.ok?'✓ ':'✗ ')+b.dataset.n;}catch(e){b.textContent='✗ '+b.dataset.n;}setTimeout(()=>{b.textContent='📍 '+b.dataset.n;},1500);}
function knoepfe(m){const k=JSON.stringify(m||[]);if(k===mk)return;mk=k;document.getElementById('m').replaceChildren(...(m||[]).map((n,i)=>{const b=document.createElement('button');b.dataset.n=n;b.textContent='📍 '+n;b.onclick=()=>marke(i,b);return b;}));}
async function tick(){try{const r=await fetch('api',{cache:'no-store'});const d=await r.json();
document.getElementById('h').textContent=d.title||'ecu-werkbank';knoepfe(d.marker);
const a=document.getElementById('alarm');a.style.display=d.alarm?'block':'none';a.textContent=d.alarm;
const el=(tag,cls,text)=>{const e=document.createElement(tag);e.className=cls;if(text!==undefined)e.textContent=text;return e;};
document.getElementById('g').replaceChildren(...d.tiles.map(t=>{const k=el('div','t');if(['gut','hinweis','warnung'].includes(t.state))k.classList.add(t.state);
k.append(el('div','n',t.name));const v=el('div','v',t.value===null?'—':t.value.toLocaleString('@LOCALE@'));v.append(el('span','u',t.unit));k.append(v);return k;}));
document.getElementById('s').textContent='@AKTUALISIERT@ '+new Date().toLocaleTimeString('@LOCALE@');}catch(e){document.getElementById('s').textContent='@KEINE@';}}
setInterval(tick,500);tick();
</script></body></html>"#;

/// Die Handy-Seite in der eingestellten Sprache.
fn seite() -> String {
    let sprache = crate::i18n::sprache();
    let locale = match sprache.as_str() {
        "de" => "de-DE".to_string(),
        "en" => "en-GB".to_string(),
        s => s.to_string(),
    };
    // Texte ohne Anführungszeichen/Backslash, damit das JavaScript gültig bleibt
    let js = |t: String| t.replace(['\'', '"', '\\', '<'], "");
    PAGE.replace("@LANG@", &js(sprache.clone()))
        .replace("@LOCALE@", &js(locale))
        .replace("@VERBINDE@", &js(tr!("verbinde…")))
        .replace("@AKTUALISIERT@", &js(tr!("aktualisiert")))
        .replace("@KEINE@", &js(tr!("keine Verbindung")))
}

/// Server auf `port` starten (0 = beliebig). Liefert die Adresse fürs Handy.
pub fn serve(port: u16, data: Shared) -> Result<Server> {
    let listener = TcpListener::bind(("0.0.0.0", port)).with_context(|| tr!("Port {port} belegt?", port = port))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let schluessel = zufall_schluessel();
    let pfad = format!("/{schluessel}/");
    std::thread::spawn(move || {
        while !s2.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut sock, _)) => {
                    let _ = sock.set_nonblocking(false);
                    let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    // Anfrage bis zum Kopfende lesen (kann in mehreren Stücken kommen)
                    let mut buf = Vec::with_capacity(1024);
                    let mut chunk = [0u8; 1024];
                    while buf.len() < 8192 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                    let req = String::from_utf8_lossy(&buf);
                    let methode = req.split_whitespace().next().unwrap_or("");
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    let (status, ctype, body) = match path.strip_prefix(pfad.as_str()) {
                        Some(r) if r.starts_with("api") => ("200 OK", "application/json", json(&data.lock().unwrap_or_else(|e| e.into_inner()))),
                        Some(r) if r.starts_with("marker") => match (methode, marker_nummer(r)) {
                            ("POST", Some(n)) => {
                                let mut d = data.lock().unwrap_or_else(|e| e.into_inner());
                                // nur ein Knopf, den das Programm gerade anbietet
                                match d.marker.get(n).cloned() {
                                    Some(m) => {
                                        d.markiert.push(m);
                                        ("200 OK", "text/plain", "ok".to_string())
                                    }
                                    None => ("409 Conflict", "text/plain", "keine Messung".to_string()),
                                }
                            }
                            _ => ("400 Bad Request", "text/plain", "400".to_string()),
                        },
                        Some(_) => ("200 OK", "text/html; charset=utf-8", seite()),
                        None => ("404 Not Found", "text/plain", "404".to_string()),
                    };
                    let _ = write!(
                        sock,
                        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(30)),
            }
        }
    });
    Ok(Server { url: crate::platzhalter!("http://{a}:{port}/{s}/", a = local_ip(), port = port, s = schluessel), stop })
}

/// Nummer aus `marker?n=2`.
fn marker_nummer(r: &str) -> Option<usize> {
    r.strip_prefix("marker?n=")?.parse().ok()
}

/// Zufälliger Schlüssel (16 Hex-Zeichen) aus dem Zufall des Betriebssystems
/// (über die zufällig gesetzten Startwerte von `RandomState`).
fn zufall_schluessel() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_page_and_json() {
        let data: Shared = Arc::new(Mutex::new(LiveData {
            title: "B XY 123".into(),
            tiles: vec![Tile { name: "Drehzahl".into(), unit: "1/min".into(), value: Some(812.5), state: "gut".into() }],
            alarm: String::new(),
            ..Default::default()
        }));
        let srv = serve(0, data.clone()).unwrap();
        let hinten = srv.url.rsplit(':').next().unwrap();
        let (port, schluessel) = hinten.trim_end_matches('/').split_once('/').unwrap();
        let port: u16 = port.parse().unwrap();
        let anfrage = |m: &str, p: &str| {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "{m} {p} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let get = |p: &str| anfrage("GET", p);
        assert!(get("/").contains("404"), "ohne Schlüssel nichts");
        assert!(get("/api").contains("404"));
        assert!(get(&format!("/{schluessel}/")).contains("ECUWerkbank live"));
        let j = get(&format!("/{schluessel}/api"));
        assert!(j.contains("\"value\":812.5") && j.contains("\"title\":\"B XY 123\""), "{j}");
        // Marker: nur angebotene Knöpfe, nur POST, nur mit Schlüssel
        let m = format!("/{schluessel}/marker?n=0");
        assert!(anfrage("POST", &m).contains("409"), "ohne Messung keine Marker");
        data.lock().unwrap().marker = vec!["Ruckeln".into(), "Warnlampe".into()];
        assert!(anfrage("POST", &m).contains("200 OK"));
        assert!(anfrage("POST", &format!("/{schluessel}/marker?n=1")).contains("200 OK"));
        assert!(anfrage("POST", &format!("/{schluessel}/marker?n=7")).contains("409"));
        assert!(anfrage("GET", &m).contains("400"), "GET setzt nichts");
        assert!(anfrage("POST", "/marker?n=0").contains("404"));
        assert_eq!(data.lock().unwrap().markiert, ["Ruckeln", "Warnlampe"]);
        assert!(get(&format!("/{schluessel}/api")).contains("\"marker\":[\"Ruckeln\",\"Warnlampe\"]"));
        srv.stop();
    }

    #[test]
    fn namen_kommen_als_text_an() {
        let d = LiveData {
            title: "ECUWerkbank".into(),
            tiles: vec![Tile { name: "<img src=x onerror=alert(1)> \"Druck\"\nzwei".into(), unit: "</span>".into(), value: Some(f64::NAN), state: "x onclick".into() }],
            alarm: "a\tb".into(),
            ..Default::default()
        };
        let j: serde_json::Value = serde_json::from_str(&json(&d)).expect("gültiges JSON");
        assert_eq!(j["tiles"][0]["name"], "<img src=x onerror=alert(1)> \"Druck\"\nzwei");
        assert_eq!(j["tiles"][0]["state"], "", "unbekannter Zustand wird keine CSS-Klasse");
        assert!(j["tiles"][0]["value"].is_null());
        assert!(!PAGE.contains("innerHTML"), "Werte nie als HTML einsetzen");
    }

    #[test]
    fn titel_ist_neutral_ausser_freigegeben() {
        let v = crate::vehicle::Vehicle { kennzeichen: "T-ST 1".into(), ..Default::default() };
        assert_eq!(titel(Some(&v), false), "ECUWerkbank");
        assert_eq!(titel(None, true), "ECUWerkbank");
        assert!(titel(Some(&v), true).contains("T-ST 1"));
    }
}
