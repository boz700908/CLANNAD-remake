#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
include!("desktop_main.rs");

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {}
