//! Windows x64 in-process ASIO virtual device.
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
compile_error!("Build Soap Lock for x86_64-pc-windows-msvc");

mod asio;
mod clock;
mod com;
mod ntp;
mod panel;
mod stream;

use std::sync::{Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
