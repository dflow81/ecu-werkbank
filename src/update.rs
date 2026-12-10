//! Programm-Update von den GitHub-Releases.
//!
//! Nachsehen: `releases/latest` über die GitHub-API (nur lesen, ohne Konto).
//! Einspielen: passende Datei zur Installationsart laden, gegen die
//! `SHA256SUMS.txt` des Releases prüfen und erst dann einsetzen:
//!
//! - AppImage: neue Datei neben die alte schreiben und darüber umbenennen
//!   (der laufende Prozess behält die alte Datei, Verknüpfungen bleiben gültig)
//! - .deb (`/usr/bin`): `pkexec apt-get install` (fragt nach dem Passwort)
//! - Windows-ZIP: mit `tar` entpacken (ab Windows 10 dabei) und **gestuft**
//!   einspielen ([`ordner_einspielen`]): die neue Fassung liegt erst vollständig
//!   in `<Programmordner>/.ecu-werkbank-update/neu`, ein Protokoll beschreibt den
//!   Tausch; jede ersetzte Datei (auch die laufende `.exe`) wird nach `…/alt`
//!   verschoben. Scheitert ein Schritt, wird sofort zurückgetauscht; bricht der
//!   Rechner mittendrin ab, stellt der nächste Start den vorigen Stand her
//!   ([`aufraeumen`]). Entfernt wird beim Start nur, was ein abgeschlossenes
//!   Update laut Protokoll hinterlassen hat
//! - Mac-ZIP: mit `ditto` entpacken, `.app` austauschen
//! - selbst gebaut (`install.sh`, `cargo`): nur Hinweis, nichts wird ersetzt
//!
//! Geladen wird mit `curl` (Linux, Mac, Windows 10+). Ohne Internet schlägt das
//! Nachsehen still fehl — am Auto stört es nicht. Das Programm fragt nie von
//! selbst während einer Diagnose; die Oberfläche sieht beim Start höchstens
//! einmal am Tag nach (abschaltbar), installiert wird nur auf Klick.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::tr;

/// Woher die Releases kommen.
pub const REPO: &str = "dflow81/ecu-werkbank";

fn api_url() -> String {
    // für Tests gegen einen eigenen Server
    std::env::var("VAG_UPDATE_API").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases/latest"))
}

/// Eine veröffentlichte Version.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    /// ohne führendes „v“, z. B. „1.3.3“
    pub version: String,
    /// Text des Releases (Was ist neu)
    pub notizen: String,
    /// Seite des Releases im Browser
    pub seite: String,
    pub dateien: Vec<Datei>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Datei {
    pub name: String,
    pub url: String,
    pub groesse: u64,
}

/// Wie dieses Programm installiert ist — davon hängt ab, was ersetzt wird.
#[derive(Debug, Clone, PartialEq)]
pub enum Art {
    AppImage(PathBuf),
    Deb,
    /// Ordner mit den .exe
    Windows(PathBuf),
    /// das .app-Bündel
    Mac(PathBuf),
    /// install.sh, cargo run … — kann nicht automatisch ersetzt werden
    Selbst(PathBuf),
}

/// Installationsart des laufenden Programms.
pub fn art() -> Art {
    let exe = std::env::current_exe().unwrap_or_default();
    art_aus(&exe, std::env::var_os("APPIMAGE").map(PathBuf::from))
}

fn art_aus(exe: &Path, appimage: Option<PathBuf>) -> Art {
    if cfg!(windows) {
        return Art::Windows(exe.parent().map(Path::to_path_buf).unwrap_or_default());
    }
    if cfg!(target_os = "macos") {
        return match exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")) {
            Some(app) => Art::Mac(app.to_path_buf()),
            None => Art::Selbst(exe.to_path_buf()),
        };
    }
    if let Some(a) = appimage.filter(|a| a.is_absolute()) {
        return Art::AppImage(a);
    }
    if exe.starts_with("/usr/bin") {
        return Art::Deb;
    }
    Art::Selbst(exe.to_path_buf())
}

impl Art {
    /// Passt diese Release-Datei zu dieser Installation?
    pub fn passt(&self, name: &str) -> bool {
        let arch = std::env::consts::ARCH;
        match self {
            Art::AppImage(_) => name.ends_with(&format!("-{arch}.AppImage")),
            Art::Deb => name.ends_with(match arch {
                "aarch64" => "_arm64.deb",
                _ => "_amd64.deb",
            }),
            Art::Windows(_) => name.ends_with(&format!("-windows-{arch}.zip")),
            Art::Mac(_) => name.ends_with("-macos.zip"),
            Art::Selbst(_) => false,
        }
    }

