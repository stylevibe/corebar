//! Connection, Wi-Fi networks, Bluetooth.
use crate::vpn::{self, Vpn};
use crate::{headset, hotspot, Post};
pub use smooth_core::bluetooth::Bluetooth;
use smooth_core::bluetooth::{devices, kind, Level, Paired};
use smooth_core::hush::{out, Hush};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Registry::{RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub ssid: String,
    /// 0–100.
    pub signal: u32,
    pub secure: bool,
    pub known: bool,
    pub connected: bool,
    /// What Windows calls it; not always the name of the network.
    pub profile: String,
}
/// What a Bluetooth device was asked to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asked {
    pub device: u128,
    pub connect: bool,
    /// It has not done it.
    pub failed: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub online: bool,
    /// Name of the connection; the network's name on Wi-Fi.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// Whether everything that sends is off. `None`: nothing here does.
    pub airplane: Option<bool>,
    /// Airplane mode, chosen in Windows or here. Wi-Fi and Bluetooth can still be switched on in that of Windows.
    pub flight: bool,
    /// Whether the connection is shared, as far as that is watched.
    pub hotspot: Option<bool>,
    /// Also only those that are watched.
    pub vpns: Vec<Vpn>,
    /// The one that is being connected, or let go.
    pub dialing: Option<(String, bool)>,
    pub networks: Vec<Wifi>,
    pub scanning: bool,
    /// Windows will not list nearby networks without location access. Saved
    /// networks and the one in use are still shown.
    pub blocked: bool,
    /// The network that is being joined right now.
    pub joining: Option<String>,
    /// The network that could not be joined last time.
    pub failed: Option<String>,
    pub devices: Vec<Bluetooth>,
    /// What they have not done yet, or not at all.
    pub asked: Vec<Asked>,
    /// How many times something was switched on or off here. What was read before the last of them is out of date.
    pub switched: u32,
}
impl Net {
    /// Leave the switches as they are shown, because this was read before one of them was used.
    pub fn keep_switches(&mut self, shown: &Net) {
        (self.wifi, self.bluetooth) = (shown.wifi, shown.bluetooth);
        (self.airplane, self.hotspot) = (shown.airplane, shown.hotspot);
    }
    pub fn asked(&self, d: &Bluetooth) -> Option<Asked> {
        self.asked.iter().find(|a| a.device == d.container).copied()
    }
    fn listed(&mut self, devices: Vec<Bluetooth>) {
        // Done, or it has come or gone by itself since.
        self.asked.retain(|a| !devices.iter().any(|d| d.container == a.device && d.connected == a.connect));
        self.devices = devices;
    }
    fn ask(&mut self, device: u128, connect: bool) {
        self.asked.retain(|a| a.device != device);
        self.asked.push(Asked { device, connect, failed: false });
    }
    /// It has not done it in time. A late answer to an earlier question changes nothing.
    fn in_vain(&mut self, device: u128, connect: bool) {
        for a in self.asked.iter_mut().filter(|a| a.device == device && a.connect == connect) {
            a.failed = true;
        }
    }
    fn join(&mut self, ssid: &str) {
        (self.joining, self.failed) = (Some(ssid.into()), None);
    }
    /// How joining went. A late answer about another network says nothing about the one that is being joined now.
    fn joined(&mut self, ssid: &str, ok: bool) {
        if self.joining.as_deref() == Some(ssid) {
            self.joining = None;
            self.failed = (!ok).then(|| ssid.into());
        }
    }
    /// That it could not be joined was about the password that is gone now.
    fn forgotten(&mut self, ssid: &str) {
        self.failed.take_if(|f| f == ssid);
    }
}

/// While Windows joins a network, and for some seconds after that, it lists little more than that one, even when a scan
/// has just ended. So a network only goes when it has been missing in a few scans, one every ten seconds.
const KEEP: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Seen(HashMap<String, (Instant, Entry)>);
impl Seen {
    /// What to show now that Windows has listed these.
    fn update(&mut self, list: Vec<Entry>, now: Instant) -> Vec<Wifi> {
        self.0.values_mut().for_each(|(_, e)| e.wifi.connected = false);
        self.0.extend(list.into_iter().map(|e| (e.wifi.ssid.clone(), (now, e))));
        self.0.retain(|_, (at, _)| now.duration_since(*at) < KEEP);
        let mut out: Vec<Wifi> = self.0.values().map(|(_, e)| e.wifi.clone()).collect();
        // The one in use first, then those that are saved, then the strongest.
        out.sort_by(|a, b| (!a.connected, !a.known, b.signal, &a.ssid).cmp(&(!b.connected, !b.known, a.signal, &b.ssid)));
        out
    }
    /// It may be missing from the next list, and then stays as it is here.
    fn forgotten(&mut self, ssid: &str) {
        if let Some((_, e)) = self.0.get_mut(ssid) {
            e.wifi.known = false;
        }
    }
}
/// What is read only while somebody looks at it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watch {
    pub hotspot: bool,
    pub vpn: bool,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    /// Look around for Wi-Fi networks.
    Scan,
    Scanned(Instant),
    /// List paired Bluetooth devices.
    Devices,
    /// Say when one of them connects or leaves.
    WatchDevices(bool),
    WifiPower(bool),
    BluetoothPower(bool),
    /// Switch off everything that sends, or bring back what was on.
    Airplane(bool),
    Hotspot(bool),
    /// Connect a VPN, or let it go.
    Vpn(String, bool),
    /// Whether that worked.
    Dialed(String, bool),
    Watch(Watch),
    /// Connect a paired device, or let it go.
    Ask(u128, bool),
    /// See whether it has done so; so many looks are left.
    Asked(u128, bool, u8),
    Connect(String, Option<String>),
    /// See whether joining this network has worked; so many looks are left, whether to forget on failure, and which attempt it was.
    Check(String, u8, bool, u32),
    Disconnect,
    /// Drop what Windows has saved about this network, and leave it.
    Forget(String),
}

fn radios() -> Vec<Radio> {
    Radio::GetRadiosAsync().and_then(|a| a.join()).map_or(vec![], |all| all.into_iter().collect())
}
fn sends(r: &Radio) -> bool {
    r.State().is_ok_and(|s| s == RadioState::On)
}
fn power(on: bool, which: impl Fn(&Radio) -> bool) {
    let _ = Radio::RequestAccessAsync().and_then(|a| a.join());
    for r in radios().iter().filter(|r| which(r)) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
    }
}
fn is(r: &Radio, kind: RadioKind) -> bool {
    r.Kind().is_ok_and(|k| k == kind)
}
/// Each with whether it is off.
fn resting(all: &[Radio]) -> Vec<(String, bool)> {
    all.iter().map(|r| (r.Name().unwrap_or_default().to_string(), !sends(r))).collect()
}

