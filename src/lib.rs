//! Windows x64 in-process ASIO virtual device.
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
compile_error!("Build Soap Lock for x86_64-pc-windows-msvc");

mod asio;
mod audio;
mod clock;
mod com;
mod diagnostics;
mod ntp;
mod panel;
mod stream;

use std::sync::{Mutex, MutexGuard};

// 音频与 NTP 分文件保存，旧版地址文件仍可直接读取。
fn config(name: &str) -> Result<std::path::PathBuf, &'static str> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable")?;
    Ok(std::path::PathBuf::from(base).join("SoapLock").join(name))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
