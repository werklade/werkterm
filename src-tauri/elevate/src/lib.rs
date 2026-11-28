//! Shared code of Werkterm and its administrator helper `werkterm-elevate`.
//!
//! Werkterm (never elevated) starts the helper with the `runas` verb (UAC prompt). The helper
//! creates a named pipe that only the current user may open, waits for exactly one client,
//! checks the client's process id and a one-time token, and then runs one shell in a
//! pseudo console. Input, output, resize and the exit code travel over the pipe in the
//! length-prefixed frames of [`protocol`].
//!
//! Werkterm passes only a shell id ([`shell`]); the helper resolves the program at an exact,
//! administrator-protected place itself ([`trust`]). Werkterm offers administrator tabs only
//! when the helper itself lies in such a place (all-users install below Program Files).
//!
//! [`protocol`], [`launch`], [`shell`] and the rules in [`trust`] are platform-neutral and
//! unit-tested everywhere; the pipe code and the file-system checks exist only on Windows.

pub mod launch;
pub mod protocol;
pub mod shell;
pub mod trust;

#[cfg(windows)]
pub mod pipe;