/// Where Windows keeps the airplane mode. There is no function that tells it.
const AIRPLANE: &str = r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState";
/// The radios tell of their own changes, but this one is written later, or alone when they were off already.
fn watch_airplane(tx: Sender<Cmd>) {
    let mut k = HKEY::default();
    // A computer without radios has no such key, and needs no thread for it.
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(AIRPLANE), None, KEY_NOTIFY, &mut k) }.is_err() {
        return;
    }
    let k = k.0 as isize;
    crate::util::thread("airplane", move || while unsafe { RegNotifyChangeKeyValue(HKEY(k as _), false, REG_NOTIFY_CHANGE_LAST_SET, None, false) }.is_ok() && tx.send(Cmd::Refresh).is_ok() {});
}

fn status(n: &mut Net) {
    (n.online, n.name, n.wireless, n.bars) = (false, String::new(), false, 0);
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return };
    n.online = p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    n.wireless = p.IsWlanConnectionProfile().unwrap_or(false);
    n.name = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
    n.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4);
}

struct Entry {
    wifi: Wifi,
    auth: DOT11_AUTH_ALGORITHM,
    cipher: DOT11_CIPHER_ALGORITHM,
}
struct Wlan {
    handle: HANDLE,
    interface: GUID,
}
impl Wlan {
    fn open() -> Option<Wlan> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let mut l = std::ptr::null_mut();
            let mut w = Wlan { handle: h, interface: GUID::zeroed() };
            if WlanEnumInterfaces(h, None, &mut l) != 0 || l.is_null() {
                return None;
            }
            let ifaces = std::slice::from_raw_parts((*l).InterfaceInfo.as_ptr(), (*l).dwNumberOfItems as usize);
            let picked = ifaces
                .iter()
                .find(|i| i.isState == wlan_interface_state_connected)
                .or_else(|| ifaces.iter().find(|i| i.isState != wlan_interface_state_not_ready))
                .or_else(|| ifaces.first())
                .map(|i| i.InterfaceGuid);
            WlanFreeMemory(l as _);
            picked.map(|interface| {
                w.interface = interface;
                w
            })
        }
    }
    fn entries(&self) -> std::result::Result<Vec<Entry>, u32> {
        unsafe {
            let mut l = std::ptr::null_mut();
            let r = WlanGetAvailableNetworkList(self.handle, &self.interface, 0, None, &mut l);
            if r != 0 || l.is_null() {
                return Err(r);
            }
            let mut out: Vec<Entry> = vec![];
            for n in std::slice::from_raw_parts((*l).Network.as_ptr(), (*l).dwNumberOfItems as usize) {
                let s = &n.dot11Ssid;
                let ssid = String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned();
                if ssid.is_empty() {
                    continue;
                }
                let w = Wifi {
                    ssid,
                    signal: n.wlanSignalQuality,
                    secure: n.bSecurityEnabled.as_bool(),
                    known: n.dwFlags & 2 != 0,
                    connected: n.dwFlags & 1 != 0,
                    profile: crate::util::text(&n.strProfileName),
                };
                match out.iter_mut().find(|o| o.wifi.ssid == w.ssid) {
                    Some(o) => {
                        if (!o.wifi.secure && w.secure) || (w.secure == o.wifi.secure && w.signal > o.wifi.signal) {
                            o.auth = n.dot11DefaultAuthAlgorithm;
                            o.cipher = n.dot11DefaultCipherAlgorithm;
                        }
                        o.wifi.signal = o.wifi.signal.max(w.signal);
                        o.wifi.known |= w.known;
                        // Two different ones can have the same name. Better to ask for a password in vain.
                        o.wifi.secure |= w.secure;
                        if o.wifi.profile.is_empty() {
                            o.wifi.profile = w.profile;
                        }
                        o.wifi.connected |= w.connected;
                    }
                    None => out.push(Entry { wifi: w, auth: n.dot11DefaultAuthAlgorithm, cipher: n.dot11DefaultCipherAlgorithm }),
                }
            }
            WlanFreeMemory(l as _);
            Ok(out)
        }
    }
    fn read(&self, net: &mut Net, seen: &mut Seen) {
        match self.entries() {
            Ok(l) if !l.is_empty() => (net.networks, net.blocked) = (seen.update(l, Instant::now()), false),
            // Windows 11 withholds the nearby list until location access is allowed
            // for desktop apps, and netsh is refused the same way. Saved networks
            // and the one in use need no location, so those still show.
            other => {
                net.blocked = matches!(other, Err(e) if e == ERROR_ACCESS_DENIED.0);
                let l = self.fallback_entries();
                if !l.is_empty() {
                    net.networks = seen.update(l, Instant::now());
                }
            }
        }
    }
    fn list(&self) -> std::result::Result<Vec<Wifi>, u32> {
        match self.entries() {
            Ok(v) if !v.is_empty() => Ok(v.into_iter().map(|e| e.wifi).collect()),
            other => {
                let l = self.fallback_entries();
                if l.is_empty() {
                    other.map(|v| v.into_iter().map(|e| e.wifi).collect())
                } else {
                    Ok(l.into_iter().map(|e| e.wifi).collect())
                }
            }
        }
    }
    /// Names of the networks Windows has saved. Reading the names needs no
    /// location access, unlike the nearby list. No passwords are read.
    fn saved_profiles(&self) -> Vec<String> {
        unsafe {
            let mut l = std::ptr::null_mut();
            if WlanGetProfileList(self.handle, &self.interface, None, &mut l) != 0 || l.is_null() {
                return vec![];
            }
            let out = std::slice::from_raw_parts((*l).ProfileInfo.as_ptr(), (*l).dwNumberOfItems as usize).iter().map(|i| crate::util::text(&i.strProfileName)).filter(|n| !n.is_empty()).collect();
            WlanFreeMemory(l as _);
            out
        }
    }
    fn fallback_entries(&self) -> Vec<Entry> {
        let mut profiles = self.saved_profiles();
        if let Some(t) = netsh(&["wlan", "show", "profiles"]) {
            for name in parse_profiles(&t) {
                if !profiles.contains(&name) {
                    profiles.push(name);
                }
            }
        }
        let current = netsh(&["wlan", "show", "interfaces"]).and_then(|t| parse_current(&t)).or_else(connected_now);
        // With location off both of these are refused on Windows 11; the saved
        // networks above are what is left, and they are enough to join again.
        let mut text = netsh(&["wlan", "show", "networks", "mode=bssid"]).unwrap_or_default();
        if !text.contains("SSID") {
            text = netsh(&["wlan", "show", "networks"]).unwrap_or_default();
        }
        parse_networks(&text, &profiles, current.as_ref())
    }
    /// `Some(forget_on_fail)` when a connection attempt started.
    fn connect(&self, ssid: &str, password: Option<&str>, seen: &Seen) -> Option<bool> {
        let entries = self.entries().unwrap_or_else(|_| self.fallback_entries());
        // Not in the list any more, but maybe only for a moment.
        let e = entries.iter().find(|e| e.wifi.ssid == ssid).or_else(|| seen.0.get(ssid).map(|(_, e)| e))?;
        let save = |xml: String, replace: bool| unsafe {
            let mut why = 0;
            WlanSetProfile(self.handle, &self.interface, 0, &HSTRING::from(&xml), None, replace, None, &mut why) == 0 || add_profile(&xml)
        };
        let (name, forget_on_fail) = match password {
            Some(p) => {
                let xml = profile_for(ssid, p, e.auth, e.cipher)?;
                if !save(xml, true) {
                    return None;
                }
                (ssid, !e.wifi.known)
            }
            None if e.wifi.known => (e.wifi.profile.as_str(), false),
            None if !e.wifi.secure => {
                let xml = profile_for(ssid, "", e.auth, e.cipher)?;
                if !save(xml, false) {
                    return None;
                }
                (ssid, false)
            }
            None => return None,
        };
        let name_str = name.to_string();
        let name = HSTRING::from(name);
        let c = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(name.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() };
        if unsafe { WlanConnect(self.handle, &self.interface, &c, None) } != 0 && !netsh_connect(&name_str, ssid) {
            if forget_on_fail {
                self.forget(ssid);
            }
            return None;
        }
        Some(forget_on_fail)
    }
    /// `true` when it is gone.
    fn forget(&self, profile: &str) -> bool {
        (unsafe { WlanDeleteProfile(self.handle, &self.interface, &HSTRING::from(profile), None) == 0 })
            || netsh(&["wlan", "delete", "profile", &format!("name={profile}")]).is_some_and(|t| !t.to_lowercase().contains("not found"))
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}

