use super::{PHASE_TIMEOUT, SftpSession, SshManager, quote};
use crate::{
    certs::server::{
        ExecChannel, ExecOutput, PasswordSource, SUDO_READY, SessionChannel, SudoStatus,
        negotiate_sudo, sudo_command,
    },
    ui_error::{ui_code, ui_err},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;

const FAILED: &str = ui_code("SUDO_FAILED");
const NEGOTIATION_MARGIN: Duration = Duration::from_secs(2);
pub(crate) const SEARCH: &str = "for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/lib/sftp-server /usr/sbin/sftp-server; do if [ -x \"$p\" ]; then printf '%s\\n' \"$p\"; exit 0; fi; done; exit 1";

// Only accept fixed candidates before using the path in a shell command.
pub(crate) fn allowed_server(path: &str) -> bool {
    [
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
        "/usr/lib/ssh/sftp-server",
        "/usr/libexec/sftp-server",
        "/usr/lib/sftp-server",
        "/usr/sbin/sftp-server",
    ]
    .contains(&path)
}

pub(crate) fn denied(output: &[u8]) -> bool {
    let text = String::from_utf8_lossy(output).to_ascii_lowercase();
    [
        "not in the sudoers",
        "not allowed",
        "may not run",
        "not permitted",
    ]
    .iter()
    .any(|s| text.contains(s))
}
// Without a password sudo must never prompt: an empty answer on EOF could count as a failed
// attempt (pam_faillock). With one, the prompt marker decides when the password is written.
fn sftp_command(path: &str, has_password: bool) -> String {
    let action = format!("exec {}", quote(path));
    if has_password {
        sudo_command(&action)
    } else {
        let script = format!("printf '%s\\n' '{SUDO_READY}' >&2; {action}");
        format!("LC_ALL=C command -p sudo -n sh -c {}", quote(&script))
    }
}

async fn negotiate_sftp(
    channel: &mut impl ExecChannel,
    path: &str,
    password: Option<Zeroizing<String>>,
    budget: Duration,
) -> Result<(), &'static str> {
    let has_password = password.is_some();
    let password = Mutex::new(password);
    let source: &PasswordSource<'_> = &|| {
        let password = password.lock().expect("password source mutex").take();
        Box::pin(async move { Ok(password) })
    };
    let command = sftp_command(path, has_password);
    let result = match negotiate_sudo(channel, &command, source, budget).await {
        Ok((_, ExecOutput { stdout, .. })) if stdout.is_empty() => Ok(()),
        Err(SudoStatus::PasswordMissing) => Err(ui_code("SUDO_PASSWORD")),
        // Without a password sudo runs with -n: any other failure means a password is needed.
        Err(SudoStatus::Failed) if !has_password => Err(ui_code("SUDO_PASSWORD")),
        Err(SudoStatus::WrongPassword) => Err(ui_code("SUDO_WRONG_PASSWORD")),
        Err(SudoStatus::Denied) => Err(ui_code("SUDO_DENIED")),
        _ => Err(FAILED),
    };
    if result.is_err() {
        channel.close().await;
    }
    result
}

