//! Shared code of Werkterm and its administrator helper `werkterm-elevate`.
//!
//! Werkterm (never elevated) starts the helper with the `runas` verb (UAC prompt). The helper
//! creates a named pipe that only the current user may open, waits for exactly one client,
//! checks the client's process id and a one-time token, and then runs one shell in a
//! pseudo console. Input, output, resize and the exit code travel over the pipe in the
//! length-prefixed frames of [`protocol`].
//!
//! [`protocol`] and [`launch`] are platform-neutral and unit-tested everywhere; the pipe code
//! exists only on Windows.

pub mod launch;
pub mod protocol;

#[cfg(windows)]
pub mod pipe;
