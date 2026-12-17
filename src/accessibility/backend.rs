//! Platform voice channels. All policy lives in speech.rs.
use super::speech::Completion;

#[cfg(all(feature = "accessibility", target_os = "windows"))]
#[path = "windows.rs"]
mod native;
#[cfg(all(feature = "accessibility", target_os = "linux"))]
#[path = "linux.rs"]
mod native;
#[cfg(all(feature = "accessibility", any(target_os = "macos", target_os = "ios")))]
#[path = "apple.rs"]
mod native;
#[cfg(all(feature = "accessibility", target_os = "android"))]
#[path = "android.rs"]
mod native;
#[cfg(all(feature = "accessibility", target_os = "horizon"))]
#[path = "horizon.rs"]
mod native;
#[cfg(not(all(
    feature = "accessibility",
    any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "horizon"
    )
)))]
mod native {
    use super::Completion;
    #[derive(Default)]
    pub struct Backend;
    impl Backend {
        pub fn speak(&mut self, _: &str) -> bool {
            false
        }
        pub fn stop(&mut self) {}
        pub fn completion(&mut self) -> Completion {
            Completion::Unavailable
        }
    }
}
pub use native::Backend;
#[cfg(all(feature = "accessibility", target_os = "ios"))]
pub use native::{clipboard_read, clipboard_write};