// WlanScan returns before Windows has a new list. Keep the handle until the
// answer, without holding up requests to join a network or switch Wi-Fi off.
struct Scan {
    // Dropped first: WlanCloseHandle waits for callbacks using `notice`.
    wlan: Wlan,
    notice: Arc<Notice>,
}
struct Notice {
    interface: GUID,
    until: Instant,
    tx: Sender<Cmd>,
}
unsafe extern "system" fn scanned(data: *mut L2_NOTIFICATION_DATA, context: *mut std::ffi::c_void) {
    let (Some(d), Some(n)) = (unsafe { data.as_ref() }, unsafe { context.cast::<Notice>().as_ref() }) else { return };
    if d.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM || d.InterfaceGuid != n.interface {
        return;
    }
    let code = WLAN_NOTIFICATION_ACM(d.NotificationCode as i32);
    if code == wlan_notification_acm_scan_complete || code == wlan_notification_acm_scan_fail {
        let _ = n.tx.send(Cmd::Scanned(n.until));
    }
}
impl Scan {
    fn start(wlan: Wlan, tx: Sender<Cmd>) -> Option<Self> {
        let notice = Arc::new(Notice { interface: wlan.interface, until: Instant::now() + Duration::from_secs(4), tx });
        let scan = Self { wlan, notice };
        let w = &scan.wlan;
        unsafe {
            // If notifications are unavailable the deadline still gives us one fresh read.
            WlanRegisterNotification(w.handle, WLAN_NOTIFICATION_SOURCE_ACM, false, Some(scanned), Some(Arc::as_ptr(&scan.notice).cast()), None, None);
            (WlanScan(w.handle, &w.interface, None, None, None) == 0).then_some(scan)
        }
    }
    fn next(rx: &Receiver<Cmd>, until: Option<Instant>) -> Option<Cmd> {
        let Some(until) = until else { return rx.recv().ok() };
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => Some(Cmd::Scanned(until)),
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }
}

