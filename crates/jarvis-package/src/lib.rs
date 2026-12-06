//! Linux install layout for the Jarvis desktop IDE.
//!
//! On Linux, [`stage`] writes a Debian package root and an AppDir. Both contain
//! the desktop shell and `jarvisd`. [`build_deb`] turns the root into a `.deb`
//! with `dpkg-deb`. The binaries are copied from the paths the caller supplies.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::{build_deb, stage, PackageInputs, StagedPackage};
