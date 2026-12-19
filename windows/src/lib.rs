//! Claude usage in the Windows tray: the platform-independent part (data, pace maths, text, icon pixels).
//! `main.rs` and `app.rs` hold the Windows-only tray, popup and registry code.

pub mod icon;
pub mod live;
pub mod pace;
pub mod present;
pub mod usage;