/// Runs netsh without a window. `None` when it cannot be run at all. A netsh
/// that never answers must not hold the whole network thread, so it is given
/// five seconds and then stopped.
fn netsh(args: &[&str]) -> Option<String> {
    let mut child = std::process::Command::new(crate::util::system("netsh.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut bytes = vec![];
    use std::io::Read;
    child.stdout.take()?.read_to_end(&mut bytes).ok()?;
    Some(decode_console(&bytes))
}
/// netsh writes in the console code page, not UTF-8, so a network name with
/// letters outside plain English would otherwise come out broken.
fn decode_console(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; n as usize];
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide));
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf16_lossy(&wide[..n as usize])
    }
}
/// The network in use, asked of Windows itself: name, profile, signal. This
/// answers with location off, where the nearby list does not.
fn connected_now() -> Option<(String, String, u32)> {
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    if !p.IsWlanConnectionProfile().unwrap_or(false) {
        return None;
    }
    let profile = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
    let ssid = p.WlanConnectionProfileDetails().and_then(|d| d.GetConnectedSsid()).map(|s| s.to_string()).unwrap_or_default();
    let ssid = if ssid.is_empty() { profile.clone() } else { ssid };
    if ssid.is_empty() {
        return None;
    }
    let bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4);
    Some((ssid, profile, bars as u32 * 25))
}
fn netsh_connect(profile: &str, ssid: &str) -> bool {
    netsh(&["wlan", "connect", &format!("name={profile}"), &format!("ssid={ssid}")]).is_some_and(|t| t.to_lowercase().contains("success"))
}
/// Saves a profile through netsh, for when the direct call is refused. The file
/// holds the password, so it is deleted as soon as netsh has read it.
fn add_profile(xml: &str) -> bool {
    let path = std::env::temp_dir().join(format!("corebar-wifi-{}.xml", std::process::id()));
    if std::fs::write(&path, xml).is_err() {
        return false;
    }
    let done = netsh(&["wlan", "add", "profile", &format!("filename={}", path.display()), "user=current"]).is_some_and(|t| t.to_lowercase().contains("added"));
    let _ = std::fs::remove_file(&path);
    done
}
/// The value after the first colon of a `Label : value` line, when the label starts with `label`.
fn value<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let (l, v) = line.trim().split_once(':')?;
    l.trim().starts_with(label).then(|| v.trim())
}
/// Saved profile names from `netsh wlan show profiles`.
fn parse_profiles(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let (label, v) = l.trim().split_once(':')?;
            (label.trim().ends_with("Profile") && !v.trim().is_empty()).then(|| v.trim().to_string())
        })
        .collect()
}
/// The network in use from `netsh wlan show interfaces`: name, profile, signal.
fn parse_current(text: &str) -> Option<(String, String, u32)> {
    let (mut ssid, mut profile, mut signal, mut connected) = (String::new(), String::new(), 0, false);
    for l in text.lines() {
        if let Some(v) = value(l, "SSID") {
            if ssid.is_empty() {
                ssid = v.into();
            }
        } else if let Some(v) = value(l, "Profile") {
            profile = v.into();
        } else if let Some(v) = value(l, "Signal") {
            signal = v.trim_end_matches('%').trim().parse().unwrap_or(0);
        } else if let Some(v) = value(l, "State") {
            connected = v.eq_ignore_ascii_case("connected");
        }
    }
    (connected && !ssid.is_empty()).then_some((ssid, profile, signal))
}
fn auth_of(auth: &str, encryption: &str) -> (DOT11_AUTH_ALGORITHM, DOT11_CIPHER_ALGORITHM, bool) {
    let a = auth.to_lowercase();
    let cipher = if encryption.to_lowercase().contains("tkip") {
        DOT11_CIPHER_ALGO_TKIP
    } else if encryption.to_lowercase().contains("none") {
        DOT11_CIPHER_ALGO_NONE
    } else {
        DOT11_CIPHER_ALGO_CCMP
    };
    let personal = a.contains("personal") || a.contains("psk") || a.contains("sae");
    let algo = if a.contains("wpa3") && personal {
        DOT11_AUTH_ALGO_WPA3_SAE
    } else if a.contains("wpa3") {
        DOT11_AUTH_ALGO_WPA3
    } else if a.contains("wpa2") && personal {
        DOT11_AUTH_ALGO_RSNA_PSK
    } else if a.contains("wpa2") {
        DOT11_AUTH_ALGO_RSNA
    } else if a.contains("wpa") && personal {
        DOT11_AUTH_ALGO_WPA_PSK
    } else if a.contains("wpa") {
        DOT11_AUTH_ALGO_WPA
    } else {
        DOT11_AUTH_ALGO_80211_OPEN
    };
    (algo, cipher, algo != DOT11_AUTH_ALGO_80211_OPEN || cipher != DOT11_CIPHER_ALGO_NONE)
}
/// Networks from `netsh wlan show networks mode=bssid`, with saved ones marked
/// and the one in use first-hand from the interface list. This is the route
/// that needs no location permission.
fn parse_networks(text: &str, profiles: &[String], current: Option<&(String, String, u32)>) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    let (mut ssid, mut auth, mut encryption) = (String::new(), String::new(), String::new());
    let mut signal: Option<u32> = None;
    let flush = |out: &mut Vec<Entry>, ssid: &str, auth: &str, encryption: &str, signal: Option<u32>| {
        if ssid.is_empty() {
            return;
        }
        let (algo, cipher, secure) = auth_of(auth, encryption);
        let known = profiles.iter().any(|p| p == ssid);
        let w = Wifi { ssid: ssid.into(), signal: signal.unwrap_or(0), secure, known, connected: false, profile: if known { ssid.into() } else { String::new() } };
        match out.iter_mut().find(|o| o.wifi.ssid == w.ssid) {
            Some(o) => {
                if w.signal > o.wifi.signal {
                    (o.auth, o.cipher) = (algo, cipher);
                }
                o.wifi.signal = o.wifi.signal.max(w.signal);
                o.wifi.secure |= w.secure;
                o.wifi.known |= w.known;
                if o.wifi.profile.is_empty() {
                    o.wifi.profile = w.profile;
                }
            }
            None => out.push(Entry { wifi: w, auth: algo, cipher }),
        }
    };
    for l in text.lines() {
        if let Some(v) = value(l, "SSID") {
            flush(&mut out, &ssid, &auth, &encryption, signal);
            (ssid, auth, encryption, signal) = (v.into(), String::new(), String::new(), None);
        } else if let Some(v) = value(l, "Authentication") {
            auth = v.into();
        } else if let Some(v) = value(l, "Encryption") {
            encryption = v.into();
        } else if signal.is_none() {
            if let Some(v) = value(l, "Signal") {
                signal = v.trim_end_matches('%').trim().parse().ok();
            }
        }
    }
    flush(&mut out, &ssid, &auth, &encryption, signal);
    // Saved networks show even when the nearby list was refused: joining one
    // again is most of what the page is for. Signal 0 means not seen nearby.
    for name in profiles {
        if !out.iter().any(|o| &o.wifi.ssid == name) {
            out.push(Entry {
                wifi: Wifi { ssid: name.clone(), signal: 0, secure: true, known: true, connected: false, profile: name.clone() },
                auth: DOT11_AUTH_ALGO_RSNA_PSK,
                cipher: DOT11_CIPHER_ALGO_CCMP,
            });
        }
    }
    if let Some((name, profile, sig)) = current {
        match out.iter_mut().find(|o| &o.wifi.ssid == name) {
            Some(o) => {
                o.wifi.connected = true;
                o.wifi.known = true;
                o.wifi.signal = o.wifi.signal.max(*sig);
                if o.wifi.profile.is_empty() {
                    o.wifi.profile = profile.clone();
                }
            }
            None => out.push(Entry {
                wifi: Wifi { ssid: name.clone(), signal: *sig, secure: true, known: true, connected: true, profile: profile.clone() },
                auth: DOT11_AUTH_ALGO_RSNA_PSK,
                cipher: DOT11_CIPHER_ALGO_CCMP,
            }),
        }
    }
    out
}
fn profile_for(ssid: &str, password: &str, auth: DOT11_AUTH_ALGORITHM, cipher: DOT11_CIPHER_ALGORITHM) -> Option<String> {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let enc = if cipher == DOT11_CIPHER_ALGO_TKIP { "TKIP" } else { "AES" };
    let (auth_name, enc_name, mode, has_key) = match auth {
        DOT11_AUTH_ALGO_80211_OPEN => ("open", "none", "manual", false),
        DOT11_AUTH_ALGO_WPA3_SAE => ("WPA3SAE", "AES", "auto", true),
        DOT11_AUTH_ALGO_RSNA_PSK => ("WPA2PSK", enc, "auto", true),
        DOT11_AUTH_ALGO_WPA_PSK => ("WPAPSK", enc, "auto", true),
        _ => return None,
    };
    if has_key && password.is_empty() {
        return None;
    }
    // 64 hexadecimal digits are the key itself, which is what a passphrase is turned into. WPA3 knows only passwords.
    let raw = auth != DOT11_AUTH_ALGO_WPA3_SAE && password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit());
    let kind = if raw { "networkKey" } else { "passPhrase" };
    let key = if has_key { format!("<sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", esc(password)) } else { String::new() };
    // Anybody can put up an open network with the same name, so those are never joined unasked.
    let s = esc(ssid);
    // By the name alone Windows only finds networks with plain English letters in it.
    let hex: String = ssid.bytes().map(|b| format!("{b:02X}")).collect();
    Some(format!("<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{s}</name><SSIDConfig><SSID><hex>{hex}</hex><name>{s}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security><authEncryption><authentication>{auth_name}</authentication><encryption>{enc_name}</encryption><useOneX>false</useOneX></authEncryption>{key}</security></MSM></WLANProfile>"))
}

