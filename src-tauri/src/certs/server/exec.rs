use super::{PHASE, discovery::SudoStatus, error, valid_password};
use crate::ssh::{quote, sudo::denied};
use russh::{Channel, ChannelMsg, client::Msg};
use std::{pin::Pin, time::Duration};
use zeroize::Zeroizing;

pub(super) const MAX_BYTES: usize = 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;
const MAX_NEGOTIATION: usize = 8 * 1024;
pub(super) const SUDO_PROMPT: &str = "[werkterm-sudo-prompt]";
pub(crate) const SUDO_READY: &str = "[werkterm-sudo-ready]";

type Password = Result<Option<Zeroizing<String>>, String>;
pub(crate) type PasswordSource<'a> =
    dyn Fn() -> Pin<Box<dyn Future<Output = Password> + Send + 'a>> + Sync + 'a;

pub(crate) fn sudo_command(action: &str) -> String {
    let script = format!("printf '%s\\n' '{}' >&2; {action}", SUDO_READY);
    format!(
        "LC_ALL=C command -p sudo -k -S -p {} sh -c {}",
        quote(SUDO_PROMPT),
        quote(&script)
    )
}

#[derive(Default)]
pub(crate) struct ExecOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: Option<u32>,
}

pub(crate) trait ExecChannel {
    async fn start(&mut self, command: &str) -> Result<(), String>;
    async fn write(&mut self, stdin: &[u8]) -> Result<(), String>;
    async fn eof(&mut self) -> Result<(), String>;
    async fn receive(&mut self) -> Option<ChannelMsg>;
    async fn close(&mut self);
}

// The guard also closes the channel when a scan is cancelled during setup or exec.
pub(crate) struct SessionChannel(Option<Channel<Msg>>);

impl SessionChannel {
    pub fn new(channel: Channel<Msg>) -> Self {
        Self(Some(channel))
    }

    pub fn channel(&mut self) -> &mut Channel<Msg> {
        self.0.as_mut().expect("open session channel")
    }

    pub fn into_channel(mut self) -> Channel<Msg> {
        self.0.take().expect("open session channel")
    }
}

impl Drop for SessionChannel {
    fn drop(&mut self) {
        if let Some(channel) = self.0.take() {
            tokio::spawn(async move {
                let _ = tokio::time::timeout(PHASE, channel.close()).await;
            });
        }
    }
}

impl ExecChannel for SessionChannel {
    async fn start(&mut self, command: &str) -> Result<(), String> {
        self.channel()
            .exec(true, command)
            .await
            .map_err(|_| error("SERVER_CERTS_EXEC_FAILED"))?;
        crate::ssh::reply(self.channel())
            .await
            .map_err(|_| error("SERVER_CERTS_EXEC_FAILED"))
    }

    async fn write(&mut self, stdin: &[u8]) -> Result<(), String> {
        self.channel()
            .data(stdin)
            .await
            .map_err(|_| error("SERVER_CERTS_EXEC_FAILED"))
    }

    async fn eof(&mut self) -> Result<(), String> {
        self.channel()
            .eof()
            .await
            .map_err(|_| error("SERVER_CERTS_EXEC_FAILED"))
    }

    async fn receive(&mut self) -> Option<ChannelMsg> {
        self.channel().wait().await
    }

    async fn close(&mut self) {
        if self.channel().close().await.is_ok() {
            self.0.take();
        }
    }
}

pub(crate) async fn negotiate_sudo(
    channel: &mut impl ExecChannel,
    command: &str,
    get_password: &PasswordSource<'_>,
    budget: Duration,
) -> Result<(SudoStatus, ExecOutput), SudoStatus> {
    negotiate_sudo_capped(channel, command, get_password, budget, MAX_BYTES).await
}