impl SshManager {
    pub(crate) async fn sudo_active(&self, id: u32) -> Result<bool, String> {
        Ok(self.session(id).await?.sudo_sftp.lock().await.is_some())
    }
    pub async fn sudo_enable(&self, id: u32, password: Option<String>) -> Result<(), String> {
        let password = password.map(Zeroizing::new);
        if password
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.contains(['\n', '\r', '\0']))
        {
            return Err(FAILED.into());
        }
        let session = self.session(id).await?;
        if session.sftp.get().is_none() {
            return Err(ui_err("SFTP_ONLY").into());
        }
        // Serialize toggles, including setup, so disable cannot race publication.
        let mut active = session.sudo_sftp.lock().await;
        if active.is_some() {
            return Ok(());
        }
        let deadline = tokio::time::Instant::now() + PHASE_TIMEOUT;
        let has_password = password.is_some();
        let result = tokio::time::timeout_at(deadline, async {
            let path = super::exec(&session.handle, SEARCH.into())
                .await
                .map_err(|_| ui_code("SUDO_NO_SFTP"))?;
            let path = path.trim();
            if !allowed_server(path) {
                return Err(ui_code("SUDO_NO_SFTP"));
            }
            let channel = session
                .handle
                .channel_open_session()
                .await
                .map_err(|_| FAILED)?;
            let mut channel = SessionChannel::new(channel);
            // Leave a margin so a hang after the password ends inside the negotiation and is
            // reported as a wrong password, not as a generic outer timeout.
            let budget = deadline
                .saturating_duration_since(tokio::time::Instant::now())
                .saturating_sub(NEGOTIATION_MARGIN);
            let negotiated = negotiate_sftp(&mut channel, path, password, budget).await;
            let channel = match negotiated {
                Ok(()) => channel,
                // sudoers rules often name sftp-server itself, which the sh wrapper does not
                // match. sudo -n never reads stdin, so a direct start without a password is
                // safe; the SFTP handshake decides whether it ran.
                Err(code) if !has_password && code != FAILED => {
                    let channel = session
                        .handle
                        .channel_open_session()
                        .await
                        .map_err(|_| code)?;
                    let mut channel = SessionChannel::new(channel);
                    channel
                        .start(&format!("LC_ALL=C command -p sudo -n {}", quote(path)))
                        .await
                        .map_err(|_| code)?;
                    return SftpSession::new(channel.into_channel().into_stream())
                        .await
                        .map(Arc::new)
                        .map_err(|_| code);
                }
                Err(code) => return Err(code),
            };
            SftpSession::new(channel.into_channel().into_stream())
                .await
                .map(Arc::new)
                .map_err(|_| FAILED)
        })
        .await
        .map_err(|_| FAILED.to_owned())?
        .map_err(str::to_owned)?;
        *active = Some(result);
        Ok(())
    }
    pub async fn sudo_disable(&self, id: u32) -> Result<(), String> {
        let session = self.session(id).await?;
        if let Some(sftp) = session.sudo_sftp.lock().await.take() {
            // Stop routing new work immediately. Existing Arc leases (transfers)
            // finish on the original channel before that channel is closed.
            if Arc::strong_count(&sftp) == 1 {
                let _ = sftp.close().await;
            } else {
                let owner = Arc::downgrade(&session);
                tokio::spawn(async move {
                    while Arc::strong_count(&sftp) > 1
                        && owner
                            .upgrade()
                            .is_some_and(|s| !s.finished.load(std::sync::atomic::Ordering::Acquire))
                    {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    let _ = sftp.close().await;
                });
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use russh::ChannelMsg;
    use std::collections::VecDeque;

    const PROMPT: &str = "[werkterm-sudo-prompt]";
    const READY: &str = "[werkterm-sudo-ready]\n";

    #[derive(Default)]
    struct FakeExec {
        messages: VecDeque<ChannelMsg>,
        command: String,
        written: Vec<u8>,
        closed: bool,
        stall: bool,
    }

    impl ExecChannel for FakeExec {
        async fn start(&mut self, command: &str) -> Result<(), String> {
            self.command = command.to_owned();
            Ok(())
        }

        async fn write(&mut self, stdin: &[u8]) -> Result<(), String> {
            self.written.extend_from_slice(stdin);
            Ok(())
        }

        async fn eof(&mut self) -> Result<(), String> {
            panic!("SFTP needs an open channel")
        }

        async fn receive(&mut self) -> Option<ChannelMsg> {
            match self.messages.pop_front() {
                None if self.stall => std::future::pending().await,
                message => message,
            }
        }

        async fn close(&mut self) {
            self.closed = true;
        }
    }

    fn stderr(text: &str) -> ChannelMsg {
        ChannelMsg::ExtendedData {
            data: text.as_bytes().to_vec().into(),
            ext: 1,
        }
    }

    async fn assert_negotiation(
        messages: impl Into<VecDeque<ChannelMsg>>,
        password: Option<&str>,
        expected: Result<(), &'static str>,
        written: &[u8],
    ) {
        let mut channel = FakeExec {
            messages: messages.into(),
            ..Default::default()
        };
        let secret = password.map(|value| Zeroizing::new(value.to_owned()));
        let result = negotiate_sftp(
            &mut channel,
            "/usr/lib/openssh/sftp-server",
            secret,
            PHASE_TIMEOUT,
        )
        .await;
        assert_eq!(result, expected);
        assert_eq!(channel.written, written);
        assert_eq!(channel.closed, expected.is_err());
        assert_eq!(
            channel.command.contains(" sudo -k -S -p "),
            password.is_some()
        );
        assert_eq!(channel.command.contains(" sudo -n "), password.is_none());
    }

    #[tokio::test]
    async fn hang_after_password_counts_as_wrong_password() {
        let mut channel = FakeExec {
            messages: [stderr(PROMPT)].into(),
            stall: true,
            ..Default::default()
        };
        let secret = Some(Zeroizing::new("secret".to_owned()));
        let result = negotiate_sftp(
            &mut channel,
            "/usr/lib/openssh/sftp-server",
            secret,
            Duration::from_millis(50),
        )
        .await;
        assert_eq!(result, Err(ui_code("SUDO_WRONG_PASSWORD")));
        assert_eq!(
            channel.written,
            b"secret
"
        );
        assert!(channel.closed);
    }

    #[tokio::test]
    async fn failure_without_prompt_with_password_is_not_a_password_request() {
        assert_negotiation(
            [
                stderr(
                    "sh: 1: sudo: not found
",
                ),
                ChannelMsg::ExitStatus { exit_status: 127 },
            ],
            Some("secret"),
            Err(FAILED),
            b"",
        )
        .await;
    }

    #[tokio::test]
    async fn without_password_sudo_never_prompts() {
        assert_negotiation(
            [
                stderr(
                    "sudo: a password is required
",
                ),
                ChannelMsg::ExitStatus { exit_status: 1 },
            ],
            None,
            Err(ui_code("SUDO_PASSWORD")),
            b"",
        )
        .await;
        assert_negotiation([stderr(READY)], None, Ok(()), b"").await;
        assert_negotiation(
            [stderr(
                "sudo: user is not allowed to execute '/bin/sh'
",
            )],
            None,
            Err(ui_code("SUDO_DENIED")),
            b"",
        )
        .await;
    }

    #[test]
    fn sftp_command_quotes_path_and_marks_ready() {
        let script =
            r"printf '%s\n' '[werkterm-sudo-ready]' >&2; exec '/usr/lib/openssh/sftp-server'";
        assert_eq!(
            sftp_command("/usr/lib/openssh/sftp-server", false),
            format!("LC_ALL=C command -p sudo -n sh -c {}", quote(script))
        );
        assert_eq!(
            sftp_command("/usr/lib/openssh/sftp-server", true),
            sudo_command("exec '/usr/lib/openssh/sftp-server'")
        );
    }

    #[tokio::test]
    async fn nopasswd_leaves_stdin_empty() {
        assert_negotiation([stderr(READY)], Some("secret"), Ok(()), b"").await;
    }

    #[tokio::test]
    async fn sends_password_once_after_prompt() {
        assert_negotiation(
            [stderr(PROMPT), stderr(READY)],
            Some("secret"),
            Ok(()),
            b"secret\n",
        )
        .await;
    }

    #[tokio::test]
    async fn wrong_password_is_not_resent() {
        assert_negotiation(
            [
                stderr(PROMPT),
                stderr("Sorry, try again.\n[werkterm-sudo-prompt]"),
            ],
            Some("secret"),
            Err(ui_code("SUDO_WRONG_PASSWORD")),
            b"secret\n",
        )
        .await;
    }

    #[tokio::test]
    async fn wrong_password_with_one_attempt() {
        assert_negotiation(
            [
                stderr(PROMPT),
                stderr("sudo: 1 incorrect password attempt\n"),
                ChannelMsg::ExitStatus { exit_status: 1 },
            ],
            Some("secret"),
            Err(ui_code("SUDO_WRONG_PASSWORD")),
            b"secret\n",
        )
        .await;
    }

    #[tokio::test]
    async fn denied_without_prompt_leaves_stdin_empty() {
        assert_negotiation(
            [stderr("user is not in the sudoers file")],
            Some("secret"),
            Err(ui_code("SUDO_DENIED")),
            b"",
        )
        .await;
    }

    #[tokio::test]
    async fn prompt_without_password_requests_one() {
        assert_negotiation([stderr(PROMPT)], None, Err(ui_code("SUDO_PASSWORD")), b"").await;
    }

    #[tokio::test]
    async fn stdout_before_ready_fails() {
        assert_negotiation(
            [
                ChannelMsg::Data {
                    data: b"stray".to_vec().into(),
                },
                stderr(READY),
            ],
            None,
            Err(ui_code("SUDO_FAILED")),
            b"",
        )
        .await;
    }

    #[test]
    fn search_is_posix_and_candidates_are_in_order() {
        assert_eq!(
            SEARCH,
            "for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/lib/sftp-server /usr/sbin/sftp-server; do if [ -x \"$p\" ]; then printf '%s\\n' \"$p\"; exit 0; fi; done; exit 1"
        );
        assert!(denied(b"user is not in the sudoers file"));
        assert!(!denied(b"a password is required"));
    }
    #[test]
    fn quoting_handles_shell_metacharacters() {
        assert_eq!(quote("/a'b;$(id)\n"), "'/a'\\''b;$(id)\n'");
        assert_eq!(quote(""), "''");
    }
}