const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
fn property<T: RuntimeType + 'static>(p: &windows_collections::IMapView<HSTRING, IInspectable>, name: &HSTRING) -> Option<T> {
    p.Lookup(name).ok()?.cast::<windows::Foundation::IReference<T>>().ok()?.Value().ok()
}
fn names(all: &[&HSTRING]) -> windows_collections::IIterable<HSTRING> {
    all.iter().map(|n| (*n).clone()).collect::<Vec<_>>().into()
}
/// Both sorts of Bluetooth, and which devices are paired with each.
fn sorts() -> [(bool, Result<HSTRING>); 2] {
    [(false, BluetoothDevice::GetDeviceSelectorFromPairingState(true)), (true, BluetoothLEDevice::GetDeviceSelectorFromPairingState(true))]
}

fn paired() -> Vec<Bluetooth> {
    const DEVICE: &HSTRING = h!("System.Devices.Aep.ContainerId");
    const MAJOR: &HSTRING = h!("System.Devices.Aep.Bluetooth.Cod.Major");
    const MINOR: &HSTRING = h!("System.Devices.Aep.Bluetooth.Cod.Minor");
    const APPEARANCE: &HSTRING = h!("System.Devices.Aep.Bluetooth.Le.Appearance");
    let ask = |low_energy: bool, selector: Result<HSTRING>| -> Result<Vec<Paired>> {
        let all = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector?, &names(&[CONNECTED, DEVICE, MAJOR, MINOR, APPEARANCE]))?.join()?;
        let one = |d: DeviceInformation| {
            let p = d.Properties().ok()?;
            let class = property(&p, MAJOR).zip(property(&p, MINOR));
            Some(Paired {
                name: d.Name().ok()?.to_string(),
                connected: property(&p, CONNECTED).unwrap_or(false),
                low_energy,
                container: property::<GUID>(&p, DEVICE).map_or(0, |g| g.to_u128()),
                kind: kind(class, property(&p, APPEARANCE)),
            })
        };
        Ok(all.into_iter().filter_map(one).collect())
    };
    let all: Vec<Paired> = sorts().into_iter().flat_map(|(le, s)| ask(le, s).unwrap_or_default()).collect();
    let levels = if all.iter().any(|d| d.connected) { levels().unwrap_or_default() } else { vec![] };
    let sound: Vec<_> = headset::ends().iter().map(|e| (e.of, e.open)).collect();
    devices(all, &levels, &sound)
}
/// What Windows knows about batteries hangs on the devices its drivers have made: of headsets, and of what has the battery
/// service, which it reads by itself. Nothing is asked of the device.
fn levels() -> Result<Vec<Level>> {
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    const DEVICE: &HSTRING = h!("System.Devices.ContainerId");
    let all =
        DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(h!("System.Devices.DeviceInstanceId:~<\"BTH\""), &names(&[BATTERY, DEVICE]), DeviceInformationKind::Device)?.join()?;
    let one = |d: DeviceInformation| {
        let p = d.Properties().ok()?;
        Some(Level { percent: property(&p, BATTERY)?, name: d.Name().ok()?.to_string(), container: property::<GUID>(&p, DEVICE).map_or(0, |g| g.to_u128()) })
    };
    Ok(all.into_iter().filter_map(one).collect())
}
/// Says when a paired device connects or leaves, for as long as the watchers are kept.
fn watch_devices(changed: &Post<()>) -> Vec<DeviceWatcher> {
    let start = |selector: Result<HSTRING>| -> Result<DeviceWatcher> {
        let w = DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(&selector?, &names(&[CONNECTED]))?;
        let (added, updated, removed) = (changed.clone(), changed.clone(), changed.clone());
        w.Added(&TypedEventHandler::new(move |w: windows::core::Ref<DeviceWatcher>, _| {
            // It begins with everything that is there already.
            if w.ok()?.Status()? != DeviceWatcherStatus::Started {
                added(());
            }
            Ok(())
        }))?;
        w.Updated(&TypedEventHandler::new(move |_, u: windows::core::Ref<DeviceInformationUpdate>| {
            // The strength of the signal is an update as well.
            if u.ok()?.Properties()?.HasKey(CONNECTED)? {
                updated(());
            }
            Ok(())
        }))?;
        w.Removed(&TypedEventHandler::new(move |_, _| {
            removed(());
            Ok(())
        }))?;
        w.Start()?;
        Ok(w)
    };
    sorts().into_iter().filter_map(|(_, s)| start(s).ok()).collect()
}

/// Tells apart the attempts to join a network: the looks after an older one go on while there is a newer one.
#[derive(Default)]
struct Attempts {
    count: u32,
    /// What the last one was for.
    ssid: String,
}
impl Attempts {
    fn begin(&mut self, ssid: &str) -> u32 {
        self.count += 1;
        self.ssid = ssid.into();
        self.count
    }
    fn latest(&self, n: u32) -> bool {
        n == self.count
    }
    /// The same network was tried once more, maybe with the right password now.
    fn repeated(&self, ssid: &str, n: u32) -> bool {
        !self.latest(n) && ssid == self.ssid
    }
}

