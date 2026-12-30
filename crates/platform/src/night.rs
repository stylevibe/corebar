//! The night light of Windows, by way of the record it keeps in the registry. Windows notices a new one at once.
use crate::util::{now, reg_bytes, reg_set_bytes};
use smooth_core::night;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

/// Where Windows 11 keeps it, and where Windows 10 keeps it. Both are looked at, in the order this Windows
/// writes them, and a switch is written back to the place the record was found in.
const CURRENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const CACHE: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\Cache\DefaultAccount$$windows.data.bluelightreduction.bluelightreductionstate\Current";

fn places() -> [&'static str; 2] {
    if crate::util::win10() {
        [CACHE, CURRENT]
    } else {
        [CURRENT, CACHE]
    }
}
fn record() -> Option<(&'static str, Vec<u8>)> {
    places().into_iter().find_map(|path| reg_bytes(HKEY_CURRENT_USER, path, "Data").filter(|d| night::on(d).is_some()).map(|d| (path, d)))
}
/// `None` when night light was never used, or is written down in a way we do not know.
pub fn get() -> Option<bool> {
    night::on(&record()?.1)
}
pub fn switch(on: bool) {
    // A schedule may have been first.
    if let Some((path, d)) = record().filter(|(_, d)| night::on(d) == Some(!on)) {
        if let Some(d) = night::switched(&d, on, now() as u64) {
            let _ = reg_set_bytes(HKEY_CURRENT_USER, path, "Data", &d);
        }
    }
}