async fn negotiate_sudo_capped(
    channel: &mut impl ExecChannel,
    command: &str,
    get_password: &PasswordSource<'_>,
    budget: Duration,
    stdout_limit: usize,
) -> Result<(SudoStatus, ExecOutput), SudoStatus> {
    // Once the password was sent, any end without READY counts as a failed attempt, so the
    // caller never sends the same password again (sudo may exit without a second prompt,
    // e.g. with passwd_tries=1 or pam_faillock).
    let mut prompted = false;
    let result =
        tokio::time::timeout(budget, async {
            channel
                .start(command)
                .await
                .map_err(|_| SudoStatus::Failed)?;
            let mut stderr = Vec::new();
            let mut output = ExecOutput::default();
            let mut remaining = MAX_NEGOTIATION;
            let ready = format!("{SUDO_READY}\n");
            while let Some(message) = channel.receive().await {
                match message {
                    ChannelMsg::ExtendedData { data, ext: 1 } => {
                        let len = remaining.min(data.len());
                        stderr.extend_from_slice(&data[..len]);
                        remaining -= len;
                        loop {
                            let ready_at = stderr.windows(ready.len()).enumerate().find_map(
                                |(start, bytes)| {
                                    (bytes == ready.as_bytes()
                                        && (start == 0 || stderr[start - 1] == b'\n'))
                                        .then_some(start)
                                },
                            );
                            let prompt_at = stderr
                                .windows(SUDO_PROMPT.len())
                                .position(|bytes| bytes == SUDO_PROMPT.as_bytes());
                            let end = ready_at
                                .into_iter()
                                .chain(prompt_at)
                                .min()
                                .unwrap_or(stderr.len());
                            if prompt_at == Some(end) && prompted {
                                return Err(SudoStatus::WrongPassword);
                            }
                            if denied(&stderr[..end]) {
                                return Err(SudoStatus::Denied);
                            }
                            if ready_at == Some(end) {
                                output
                                    .stderr
                                    .extend_from_slice(&stderr[end + ready.len()..]);
                                let tail = &data[len..];
                                let remaining = MAX_STDERR - output.stderr.len();
                                output
                                    .stderr
                                    .extend_from_slice(&tail[..remaining.min(tail.len())]);
                                let status = if prompted {
                                    SudoStatus::Password
                                } else {
                                    SudoStatus::Nopasswd
                                };
                                return Ok((status, output));
                            }
                            if prompt_at != Some(end) {
                                break;
                            }
                            prompted = true;
                            let password = get_password()
                                .await
                                .map_err(|_| SudoStatus::Failed)?
                                .ok_or(SudoStatus::PasswordMissing)?;
                            if !valid_password(&password) {
                                return Err(SudoStatus::Failed);
                            }
                            let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 1));
                            line.extend_from_slice(password.as_bytes());
                            line.push(b'\n');
                            drop(password);
                            channel.write(&line).await.map_err(|_| SudoStatus::Failed)?;
                            stderr.drain(..end + SUDO_PROMPT.len());
                        }
                        if remaining == 0 {
                            return Err(SudoStatus::Failed);
                        }
                    }
                    ChannelMsg::Data { data } => {
                        output
                            .append_stdout(&data, stdout_limit)
                            .map_err(|_| SudoStatus::Failed)?;
                    }
                    ChannelMsg::ExitStatus { .. }
                    | ChannelMsg::ExitSignal { .. }
                    | ChannelMsg::Close
                    | ChannelMsg::Eof => break,
                    ChannelMsg::Failure => return Err(SudoStatus::Failed),
                    _ => {}
                }
            }
            Err(if denied(&stderr) {
                SudoStatus::Denied
            } else if prompted {
                SudoStatus::WrongPassword
            } else {
                SudoStatus::Failed
            })
        })
        .await;
    match result {
        Ok(Err(SudoStatus::Failed)) | Err(_) if prompted => Err(SudoStatus::WrongPassword),
        Ok(result) => result,
        Err(_) => Err(SudoStatus::Failed),
    }
}

pub(super) async fn exec_capped(
    channel: &mut impl ExecChannel,
    command: &str,
    budget: Duration,
) -> Result<ExecOutput, String> {
    let output = tokio::time::timeout(budget, async {
        channel.start(command).await?;
        collect(channel, ExecOutput::default()).await
    })
    .await;
    let _ = tokio::time::timeout(budget, channel.close()).await;
    output.map_err(|_| error("SERVER_CERTS_TIMEOUT"))?
}

pub(super) async fn exec_with_stdin(
    channel: &mut impl ExecChannel,
    command: &str,
    stdin: &[u8],
    password: Option<&PasswordSource<'_>>,
    stdout_limit: usize,
    budget: Duration,
) -> Result<ExecOutput, String> {
    let output = tokio::time::timeout(budget, async {
        let buffered = if let Some(password) = password {
            negotiate_sudo_capped(
                channel,
                &sudo_command(command),
                password,
                budget,
                stdout_limit,
            )
            .await
            .map_err(|status| error(status.error_code()))?
            .1
        } else {
            channel.start(command).await?;
            ExecOutput::default()
        };
        if !stdin.is_empty() {
            channel.write(stdin).await?;
        }
        collect_capped(channel, buffered, stdout_limit).await
    })
    .await;
    let _ = tokio::time::timeout(budget, channel.close()).await;
    output.map_err(|_| error("SERVER_CERTS_TIMEOUT"))?
}

impl ExecOutput {
    fn append_stdout(&mut self, data: &[u8], limit: usize) -> Result<(), String> {
        if data.len() > limit.saturating_sub(self.stdout.len()) {
            return Err(error("SERVER_CERTS_TOO_LARGE"));
        }
        self.stdout.extend_from_slice(data);
        Ok(())
    }
}

pub(super) async fn collect(
    channel: &mut impl ExecChannel,
    output: ExecOutput,
) -> Result<ExecOutput, String> {
    collect_capped(channel, output, MAX_BYTES).await
}

async fn collect_capped(
    channel: &mut impl ExecChannel,
    mut output: ExecOutput,
    stdout_limit: usize,
) -> Result<ExecOutput, String> {
    if output.stdout.len() > stdout_limit {
        return Err(error("SERVER_CERTS_TOO_LARGE"));
    }
    channel.eof().await?;
    while let Some(message) = channel.receive().await {
        match message {
            ChannelMsg::Data { data } => {
                output.append_stdout(&data, stdout_limit)?;
            }
            ChannelMsg::ExtendedData { data, .. } => {
                let remaining = MAX_STDERR - output.stderr.len();
                output
                    .stderr
                    .extend_from_slice(&data[..remaining.min(data.len())]);
            }
            ChannelMsg::ExitStatus { exit_status } => output.exit = Some(exit_status),
            ChannelMsg::Failure => return Err(error("SERVER_CERTS_EXEC_FAILED")),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    Ok(output)
}