/// `changed` hears of devices that come and go, while they are watched.
pub fn start(post: Post<Net>, changed: Post<()>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("network", move || {
        let send = own.clone();
        let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = send.send(Cmd::Refresh);
            Ok(())
        }));
        for r in radios() {
            let send = own.clone();
            let _ = r.StateChanged(&TypedEventHandler::new(move |_, _| {
                let _ = send.send(Cmd::Refresh);
                Ok(())
            }));
            // Keep it: the event dies with the object.
            std::mem::forget(r);
        }
        watch_airplane(own.clone());
        let mut hush = Hush::default();
        let mut flight = false;
        let mut watch = Watch::default();
        let mut watchers: Vec<DeviceWatcher> = vec![];
        let mut net = Net::default();
        let mut seen = Seen::default();
        let mut pending: Option<Scan> = None;
        let mut last = None;
        let mut attempts = Attempts::default();
        let mut cmd = Cmd::Refresh;
        loop {
            let mut scan = matches!(cmd, Cmd::Scan);
            let mut devices = matches!(cmd, Cmd::Devices);
            net.switched += matches!(cmd, Cmd::WifiPower(_) | Cmd::BluetoothPower(_) | Cmd::Airplane(_) | Cmd::Hotspot(_)) as u32;
            match cmd {
                Cmd::Scanned(until) => {
                    // An answer can arrive just after its timeout, even during another scan.
                    if let Some(done) = pending.take_if(|s| s.notice.until == until) {
                        done.wlan.read(&mut net, &mut seen);
                    }
                }
                Cmd::WifiPower(on) => power(on, |r| is(r, RadioKind::WiFi)),
                Cmd::BluetoothPower(on) => {
                    power(on, |r| is(r, RadioKind::Bluetooth));
                    net.asked.clear();
                    devices = true;
                }
                Cmd::Hotspot(on) => {
                    if !hotspot::switch(on) {
                        // There it says what is missing.
                        crate::util::open(hotspot::PAGE);
                    }
                }
                Cmd::Vpn(name, on) => {
                    net.dialing = Some((name.clone(), on));
                    let own = own.clone();
                    crate::util::thread("vpn", move || {
                        let done = vpn::switch(&name, on);
                        let _ = own.send(Cmd::Dialed(name, done));
                    });
                }
                Cmd::Dialed(name, done) => {
                    net.dialing.take_if(|d| d.0 == name);
                    if !done {
                        // There Windows asks for the password, or says what is wrong.
                        crate::util::open(vpn::PAGE);
                    }
                }
                Cmd::Watch(w) => watch = w,
                Cmd::Airplane(on) => {
                    flight = on;
                    let list = hush.set(&resting(&radios()), on);
                    power(!on, |r| r.Name().is_ok_and(|n| list.contains(&n.to_string())));
                    net.asked.clear();
                    devices = true;
                }
                Cmd::Ask(device, connect) => {
                    net.ask(device, connect);
                    // The driver may keep us waiting for its answer.
                    post(net.clone());
                    let taken = headset::ask(device, connect);
                    later(&own, 600, Cmd::Asked(device, connect, if taken { 14 } else { 0 }));
                }
                Cmd::Asked(device, connect, left) => {
                    let done = headset::ends().iter().any(|e| e.of == device && e.open) == connect;
                    if !done && left > 0 {
                        later(&own, 800, Cmd::Asked(device, connect, left - 1));
                    } else {
                        if !done {
                            net.in_vain(device, connect);
                        }
                        devices = true;
                    }
                }
                Cmd::WatchDevices(on) => {
                    for w in std::mem::take(&mut watchers) {
                        let _ = w.Stop();
                    }
                    if on {
                        watchers = watch_devices(&changed);
                    }
                }
                Cmd::Connect(ssid, pw) => {
                    net.join(&ssid);
                    let n = attempts.begin(&ssid);
                    match Wlan::open().and_then(|w| w.connect(&ssid, pw.as_deref(), &seen)) {
                        Some(forget_on_fail) => later(&own, 1500, Cmd::Check(ssid, 10, forget_on_fail, n)),
                        None => net.joined(&ssid, false),
                    }
                    later(&own, 2500, Cmd::Scan);
                }
                // Joining it once more has a password and looks of its own.
                Cmd::Check(ssid, _, _, n) if attempts.repeated(&ssid, n) => {}
                Cmd::Check(ssid, left, forget_on_fail, n) => {
                    if let Some(w) = Wlan::open() {
                        let on = w.list().is_ok_and(|l| l.iter().any(|w| w.ssid == ssid && w.connected));
                        if !on && left > 0 {
                            later(&own, 1500, Cmd::Check(ssid, left - 1, forget_on_fail, n));
                        } else {
                            // A wrong password must not stay, or nobody would be asked for the right one.
                            if !on && forget_on_fail {
                                w.forget(&ssid);
                            }
                            net.joined(&ssid, on);
                            // Just after joining Windows lists little more than this network. A scan from before does not help.
                            (pending, scan) = (None, true);
                        }
                    } else {
                        net.joined(&ssid, false);
                    }
                }
                Cmd::Disconnect => {
                    if let Some(w) = Wlan::open() {
                        unsafe { WlanDisconnect(w.handle, &w.interface, None) };
                    }
                    later(&own, 1000, Cmd::Scan);
                }
                Cmd::Forget(ssid) => {
                    if let Some(w) = Wlan::open() {
                        let list = w.list().unwrap_or_default();
                        if let Some(n) = list.iter().find(|n| n.ssid == ssid && n.known) {
                            if w.forget(&n.profile) {
                                net.forgotten(&ssid);
                                seen.forgotten(&ssid);
                                if n.connected {
                                    unsafe { WlanDisconnect(w.handle, &w.interface, None) };
                                }
                            }
                        }
                        w.read(&mut net, &mut seen);
                    }
                    later(&own, 1000, Cmd::Scan);
                }
                _ => {}
            }
            status(&mut net);
            let all = radios();
            let on = |k| all.iter().find(|r| is(r, k)).map(sends);
            (net.wifi, net.bluetooth, net.airplane) = (on(RadioKind::WiFi), on(RadioKind::Bluetooth), out(&resting(&all)));
            net.flight = flight && net.airplane == Some(true) || crate::util::reg_u32(HKEY_LOCAL_MACHINE, AIRPLANE, "") == Some(1);
            if watch.hotspot {
                net.hotspot = hotspot::get();
            }
            if watch.vpn {
                net.vpns = vpn::list();
            }
            if net.wifi != Some(true) {
                pending = None;
            } else if scan && pending.is_none() {
                if let Some(w) = Wlan::open() {
                    w.read(&mut net, &mut seen);
                    if !net.blocked {
                        pending = Scan::start(w, own.clone());
                    }
                }
            }
            net.scanning = pending.is_some();
            if net.bluetooth != Some(true) {
                net.listed(vec![]);
            } else if devices {
                net.listed(paired());
            }
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            let Some(c) = Scan::next(&rx, pending.as_ref().map(|s| s.notice.until)) else { break };
            cmd = c;
        }
    });
    tx
}
fn later(tx: &Sender<Cmd>, ms: u64, c: Cmd) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = tx.send(c);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_attempt_leaves_a_newer_one_alone() {
        let mut a = Attempts::default();
        let (home, cafe) = (a.begin("Home"), a.begin("Cafe"));
        assert!(a.latest(cafe) && !a.latest(home), "nobody is told about the network that was left");
        assert!(!a.repeated("Home", home), "but its wrong password goes");
        let again = a.begin("Home");
        assert!(a.repeated("Home", home) && !a.repeated("Home", again));
        assert!(!a.repeated("Cafe", cafe));
    }
    #[test]
    fn read_again_only_when_our_adapter_finishes_scanning() {
        let (tx, rx) = channel();
        let n = Notice { interface: GUID::from_u128(1), until: Instant::now(), tx };
        let notify = |interface, code: WLAN_NOTIFICATION_ACM| {
            let mut data = L2_NOTIFICATION_DATA { NotificationSource: WLAN_NOTIFICATION_SOURCE_ACM, NotificationCode: code.0 as u32, InterfaceGuid: interface, ..Default::default() };
            unsafe { scanned(&mut data, std::ptr::from_ref(&n).cast_mut().cast()) };
        };
        notify(GUID::from_u128(2), wlan_notification_acm_scan_complete);
        notify(n.interface, wlan_notification_acm_connection_complete);
        assert!(rx.try_recv().is_err());
        for code in [wlan_notification_acm_scan_complete, wlan_notification_acm_scan_fail] {
            notify(n.interface, code);
            assert!(matches!(rx.try_recv(), Ok(Cmd::Scanned(t)) if t == n.until));
        }
    }

    #[test]
    fn a_missing_notification_leaves_other_requests_free_and_still_updates_the_list() {
        let (tx, rx) = channel();
        tx.send(Cmd::Disconnect).unwrap();
        assert!(matches!(Scan::next(&rx, Some(Instant::now() + Duration::from_secs(4))), Some(Cmd::Disconnect)));
        let until = Instant::now();
        assert!(matches!(Scan::next(&rx, Some(until)), Some(Cmd::Scanned(t)) if t == until));
    }
    #[test]
    fn names_are_also_given_as_bytes() {
        for (name, hex) in [("Cafe 1", "436166652031"), ("Eylül", "45796CC3BC6C"), ("Łódź", "C581C3B364C5BA"), ("Дом", "D094D0BED0BC"), ("家", "E5AEB6"), ("📱", "F09F93B1")] {
            let p = profile_for(name, "secret", DOT11_AUTH_ALGO_RSNA_PSK, DOT11_CIPHER_ALGO_CCMP).unwrap();
            assert!(p.contains(&format!("<SSID><hex>{hex}</hex><name>{name}</name></SSID>")), "{name}");
        }
    }
    #[test]
    fn open_profile() {
        let p = profile_for("open", "", DOT11_AUTH_ALGO_80211_OPEN, DOT11_CIPHER_ALGO_NONE).unwrap();
        assert!(
            p.contains("<authentication>open</authentication>") && p.contains("<encryption>none</encryption>") && p.contains("<connectionMode>manual</connectionMode>") && !p.contains("sharedKey")
        );
    }
    #[test]
    fn wpa2_and_wpa_profiles() {
        let wpa2_aes = profile_for("home", "secret", DOT11_AUTH_ALGO_RSNA_PSK, DOT11_CIPHER_ALGO_CCMP).unwrap();
        assert!(
            wpa2_aes.contains("<authentication>WPA2PSK</authentication>")
                && wpa2_aes.contains("<encryption>AES</encryption>")
                && wpa2_aes.contains("<connectionMode>auto</connectionMode>")
                && wpa2_aes.contains("<keyMaterial>secret</keyMaterial>")
        );
        let wpa2_tkip = profile_for("home", "secret", DOT11_AUTH_ALGO_RSNA_PSK, DOT11_CIPHER_ALGO_TKIP).unwrap();
        assert!(wpa2_tkip.contains("<authentication>WPA2PSK</authentication>") && wpa2_tkip.contains("<encryption>TKIP</encryption>"));
        let wpa_aes = profile_for("old", "secret", DOT11_AUTH_ALGO_WPA_PSK, DOT11_CIPHER_ALGO_CCMP).unwrap();
        assert!(wpa_aes.contains("<authentication>WPAPSK</authentication>") && wpa_aes.contains("<encryption>AES</encryption>"));
        let wpa_tkip = profile_for("old", "secret", DOT11_AUTH_ALGO_WPA_PSK, DOT11_CIPHER_ALGO_TKIP).unwrap();
        assert!(wpa_tkip.contains("<authentication>WPAPSK</authentication>") && wpa_tkip.contains("<encryption>TKIP</encryption>"));
    }
    #[test]
    fn wpa3_sae_profile() {
        let p = profile_for("modern", "secret", DOT11_AUTH_ALGO_WPA3_SAE, DOT11_CIPHER_ALGO_CCMP).unwrap();
        assert!(
            p.contains("<authentication>WPA3SAE</authentication>") && p.contains("<encryption>AES</encryption>") && p.contains("<connectionMode>auto</connectionMode>") && p.contains("<sharedKey>")
        );
    }
    #[test]
    fn a_key_in_hexadecimal_is_no_passphrase() {
        let kind = |key: &str, auth| {
            let p = profile_for("home", key, auth, DOT11_CIPHER_ALGO_CCMP).unwrap();
            p.split("<keyType>").nth(1).and_then(|t| t.split('<').next()).unwrap().to_string()
        };
        let key = "0123456789abcdefABCDEF0123456789".repeat(2);
        for auth in [DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA_PSK] {
            assert_eq!(kind(&key, auth), "networkKey");
            // The longest passphrase has 63 characters, and those may be digits too.
            assert_eq!(kind(&key[1..], auth), "passPhrase");
            assert_eq!(kind("secret", auth), "passPhrase");
        }
        // There a password can have any length, and Windows refuses anything else.
        assert_eq!(kind(&key, DOT11_AUTH_ALGO_WPA3_SAE), "passPhrase");
    }
    #[test]
    fn a_network_goes_only_when_it_is_missing_for_a_while() {
        let w = |ssid: &str, signal, connected| Wifi { ssid: ssid.into(), signal, connected, ..Default::default() };
        let e = |wifi| Entry { wifi, auth: DOT11_AUTH_ALGO_WPA3_SAE, cipher: DOT11_CIPHER_ALGO_CCMP };
        let (mut seen, start) = (Seen::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        seen.update(vec![e(w("far", 20, false)), e(w("old", 90, true)), e(w("new", 50, false))], at(0));
        // Joined another one, and Windows lists only that.
        for s in [2, 10, 29] {
            assert_eq!(seen.update(vec![e(w("new", 50, true))], at(s)), [w("new", 50, true), w("old", 90, false), w("far", 20, false)]);
        }
        // Those that are missing can still be joined, with the right kind of security.
        assert_eq!(seen.0["far"].1.auth, DOT11_AUTH_ALGO_WPA3_SAE);
        seen.update(vec![e(w("new", 50, true)), e(w("old", 80, false))], at(29));
        assert_eq!(seen.update(vec![e(w("new", 50, true))], at(31)), [w("new", 50, true), w("old", 80, false)]);
        // Nothing from an hour ago is shown when the panel opens again.
        assert_eq!(seen.update(vec![e(w("cafe", 40, false))], at(3600)), [w("cafe", 40, false)]);
    }

    #[test]
    fn a_forgotten_network_is_not_known_even_while_it_is_missing() {
        let mut seen = Seen::default();
        let wifi = Wifi { ssid: "home".into(), known: true, ..Default::default() };
        let now = Instant::now();
        seen.update(vec![Entry { wifi, auth: DOT11_AUTH_ALGO_RSNA_PSK, cipher: DOT11_CIPHER_ALGO_CCMP }], now);
        seen.forgotten("home");
        assert!(!seen.update(vec![], now)[0].known);
    }

    #[test]
    fn names_cannot_break_the_profile() {
        let p = profile_for("a<b>&\"c", "p&<w\">", DOT11_AUTH_ALGO_RSNA_PSK, DOT11_CIPHER_ALGO_CCMP).unwrap();
        assert!(p.contains("<name>a&lt;b&gt;&amp;&quot;c</name>") && p.contains("<keyMaterial>p&amp;&lt;w&quot;&gt;</keyMaterial>"));
    }
    #[test]
    fn enterprise_and_empty_password_rejected() {
        for auth in [DOT11_AUTH_ALGO_RSNA, DOT11_AUTH_ALGO_WPA, DOT11_AUTH_ALGO_WPA3, DOT11_AUTH_ALGO_WPA3_ENT, DOT11_AUTH_ALGO_WPA3_ENT_192] {
            assert!(profile_for("corp", "secret", auth, DOT11_CIPHER_ALGO_CCMP).is_none());
        }
        for auth in [DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA_PSK, DOT11_AUTH_ALGO_WPA3_SAE] {
            assert!(profile_for("home", "", auth, DOT11_CIPHER_ALGO_CCMP).is_none());
        }
    }

    #[test]
    fn networks_are_read_without_location() {
        let text = "Interface name : Wi-Fi\nThere are 3 networks currently visible.\n\nSSID 1 : Home Net\n    Network type            : Infrastructure\n    Authentication          : WPA2-Personal\n    Encryption              : CCMP\n    BSSID 1                 : aa:bb:cc:dd:ee:ff\n         Signal             : 85%\n         Radio type         : 802.11ac\n    BSSID 2                 : aa:bb:cc:dd:ee:00\n         Signal             : 40%\n\nSSID 2 : Cafe: Guest\n    Authentication          : Open\n    Encryption              : None\n    BSSID 1                 : 11:22:33:44:55:66\n         Signal             : 60%\n\nSSID 3 : Office\n    Authentication          : WPA3-Personal\n    Encryption              : CCMP\n    BSSID 1                 : 11:22:33:44:55:77\n         Signal             : 70%\n";
        let profiles = parse_profiles("Profiles on interface Wi-Fi:\n    All User Profile     : Home Net\n    All User Profile     : Old Place\n");
        assert_eq!(profiles, ["Home Net", "Old Place"]);
        let current = parse_current("    Name                   : Wi-Fi\n    SSID                   : Home Net\n    BSSID                  : aa:bb:cc:dd:ee:ff\n    State                  : connected\n    Signal                 : 88%\n    Profile                : Home Net\n");
        let list = parse_networks(text, &profiles, current.as_ref());
        let got: Vec<_> = list.iter().map(|e| (e.wifi.ssid.as_str(), e.wifi.signal, e.wifi.secure, e.wifi.known, e.wifi.connected)).collect();
        assert_eq!(got, [("Home Net", 88, true, true, true), ("Cafe: Guest", 60, false, false, false), ("Office", 70, true, false, false), ("Old Place", 0, true, true, false)]);
        assert_eq!(list[0].auth, DOT11_AUTH_ALGO_RSNA_PSK);
        assert_eq!(list[1].auth, DOT11_AUTH_ALGO_80211_OPEN);
        assert_eq!(list[2].auth, DOT11_AUTH_ALGO_WPA3_SAE);
        // Nothing visible and nothing connected stays empty, so the panel can say so plainly.
        assert!(parse_networks("There are 0 networks currently visible.", &[], None).is_empty());
        // The nearby list refused, as Windows 11 does with location off: the
        // saved networks and the one in use still show, so they can be joined.
        let denied = "Network shell commands need location permission to access WLAN information.\nAccess is denied.";
        let list = parse_networks(denied, &profiles, current.as_ref());
        let got: Vec<_> = list.iter().map(|e| (e.wifi.ssid.as_str(), e.wifi.known, e.wifi.connected)).collect();
        assert_eq!(got, [("Home Net", true, true), ("Old Place", true, false)]);
        // And with nothing saved, the one in use alone still shows.
        let list = parse_networks(denied, &[], current.as_ref());
        assert_eq!(list.len(), 1);
        assert!(list[0].wifi.connected);
        assert!(parse_current("    State                  : disconnected\n").is_none());
    }
    #[test]
    fn a_device_is_asked_until_it_has_done_it() {
        let mut n = super::Net::default();
        let (mut a, b) = (Bluetooth { container: 1, ..Default::default() }, Bluetooth { container: 2, ..Default::default() });
        n.ask(a.container, true);
        assert!(n.asked(&a).is_some_and(|x| x.connect && !x.failed) && n.asked(&b).is_none());
        // The answer to a question from before.
        n.in_vain(a.container, false);
        assert!(!n.asked(&a).unwrap().failed);
        n.in_vain(a.container, true);
        assert!(n.asked(&a).unwrap().failed);
        // Switched on after all, and what has been done does not come back when it leaves.
        for connected in [true, false] {
            a.connected = connected;
            n.listed(vec![a.clone(), b.clone()]);
            assert!(n.asked(&a).is_none());
        }
        n.ask(a.container, false);
        assert!(n.asked(&a).is_some_and(|x| !x.connect && !x.failed) && n.asked.len() == 1);
    }
    #[test]
    fn a_late_answer_does_not_end_joining_another_network() {
        let mut n = super::Net::default();
        n.join("old");
        n.join("new");
        n.joined("old", false);
        assert_eq!((n.joining.as_deref(), n.failed.as_deref()), (Some("new"), None));
        n.joined("new", false);
        assert_eq!((n.joining.as_deref(), n.failed.as_deref()), (None, Some("new")));
        n.forgotten("old");
        assert_eq!(n.failed.as_deref(), Some("new"));
        n.forgotten("new");
        assert_eq!(n.failed, None);
        n.join("new");
        n.joined("new", false);
        n.join("new");
        assert_eq!(n.failed, None);
        n.joined("new", true);
        assert_eq!((n.joining, n.failed), (None, None));
    }
}