    /// Für die Anzeige: was ist installiert, was passiert beim Update?
    pub fn beschreibung(&self) -> String {
        match self {
            Art::AppImage(p) => tr!("AppImage {a} — wird ersetzt", a = p.display()),
            Art::Deb => tr!("Debian-Paket (/usr/bin) — Installation fragt nach dem Passwort"),
            Art::Windows(p) => tr!("Windows-Ordner {a} — Programmdateien werden ersetzt", a = p.display()),
            Art::Mac(p) => tr!("Mac-Programm {a} — wird ersetzt", a = p.display()),
            Art::Selbst(p) => tr!("selbst gebaut ({a}) — bitte mit git pull und ./packaging/install.sh aktualisieren", a = p.display()),
        }
    }

    pub fn automatisch_moeglich(&self) -> bool {
        !matches!(self, Art::Selbst(_))
    }
}

// ---------------------------------------------------------------- Versionen

/// „v1.3.2“, „1.3.2“ → (1, 3, 2); Zusätze wie „-rc1“ zählen nicht.
pub fn version_teile(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let kern = v.split(['-', '+']).next()?;
    let mut it = kern.split('.').map(|t| t.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next().unwrap_or(Ok(0)).ok()?;
    let c = it.next().unwrap_or(Ok(0)).ok()?;
    Some((a, b, c))
}

/// Ist `neu` neuer als `alt`?
pub fn ist_neuer(neu: &str, alt: &str) -> bool {
    matches!((version_teile(neu), version_teile(alt)), (Some(n), Some(a)) if n > a)
}

pub fn installiert() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

// ---------------------------------------------------------------- Laden

fn curl() -> Command {
    let mut c = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: kein Konsolenfenster
    }
    c.args(["-fsSL", "--proto", "=https", "--tlsv1.2", "-A", "ecu-werkbank-update"]);
    c
}

fn curl_fehler(o: &std::process::Output) -> String {
    let s = String::from_utf8_lossy(&o.stderr).trim().to_string();
    if s.is_empty() {
        tr!("curl beendet mit {a}", a = o.status)
    } else {
        s
    }
}

fn laden_text(url: &str, sekunden: u32) -> Result<Vec<u8>> {
    let mut c = curl();
    if url.starts_with("http://127.0.0.1") {
        c.args(["--proto", "=http,https"]);
    }
    let o = c
        .args(["--max-time", &sekunden.to_string(), "-H", "Accept: application/vnd.github+json", url])
        .output()
        .map_err(|e| anyhow::anyhow!(tr!("curl nicht gefunden ({e}) — ohne curl kein automatisches Update", e = e)))?;
    if !o.status.success() {
        bail!(tr!("Keine Verbindung zu GitHub: {a}", a = curl_fehler(&o)));
    }
    Ok(o.stdout)
}

fn laden_datei(url: &str, ziel: &Path) -> Result<()> {
    let mut c = curl();
    if url.starts_with("http://127.0.0.1") {
        c.args(["--proto", "=http,https"]);
    }
    let o = c
        .args(["--max-time", "1800", "-o"])
        .arg(ziel)
        .arg(url)
        .output()
        .map_err(|e| anyhow::anyhow!(tr!("curl nicht gefunden ({e}) — ohne curl kein automatisches Update", e = e)))?;
    if !o.status.success() {
        bail!(tr!("Herunterladen fehlgeschlagen: {a}", a = curl_fehler(&o)));
    }
    Ok(())
}

/// Antwort von `releases/latest` lesen.
pub fn release_aus_json(json: &[u8]) -> Result<Release> {
    let v: serde_json::Value = serde_json::from_slice(json).context(tr!("Antwort von GitHub ist kein JSON"))?;
    let tag = v["tag_name"].as_str().unwrap_or_default();
    if tag.is_empty() || version_teile(tag).is_none() {
        bail!(tr!("GitHub nennt keine Versionsnummer (Antwort: {a})", a = v["message"].as_str().unwrap_or("?")));
    }
    let dateien = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| {
                    Some(Datei {
                        name: d["name"].as_str()?.to_string(),
                        url: d["browser_download_url"].as_str()?.to_string(),
                        groesse: d["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notizen: v["body"].as_str().unwrap_or_default().replace("\r\n", "\n"),
        seite: v["html_url"].as_str().unwrap_or_default().to_string(),
        dateien,
    })
}

/// Neueste veröffentlichte Version bei GitHub (ohne Vorabversionen).
pub fn neueste() -> Result<Release> {
    release_aus_json(&laden_text(&api_url(), 15)?)
}

/// Neuere Version als die laufende? `None` = aktuell.
pub fn pruefen() -> Result<Option<Release>> {
    let r = neueste()?;
    Ok(ist_neuer(&r.version, installiert()).then_some(r))
}

// ---------------------------------------------------------------- Prüfsumme

/// Erwartete SHA-256 aus einer `sha256sum`-Liste („<hex>  <name>“ oder „<hex> *<name>“).
pub fn summe_fuer(liste: &str, name: &str) -> Option<[u8; 32]> {
    liste.lines().find_map(|z| {
        let (hex, n) = z.trim().split_once(char::is_whitespace)?;
        if n.trim().trim_start_matches('*') != name || hex.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(out)
    })
}

/// SHA-256 (FIPS 180-4).
pub fn sha256(daten: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut m = daten.to_vec();
    let bits = (daten.len() as u64).wrapping_mul(8);
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&bits.to_be_bytes());
    for block in m.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------- Einspielen

/// Ergebnis eines eingespielten Updates.
#[derive(Debug, Clone)]
pub struct Ergebnis {
    pub version: String,
    /// was nach dem Neustart gestartet wird (Oberfläche)
    pub neustart: Option<PathBuf>,
}

/// Passende Datei laden, prüfen, einspielen. `fortschritt` bekommt kurze Meldungen.
pub fn installieren(r: &Release, mut fortschritt: impl FnMut(String)) -> Result<Ergebnis> {
    let art = art();
    if !art.automatisch_moeglich() {
        bail!(art.beschreibung());
    }
    let datei = r
        .dateien
        .iter()
        .find(|d| art.passt(&d.name))
        .ok_or_else(|| anyhow::anyhow!(tr!("Im Release {a} gibt es keine passende Datei für diese Installation.", a = r.version)))?;
    let summen = r
        .dateien
        .iter()
        .find(|d| d.name.starts_with("SHA256SUMS"))
        .ok_or_else(|| anyhow::anyhow!(tr!("Im Release {a} fehlt die Prüfsummen-Liste — Update abgebrochen.", a = r.version)))?;
    fortschritt(tr!("Prüfsummen laden …"));
    let liste = String::from_utf8_lossy(&laden_text(&summen.url, 60)?).into_owned();
    let soll = summe_fuer(&liste, &datei.name).ok_or_else(|| anyhow::anyhow!(tr!("Für {a} steht keine Prüfsumme im Release — Update abgebrochen.", a = datei.name)))?;

    let ordner = std::env::temp_dir().join(format!("ecu-werkbank-update-{}", r.version));
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(&ordner).with_context(|| tr!("Ordner anlegen: {a}", a = ordner.display()))?;
    let pfad = ordner.join(&datei.name);
    fortschritt(tr!("{a} laden ({b} MB) …", a = datei.name, b = datei.groesse / 1_000_000));
    laden_datei(&datei.url, &pfad)?;
    fortschritt(tr!("Prüfsumme prüfen …"));
    let daten = std::fs::read(&pfad).with_context(|| tr!("Lesen: {a}", a = pfad.display()))?;
    let ist = sha256(&daten);
    if ist != soll {
        let _ = std::fs::remove_file(&pfad);
        bail!(tr!("Prüfsumme stimmt nicht ({a} statt {b}) — Datei verworfen, nichts geändert.", a = hex(&ist), b = hex(&soll)));
    }
    drop(daten);
    fortschritt(tr!("Einspielen …"));
    let neustart = match &art {
        Art::AppImage(ziel) => appimage_ersetzen(&pfad, ziel)?,
        Art::Deb => deb_installieren(&pfad)?,
        Art::Windows(dir) => windows_ersetzen(&pfad, &ordner, dir)?,
        Art::Mac(app) => mac_ersetzen(&pfad, &ordner, app)?,
        Art::Selbst(_) => unreachable!("vorher abgefangen"),
    };
    if !matches!(art, Art::Deb) {
        let _ = std::fs::remove_dir_all(&ordner);
    }
    Ok(Ergebnis { version: r.version.clone(), neustart })
}

fn appimage_ersetzen(neu: &Path, ziel: &Path) -> Result<Option<PathBuf>> {
    let dir = ziel.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(".ecu-werkbank-update.AppImage");
    std::fs::copy(neu, &tmp).with_context(|| tr!("Kann nicht in {a} schreiben — liegt das AppImage in einem fremden Ordner?", a = dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    // Umbenennen ersetzt in einem Schritt; das laufende Programm behält die alte Datei
    std::fs::rename(&tmp, ziel).with_context(|| tr!("Ersetzen: {a}", a = ziel.display()))?;
    Ok(Some(ziel.to_path_buf()))
}

fn deb_installieren(deb: &Path) -> Result<Option<PathBuf>> {
    // apt braucht einen Pfad mit „/“; der Ordner muss für _apt lesbar sein
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(d) = deb.parent() {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::set_permissions(deb, std::fs::Permissions::from_mode(0o644));
    }
    let st = Command::new("pkexec").args(["apt-get", "install", "-y"]).arg(deb).status();
    match st {
        Ok(s) if s.success() => Ok(Some(PathBuf::from("/usr/bin/ecu-werkbank-gui"))),
        Ok(s) if s.code() == Some(126) || s.code() == Some(127) => bail!(tr!("Passwort-Abfrage abgebrochen. Von Hand: sudo apt install {a}", a = deb.display())),
        Ok(s) => bail!(tr!("Installation fehlgeschlagen ({a}). Von Hand: sudo apt install {b}", a = s, b = deb.display())),
        Err(_) => bail!(tr!("pkexec fehlt. Bitte im Terminal: sudo apt install {a}", a = deb.display())),
    }
}

/// Einzigen Unterordner (das Release legt alles in „ecu-werkbank-<version>-…/“) finden.
fn inhalt(entpackt: &Path, endung: Option<&str>) -> Result<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(entpackt)?.flatten().map(|e| e.path()).collect();
    v.sort();
    let p = v.into_iter().find(|p| p.is_dir()).ok_or_else(|| anyhow::anyhow!(tr!("Das ZIP enthält keinen Programmordner.")))?;
    if let Some(e) = endung {
        let mut w: Vec<PathBuf> = std::fs::read_dir(&p)?.flatten().map(|e| e.path()).collect();
        w.sort();
        return w.into_iter().find(|x| x.extension().is_some_and(|x| x == e)).ok_or_else(|| anyhow::anyhow!(tr!("Das ZIP enthält kein .{a}.", a = e)));
    }
    Ok(p)
}

fn windows_ersetzen(zip: &Path, ordner: &Path, ziel: &Path) -> Result<Option<PathBuf>> {
    let entpackt = ordner.join("entpackt");
    std::fs::create_dir_all(&entpackt)?;
    let mut c = Command::new("tar");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let st = c.arg("-xf").arg(zip).arg("-C").arg(&entpackt).status().map_err(|e| anyhow::anyhow!(tr!("Entpacken (tar) nicht möglich: {e}", e = e)))?;
    if !st.success() {
        bail!(tr!("Entpacken fehlgeschlagen ({a}).", a = st));
    }
    let quelle = inhalt(&entpackt, None)?;
    ordner_einspielen(&quelle, ziel, &ordner.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())?;
    Ok(Some(ziel.join(if cfg!(windows) { "ecu-werkbank-gui.exe" } else { "ecu-werkbank-gui" })))
}

/// Ordner für Stufe, Sicherung und Protokoll eines Updates im Programmordner.
const UPDATE_ORDNER: &str = ".ecu-werkbank-update";

/// Protokoll eines Ordner-Updates (`<Programmordner>/.ecu-werkbank-update/zustand.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Protokoll {
    version: String,
    /// "laeuft" = Tausch begonnen, "fertig" = vollständig getauscht
    zustand: String,
    /// relative Pfade aller neuen Dateien; `gesichert` = vorher vorhanden, liegt in `alt/`
    datei: Vec<ProtokollDatei>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProtokollDatei {
    pfad: String,
    gesichert: bool,
}

fn protokoll_schreiben(u: &Path, p: &Protokoll) -> Result<()> {
    let tmp = u.join("zustand.toml.neu");
    std::fs::write(&tmp, toml::to_string(p)?)?;
    std::fs::rename(&tmp, u.join("zustand.toml"))?;
    Ok(())
}

fn dateien_unter(d: &Path, basis: &Path, v: &mut Vec<String>) -> Result<()> {
    for e in std::fs::read_dir(d)?.flatten() {
        let p = e.path();
        if p.is_dir() {
            dateien_unter(&p, basis, v)?;
        } else if let Ok(r) = p.strip_prefix(basis) {
            v.push(r.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Test: Fehler vor dem Tausch der n-ten Datei auslösen.
    static FEHLER_BEI_DATEI: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Test: nach der n-ten Datei „abstürzen“ (ohne Zurücktauschen aufhören).
    static ABSTURZ_NACH_DATEI: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Neue Fassung aus `quelle` gestuft nach `ziel` einspielen (siehe Moduldoku).
/// Andere Dateien im Programmordner bleiben. Fehler: alles zurück, `ziel` wie vorher.
#[cfg_attr(not(test), allow(clippy::unused_enumerate_index))]
fn ordner_einspielen(quelle: &Path, ziel: &Path, version: &str) -> Result<()> {
    // ein offenes Update von früher zuerst bereinigen
    offenes_update_beheben(ziel)?;
    let u = ziel.join(UPDATE_ORDNER);
    let _ = std::fs::remove_dir_all(&u);
    let (stufe, sicherung) = (u.join("neu"), u.join("alt"));
    // 1. vollständig vorstufen (im Programmordner = gleiches Laufwerk, Umbenennen geht)
    let mut liste = Vec::new();
    let vorstufen = (|| -> Result<()> {
        dateien_unter(quelle, quelle, &mut liste)?;
        liste.sort();
        for r in &liste {
            let nach = stufe.join(r);
            std::fs::create_dir_all(nach.parent().expect("Datei hat Ordner"))?;
            std::fs::copy(quelle.join(r), &nach).with_context(|| tr!("Schreiben: {a}", a = nach.display()))?;
            let d = ziel.join(r);
            if d.is_dir() {
                bail!(tr!("Kann {a} nicht ersetzen: dort ist ein Ordner.", a = d.display()));
            }
        }
        Ok(())
    })();
    if let Err(e) = vorstufen {
        let _ = std::fs::remove_dir_all(&u);
        return Err(e.context(tr!("Update nicht eingespielt — die installierte Version ist unverändert")));
    }
    let mut prot = Protokoll {
        version: version.to_string(),
        zustand: "laeuft".into(),
        datei: liste.iter().map(|r| ProtokollDatei { pfad: r.clone(), gesichert: ziel.join(r).exists() }).collect(),
    };
    protokoll_schreiben(&u, &prot)?;
    // 2. tauschen: vorhandene Datei nach alt/, neue aus der Stufe an ihren Platz
    for (_i, d) in prot.datei.iter().enumerate() {
        #[cfg(test)]
        if FEHLER_BEI_DATEI.with(|f| f.get()) == Some(_i) {
            let e = anyhow::anyhow!("Testfehler vor Datei {_i}");
            return Err(match zuruecktauschen(ziel, &u, &prot) {
                Ok(()) => e.context(tr!("Update abgebrochen — die vorige Version ist wiederhergestellt")),
                Err(z) => e.context(tr!("Update abgebrochen, Zurücktauschen unvollständig ({a}); der nächste Start versucht es erneut", a = format!("{z:#}"))),
            });
        }
        let schritt = (|| -> Result<()> {
            let nach = ziel.join(&d.pfad);
            if d.gesichert {
                let s = sicherung.join(&d.pfad);
                std::fs::create_dir_all(s.parent().expect("Datei hat Ordner"))?;
                std::fs::rename(&nach, &s).with_context(|| tr!("Kann {a} nicht ersetzen (Schreibrechte?)", a = nach.display()))?;
            }
            std::fs::create_dir_all(nach.parent().expect("Datei hat Ordner"))?;
            std::fs::rename(stufe.join(&d.pfad), &nach).with_context(|| tr!("Schreiben: {a}", a = nach.display()))?;
            Ok(())
        })();
        if let Err(e) = schritt {
            return Err(match zuruecktauschen(ziel, &u, &prot) {
                Ok(()) => e.context(tr!("Update abgebrochen — die vorige Version ist wiederhergestellt")),
                Err(z) => e.context(tr!("Update abgebrochen, Zurücktauschen unvollständig ({a}); der nächste Start versucht es erneut", a = format!("{z:#}"))),
            });
        }
        #[cfg(test)]
        if ABSTURZ_NACH_DATEI.with(|f| f.get()) == Some(_i) {
            bail!("Testabsturz nach Datei {_i}");
        }
    }
    // 3. fertig: alt/ darf der nächste Start entfernen
    prot.zustand = "fertig".into();
    protokoll_schreiben(&u, &prot)?;
    let _ = std::fs::remove_dir_all(&stufe);
    Ok(())
}

/// Getauschte Dateien zurück: neue weg (in die Stufe), gesicherte an ihren Platz.
/// Danach ist das Update spurlos weg.
fn zuruecktauschen(ziel: &Path, u: &Path, prot: &Protokoll) -> Result<()> {
    let (stufe, sicherung) = (u.join("neu"), u.join("alt"));
    let mut fehler = Vec::new();
    for d in prot.datei.iter().rev() {
        let (nach, s, st) = (ziel.join(&d.pfad), sicherung.join(&d.pfad), stufe.join(&d.pfad));
        // schon getauscht? (neue Datei steht nicht mehr in der Stufe)
        if st.exists() {
            continue;
        }
        if nach.exists() {
            // die laufende .exe lässt sich unter Windows umbenennen, aber nicht löschen
            let _ = std::fs::create_dir_all(st.parent().expect("Datei hat Ordner"));
            if let Err(e) = std::fs::rename(&nach, &st) {
                fehler.push(format!("{}: {e}", nach.display()));
                continue;
            }
        }
        if d.gesichert && s.exists() {
            if let Err(e) = std::fs::rename(&s, &nach) {
                fehler.push(format!("{}: {e}", nach.display()));
            }
        }
    }
    if !fehler.is_empty() {
        bail!(fehler.join("; "));
    }
    let _ = std::fs::remove_dir_all(u);
    Ok(())
}

/// Was der Start mit einem Update-Rest gemacht hat.
#[derive(Debug, Clone, PartialEq)]
pub enum Aufgeraeumt {
    Nichts,
    /// abgeschlossenes Update: Sicherung des vorigen Stands entfernt
    Abgeschlossen(String),
    /// unterbrochenes Update: vorige Version wiederhergestellt (Neustart empfohlen)
    Wiederhergestellt(String),
}

/// Update-Rest im Programmordner behandeln: abgeschlossen → Sicherung entfernen;
/// unterbrochen → vorigen Stand wiederherstellen.
fn offenes_update_beheben(ziel: &Path) -> Result<Aufgeraeumt> {
    let u = ziel.join(UPDATE_ORDNER);
    let Ok(text) = std::fs::read_to_string(u.join("zustand.toml")) else {
        // ohne Protokoll: nur eine Stufe, die nie getauscht wurde
        if u.is_dir() {
            std::fs::remove_dir_all(&u)?;
        }
        return Ok(Aufgeraeumt::Nichts);
    };
    let prot: Protokoll = toml::from_str(&text).context(tr!("Update-Protokoll lesen"))?;
    if prot.zustand == "fertig" {
        // die alte .exe ist gerade erst frei geworden: notfalls beim nächsten Start
        let _ = std::fs::remove_dir_all(&u);
        return Ok(Aufgeraeumt::Abgeschlossen(prot.version));
    }
    zuruecktauschen(ziel, &u, &prot)?;
    Ok(Aufgeraeumt::Wiederhergestellt(prot.version))
}

/// Nach einem Update beim Start aufrufen: Reste eines abgeschlossenen Updates
/// entfernen, ein unterbrochenes rückgängig machen. Von älteren Versionen
/// hinterlassene `<datei>.alt` werden nur entfernt, wenn `<datei>` daneben liegt.
pub fn aufraeumen() -> Aufgeraeumt {
    let Art::Windows(dir) = art() else { return Aufgeraeumt::Nichts };
    let r = offenes_update_beheben(&dir).unwrap_or(Aufgeraeumt::Nichts);
    let mut stapel = vec![dir];
    while let Some(d) = stapel.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != UPDATE_ORDNER) {
                    stapel.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "alt") && p.with_extension("").is_file() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    r
}

fn alt_name(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".alt");
    PathBuf::from(s)
}

fn mac_ersetzen(zip: &Path, ordner: &Path, app: &Path) -> Result<Option<PathBuf>> {
    let entpackt = ordner.join("entpackt");
    std::fs::create_dir_all(&entpackt)?;
    let st = Command::new("ditto").args(["-x", "-k"]).arg(zip).arg(&entpackt).status().map_err(|e| anyhow::anyhow!(tr!("Entpacken (ditto) nicht möglich: {e}", e = e)))?;
    if !st.success() {
        bail!(tr!("Entpacken fehlgeschlagen ({a}).", a = st));
    }
    let neu = inhalt(&entpackt, Some("app"))?;
    let neben = alt_name(app).with_extension("neu");
    let _ = std::fs::remove_dir_all(&neben);
    // ditto kopiert über Laufwerksgrenzen und erhält Rechte und Signatur
    let st = Command::new("ditto").arg(&neu).arg(&neben).status()?;
    if !st.success() {
        bail!(tr!("Kann nicht neben {a} schreiben (Schreibrechte?)", a = app.display()));
    }
    let alt = alt_name(app);
    let _ = std::fs::remove_dir_all(&alt);
    std::fs::rename(app, &alt).with_context(|| tr!("Ersetzen: {a}", a = app.display()))?;
    if let Err(e) = std::fs::rename(&neben, app) {
        let _ = std::fs::rename(&alt, app);
        bail!(tr!("Ersetzen: {a}: {e}", a = app.display(), e = e));
    }
    let _ = std::fs::remove_dir_all(&alt);
    Ok(Some(app.to_path_buf()))
}

/// Neue Version starten (die laufende beendet sich danach selbst).
pub fn neu_starten(e: &Ergebnis) -> Result<()> {
    let Some(p) = &e.neustart else { bail!(tr!("Bitte das Programm von Hand neu starten.")) };
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-n").arg(p);
        c
    } else {
        Command::new(p)
    };
    c.spawn().with_context(|| tr!("Starten: {a}", a = p.display()))?;
    Ok(())
}

// ---------------------------------------------------------------- Einstellung

/// Gespeicherte Wahl (Datenordner/update.toml).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Einstellung {
    /// beim Start nachsehen (höchstens einmal am Tag)
    #[serde(default = "ja")]
    pub automatisch: bool,
    /// Unix-Zeit des letzten erfolgreichen Nachsehens
    #[serde(default)]
    pub zuletzt: u64,
    /// diese Version nicht mehr melden
    #[serde(default)]
    pub ausgelassen: String,
}

fn ja() -> bool {
    true
}

impl Default for Einstellung {
    fn default() -> Self {
        Self { automatisch: true, zuletzt: 0, ausgelassen: String::new() }
    }
}

impl Einstellung {
    pub fn faellig(&self, jetzt: u64) -> bool {
        self.automatisch && jetzt.saturating_sub(self.zuletzt) >= 86_400
    }
}

fn pfad() -> PathBuf {
    crate::history::data_dir().join("update.toml")
}

pub fn laden() -> Einstellung {
    crate::ablage::lesen(pfad()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
}

pub fn speichern(e: &Einstellung) -> Result<()> {
    let p = pfad();
    std::fs::create_dir_all(p.parent().expect("hat Eltern"))?;
    crate::ablage::schreiben(&p, toml::to_string(e)?).with_context(|| tr!("Schreiben: {a}", a = p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versionen() {
        assert_eq!(version_teile("v1.3.2"), Some((1, 3, 2)));
        assert_eq!(version_teile("1.4"), Some((1, 4, 0)));
        assert_eq!(version_teile("2.0.0-rc1"), Some((2, 0, 0)));
        assert_eq!(version_teile("neu"), None);
        assert!(ist_neuer("v1.3.10", "1.3.2"));
        assert!(ist_neuer("2.0.0", "1.99.99"));
        assert!(!ist_neuer("1.3.2", "1.3.2"));
        assert!(!ist_neuer("1.3.1", "1.3.2"));
        assert!(!ist_neuer("kaputt", "1.3.2"));
    }

    #[test]
    fn sha256_testwerte() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(hex(&sha256(&vec![b'a'; 1_000_000])), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn summenliste() {
        let l = "afaf6130970215ffa0b29518191ac7c8df884b0ce870fa8a04334c277ef9aca4  ecu-werkbank_1.3.2_amd64.deb\n\
                 0bbe28d1f893689369aadcb1bdcf804c84ae8e7f8af13484e6d13ebf0c413783 *ecu-werkbank-1.3.2-x86_64.AppImage\n";
        assert_eq!(hex(&summe_fuer(l, "ecu-werkbank-1.3.2-x86_64.AppImage").unwrap()), "0bbe28d1f893689369aadcb1bdcf804c84ae8e7f8af13484e6d13ebf0c413783");
        assert!(summe_fuer(l, "ecu-werkbank_1.3.2_amd64.deb").is_some());
        assert!(summe_fuer(l, "ecu-werkbank-1.3.2-macos.zip").is_none());
        assert!(summe_fuer(l, "1.3.2_amd64.deb").is_none());
    }

    #[test]
    fn github_antwort() {
        let j = br#"{"tag_name":"v1.4.0","html_url":"https://github.com/dflow81/ecu-werkbank/releases/tag/v1.4.0","body":"Neu:\r\n- Update","assets":[
            {"name":"ecu-werkbank-1.4.0-x86_64.AppImage","size":31000000,"browser_download_url":"https://example.invalid/a"},
            {"name":"SHA256SUMS.txt","size":500,"browser_download_url":"https://example.invalid/s"}]}"#;
        let r = release_aus_json(j).unwrap();
        assert_eq!(r.version, "1.4.0");
        assert_eq!(r.notizen, "Neu:\n- Update");
        assert_eq!(r.dateien.len(), 2);
        assert!(release_aus_json(br#"{"message":"Not Found"}"#).is_err());
        assert!(release_aus_json(b"<html>").is_err());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn installationsart_und_datei() {
        let a = art_aus(Path::new("/tmp/.mount_x/usr/bin/ecu-werkbank-gui"), Some("/home/u/ecu-werkbank-1.3.2-x86_64.AppImage".into()));
        assert!(matches!(a, Art::AppImage(_)));
        assert_eq!(art_aus(Path::new("/usr/bin/ecu-werkbank-gui"), None), Art::Deb);
        assert!(matches!(art_aus(Path::new("/home/u/.local/bin/ecu-werkbank-gui"), None), Art::Selbst(_)));
        if std::env::consts::ARCH == "x86_64" {
            assert!(a.passt("ecu-werkbank-1.4.0-x86_64.AppImage"));
            assert!(!a.passt("ecu-werkbank_1.4.0_amd64.deb"));
            assert!(Art::Deb.passt("ecu-werkbank_1.4.0_amd64.deb"));
            assert!(Art::Windows(PathBuf::new()).passt("ecu-werkbank-1.4.0-windows-x86_64.zip"));
            assert!(Art::Mac(PathBuf::new()).passt("ecu-werkbank-1.4.0-macos.zip"));
            assert!(!Art::Mac(PathBuf::new()).passt("SHA256SUMS.txt"));
        }
    }

    fn programmordner(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let t = std::env::temp_dir().join(format!("ecu-upd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (q, z) = (t.join("quelle"), t.join("ziel"));
        std::fs::create_dir_all(q.join("schriften")).unwrap();
        std::fs::create_dir_all(&z).unwrap();
        std::fs::write(q.join("prog.exe"), b"neu").unwrap();
        std::fs::write(q.join("hilfe.exe"), b"hilfe neu").unwrap();
        std::fs::write(q.join("schriften/OFL.txt"), b"lizenz").unwrap();
        std::fs::write(z.join("prog.exe"), b"alt").unwrap();
        std::fs::write(z.join("hilfe.exe"), b"hilfe alt").unwrap();
        std::fs::write(z.join("eigene.txt"), b"bleibt").unwrap();
        std::fs::write(z.join("fremd.alt"), b"nicht von uns").unwrap();
        (t, q, z)
    }

    fn lesen(z: &Path, r: &str) -> Option<Vec<u8>> {
        std::fs::read(z.join(r)).ok()
    }

    #[test]
    fn ordner_update_gestuft_und_abgeschlossen() {
        let (t, q, z) = programmordner("ok");
        ordner_einspielen(&q, &z, "1.9.0").unwrap();
        assert_eq!(lesen(&z, "prog.exe").unwrap(), b"neu");
        assert_eq!(lesen(&z, "schriften/OFL.txt").unwrap(), b"lizenz");
        assert_eq!(lesen(&z, "eigene.txt").unwrap(), b"bleibt");
        assert_eq!(lesen(&z, ".ecu-werkbank-update/alt/prog.exe").unwrap(), b"alt", "vorige Fassung gesichert");
        // nächster Start: nur die Reste des abgeschlossenen Updates weg
        assert_eq!(offenes_update_beheben(&z).unwrap(), Aufgeraeumt::Abgeschlossen("1.9.0".into()));
        assert!(!z.join(UPDATE_ORDNER).exists());
        assert_eq!(lesen(&z, "fremd.alt").unwrap(), b"nicht von uns");
        // zweites Update
        std::fs::write(q.join("prog.exe"), b"neuer").unwrap();
        ordner_einspielen(&q, &z, "1.9.1").unwrap();
        assert_eq!(lesen(&z, "prog.exe").unwrap(), b"neuer");
        let _ = std::fs::remove_dir_all(&t);
    }

    /// Fehler zwischen zwei Dateiersetzungen: sofort zurück, Version wie vorher.
    #[test]
    fn ordner_update_fehler_zwischen_zwei_dateien() {
        let (t, q, z) = programmordner("fehler");
        FEHLER_BEI_DATEI.with(|f| f.set(Some(1)));
        let e = ordner_einspielen(&q, &z, "1.9.0").unwrap_err();
        FEHLER_BEI_DATEI.with(|f| f.set(None));
        assert!(format!("{e:#}").contains("vorige Version ist wiederhergestellt"), "{e:#}");
        assert_eq!((lesen(&z, "hilfe.exe").unwrap(), lesen(&z, "prog.exe").unwrap()), (b"hilfe alt".to_vec(), b"alt".to_vec()));
        assert!(lesen(&z, "schriften/OFL.txt").is_none(), "neue Datei wieder weg");
        assert!(!z.join(UPDATE_ORDNER).exists());
        // ein neuer Versuch klappt
        ordner_einspielen(&q, &z, "1.9.0").unwrap();
        assert_eq!(lesen(&z, "prog.exe").unwrap(), b"neu");
        let _ = std::fs::remove_dir_all(&t);
    }

    /// Abbruch mittendrin (Rechner aus): der nächste Start stellt den vorigen Stand her.
    #[test]
    fn ordner_update_neustart_mit_offenem_update() {
        let (t, q, z) = programmordner("offen");
        ABSTURZ_NACH_DATEI.with(|f| f.set(Some(0)));
        assert!(ordner_einspielen(&q, &z, "1.9.0").is_err());
        ABSTURZ_NACH_DATEI.with(|f| f.set(None));
        // halb getauscht: erste Datei neu, zweite alt
        assert_eq!(lesen(&z, "hilfe.exe").unwrap(), b"hilfe neu");
        assert_eq!(lesen(&z, "prog.exe").unwrap(), b"alt");
        assert_eq!(offenes_update_beheben(&z).unwrap(), Aufgeraeumt::Wiederhergestellt("1.9.0".into()));
        assert_eq!((lesen(&z, "hilfe.exe").unwrap(), lesen(&z, "prog.exe").unwrap()), (b"hilfe alt".to_vec(), b"alt".to_vec()));
        assert!(lesen(&z, "schriften/OFL.txt").is_none());
        assert!(!z.join(UPDATE_ORDNER).exists());
        assert_eq!(lesen(&z, "eigene.txt").unwrap(), b"bleibt");
        assert_eq!(offenes_update_beheben(&z).unwrap(), Aufgeraeumt::Nichts);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn einstellung_faellig() {
        let mut e = Einstellung::default();
        assert!(e.faellig(100_000));
        e.zuletzt = 50_000;
        assert!(!e.faellig(100_000));
        assert!(e.faellig(50_000 + 86_400));
        e.automatisch = false;
        assert!(!e.faellig(10_000_000));
        let t: Einstellung = toml::from_str("").unwrap();
        assert!(t.automatisch);
    }
}
