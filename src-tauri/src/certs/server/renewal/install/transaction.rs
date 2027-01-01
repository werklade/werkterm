use super::*;
use std::time::Duration;
use tokio::time::Instant;

const BACKUP_SCRIPT: &str = "sh -s";
const UNDO_SCRIPT: &str = "# rollback";
pub(super) const INSTALLING: &str = ".installing";
pub(super) const INSTALLED: &str = ".installed";
pub(super) const CONFIGTEST: &str = r#"umask 022
for c in apache2ctl apachectl; do
    if command -v "$c" >/dev/null 2>&1; then exec "$c" configtest >&2; fi
done
exit 127"#;

fn budget(steps: usize) -> Duration {
    Duration::from_secs((60 + 10 * steps as u64).min(600))
}
const DETAIL_LIMIT: usize = 8192;
const OUTPUT_LIMIT: usize = 64 * 1024;
const ROLLBACK_INCOMPLETE: &str = "SERVER_CERTS_INSTALL_ROLLBACK_INCOMPLETE";
const WRITE_FAILED: &str = "SERVER_CERTS_INSTALL_WRITE_FAILED";
const CONFIGTEST_FAILED: &str = "SERVER_CERTS_INSTALL_CONFIGTEST_FAILED";

const HEADER: &str = r#"
set -eu
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export LC_ALL=C PATH
umask 077
[ "$(id -u)" = 0 ] || exit 78
safe_dir() {
    d=$1
    while [ -n "$d" ]; do
        [ -d "$d" ] && [ ! -L "$d" ] || exit 78
        owner=$(stat -c %u -- "$d")
        [ "$owner" = 0 ] || [ "$owner" = "$login_uid" ] || exit 78
        mode=$(stat -c %a -- "$d")
        [ "$((0$mode & 022))" = 0 ] || [ "$((0$mode & 01000))" != 0 ] || exit 78
        d=${d%/*}
    done
}
guard_file() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 1
    sum=$(sha256sum < "$1") || return 1
    [ "${sum%% *}" = "$2" ]
}
guard_link() {
    target=$(readlink -n -- "$1" && printf .) || return 1
    [ "$target" = "$2." ]
}
file_temp() {
    tmp=$(mktemp -- "$1/.werkterm-file.XXXXXXXX")
    trap 'rm -f -- "$tmp" || :' EXIT
    trap 'exit 1' HUP INT TERM
}
link_temp() {
    tmp=$(mktemp -d -- "$1/.werkterm-link.XXXXXXXX")
    trap 'rm -f -- "$tmp/link" || :; rmdir -- "$tmp" || :' EXIT
    trap 'exit 1' HUP INT TERM
}
"#;

struct Undo {
    path: String,
    script: String,
    restores_reference: bool,
}

struct Transaction<'a, 'b, R> {
    remote: &'b mut R,
    password: &'a PasswordSource<'a>,
    status: &'b mut SudoStatus,
    login_uid: u32,
    deadline: Instant,
    undo: Vec<Undo>,
    backup_dir: String,
}

impl<R: RemoteWrite> Transaction<'_, '_, R> {
    async fn run(
        &mut self,
        action: &str,
        data: &[u8],
        budget: Instant,
    ) -> Result<ExecOutput, String> {
        let remaining = budget.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(error(TIMEOUT));
        }
        let seconds = remaining
            .min(PHASE - Duration::from_secs(5))
            .as_secs()
            .max(1);
        let script = if action == BACKUP_SCRIPT {
            quote(action)
        } else {
            let path = quote(&self.backup_dir);
            let rollback_marker = quote(&child_path(&self.backup_dir, ".rollback"));
            // Fence out late apply scripts under the same lock used by rollback.
            let fence = if action.starts_with(UNDO_SCRIPT) {
                format!(": > {rollback_marker}")
            } else {
                format!("[ ! -e {rollback_marker} ] || exit 73")
            };
            quote(&format!(
                "login_uid={}\n{HEADER}\nsafe_dir {path}\nexec 9< {path}\nflock -w 8 -E 75 9\n{fence}\n{action}",
                self.login_uid,
            ))
        };
        let command = deadline_command(seconds, &script);
        exec(
            self.remote,
            Some(self.password),
            self.status,
            &command,
            data,
            OUTPUT_LIMIT,
        )
        .await
    }

    fn record_mutation(
        &mut self,
        output: Result<ExecOutput, String>,
        undo: Undo,
    ) -> Result<(), String> {
        let (result, may_have_changed) = match output {
            Ok(output) if output.exit == Some(0) => (Ok(()), true),
            Ok(output) => {
                // In live templates, 78 is a privilege/path guard and 73 is the
                // rollback fence (also the checksum/target guards for files and links).
                // Folder creation uses 74 for an existing path or failed mkdir.
                // File creation uses 74 for a collision before or during publication.
                // Config and link replacement have no 74 guard and publish only
                // after their final 73 guard. Backup has its own failure handling.
                let may_have_changed = !matches!(output.exit, Some(73 | 74 | 78));
                (Err(step_error(&output, &undo.path)), may_have_changed)
            }
            Err(cause) => {
                let may_have_changed = !matches!(
                    code_of(&cause),
                    Some("SUDO_PASSWORD" | "SUDO_WRONG_PASSWORD" | "SUDO_DENIED")
                );
                (Err(cause), may_have_changed)
            }
        };
        if may_have_changed {
            self.undo.push(undo);
        }
        result
    }

    async fn mutate(&mut self, action: &str, input: &[u8], undo: Undo) -> Result<(), String> {
        let output = self.run(action, input, self.deadline).await;
        self.record_mutation(output, undo)
    }

    async fn backup(&mut self, prepared: &PreparedPlan, dir: &str) -> Result<(), String> {
        // A timestamp names one exclusively created backup. Reusing the same reviewed plan
        // after any write requires a fresh timestamp so existing backups are never overwritten.
        let root = quote(BACKUP_ROOT);
        let backup = quote(dir);
        let installing = quote(&child_path(dir, INSTALLING));
        let mut action = format!(
            r#"login_uid={login_uid}
{HEADER}
current={backup}
trap 'status=$?; if [ "$status" != 0 ]; then printf "%s\n" "$current" >&2 || :; fi' EXIT
if [ ! -e /var/backups ] && [ ! -L /var/backups ]; then
    safe_dir /var
    [ "$(stat -c %u -- /var)" = 0 ] || exit 78
    mkdir -m 755 -- /var/backups || [ -d /var/backups ]
fi
safe_dir /var/backups
[ "$(stat -c %u -- /var/backups)" = 0 ] || exit 78
if [ ! -e {root} ] && [ ! -L {root} ]; then
    if mkdir -m 700 -- {root}; then
        chown -- 0:0 {root}
        chmod -- 00700 {root}
    fi
fi
[ -d {root} ] && [ ! -L {root} ] && [ "$(stat -c %u:%g:%a -- {root})" = 0:0:700 ] || exit 78
[ ! -e {backup} ] && [ ! -L {backup} ] || exit 74
mkdir -m 700 -- {backup}
chown -- 0:0 {backup}
chmod -- 00700 {backup}
[ "$(stat -c %u:%g:%a -- {backup})" = 0:0:700 ] || exit 78
: > {installing}
"#,
            login_uid = self.login_uid
        );
        for (file, source) in &prepared.apache.sources {
            let from = quote(file);
            let dir = quote(parent(file));
            let sha = quote(&source.sha256);
            writeln!(
                action,
                "current={from}\nsafe_dir {dir}\nguard_file {from} {sha} || exit 73"
            )
            .expect("String write");
            if !source.edits.is_empty() {
                let output = format!("{}{file}", prepared.plan.backup_dir);
                let to_dir = quote(parent(&output));
                let to = quote(&output);
                action.push_str(&format!(
                    "mkdir -p -- {to_dir}\ncp -pT -- {from} {to}\nguard_file {to} {sha} || exit 73\n"
                ));
            }
        }
        let manifest_links = prepared
            .plan
            .symlink_changes
            .iter()
            .map(|link| link.link.as_str())
            .collect::<HashSet<_>>();
        for (path, target) in &prepared.observed_links {
            let link = quote(path);
            let containing_dir = quote(parent(path));
            let old = quote(target);
            writeln!(
                action,
                "current={link}\nsafe_dir {containing_dir}\nguard_link {link} {old} || exit 73"
            )
            .expect("String write");
            if manifest_links.contains(path.as_str()) {
                let output = format!("{dir}{path}");
                let to_dir = quote(parent(&output));
                let to = quote(&output);
                action.push_str(&format!("mkdir -p -- {to_dir}\nprintf '%s' {old} > {to}\n"));
            }
        }
        let manifest = serde_json::json!({
            "createdFiles": std::iter::once(&prepared.plan.certificate).chain(&prepared.plan.chain).map(|entry| &entry.path).collect::<Vec<_>>(),
            "createdFolders": prepared.plan.create_folders.iter().map(|entry| &entry.path).collect::<Vec<_>>(),
            "files": prepared.plan.config_changes.iter().map(|change| &change.file).collect::<Vec<_>>(),
            "symlinks": prepared.plan.symlink_changes.iter().map(|link| {
                serde_json::json!({"path": link.link, "oldTarget": link.current_target})
            }).collect::<Vec<_>>(),
        });
        let file = quote(&child_path(dir, "manifest.json"));
        let json = quote(&serde_json::to_string_pretty(&manifest).expect("serializable manifest"));
        let revert = quote(&child_path(dir, "revert.sh"));
        let script = quote(revert_script(prepared, dir).trim_end());
        writeln!(
            action,
            "set -C\nprintf '%s\\n' {script} > {revert}\nchown -- 0:0 {revert}\nchmod -- 0700 {revert}"
        )
        .expect("String write");
        writeln!(action, "printf '%s\\n' {json} > {file}").expect("String write");
        // A failed guard can leave a partial backup. Keep it for inspection and
        // abort before entering the live mutation phase.
        match self
            .run(BACKUP_SCRIPT, action.as_bytes(), self.deadline)
            .await
        {
            Ok(output) if output.exit == Some(0) => Ok(()),
            Ok(output) => Err(step_error(&output, dir)),
            Err(cause) => Err(ui_err(WRITE_FAILED)
                .arg("path", dir)
                .detail(crate::ui_error::log_line(&cause))
                .into()),
        }
    }

    async fn create_folder(&mut self, entry: &Entry) -> Result<(), String> {
        let path = quote(&entry.path);
        let dir = quote(parent(&entry.path));
        let Entry { mode, uid, gid, .. } = entry;
        let action = format!(
            r#"
safe_dir {dir}
[ ! -e {path} ] && [ ! -L {path} ] || exit 74
mkdir -m 700 -- {path} || exit 74
stat -c %d:%i -- {path}
chown -- {uid}:{gid} {path}
chmod -- {mode:05o} {path}
"#
        );
        let output = self.run(&action, &[], self.deadline).await;
        let identity = output
            .as_ref()
            .ok()
            .and_then(|output| std::str::from_utf8(&output.stdout).ok())
            .and_then(|stdout| stdout.trim().split_once(':'))
            .and_then(|(device, inode)| {
                Some((device.parse::<u64>().ok()?, inode.parse::<u64>().ok()?))
            });
        let guard = match identity {
            Some((device, inode)) => {
                format!(r#"[ "$(stat -c %d:%i -- {path})" = {device}:{inode} ]"#)
            }
            None => {
                format!(r#"[ "$(stat -c %u:%g:%a -- {path})" = {uid}:{gid}:{mode:o} ]"#)
            }
        };
        let undo = Undo {
            path: entry.path.clone(),
            script: format!(
                r#"safe_dir {dir}
[ -e {path} ] || [ -L {path} ] || exit 0
[ -d {path} ] && [ ! -L {path} ] || exit 73
{guard} || exit 73
rmdir -- {path}"#
            ),
            restores_reference: false,
        };
        self.record_mutation(output, undo)
    }

    async fn create_file(&mut self, entry: &Entry, pem: &str) -> Result<(), String> {
        let path = quote(&entry.path);
        let dir = quote(parent(&entry.path));
        let sha = quote(&digest(pem));
        let Entry { mode, uid, gid, .. } = entry;
        let action = format!(
            r#"
safe_dir {dir}
[ ! -e {path} ] && [ ! -L {path} ] || exit 74
file_temp {dir}
cat > "$tmp"
guard_file "$tmp" {sha} || exit 73
chown -- {uid}:{gid} "$tmp"
chmod -- {mode:o} "$tmp"
ln -T -- "$tmp" {path} || {{
    [ ! -e {path} ] && [ ! -L {path} ] || exit 74
    exit 1
}}
"#
        );
        let undo = Undo {
            path: entry.path.clone(),
            script: format!(
                "safe_dir {dir}\n[ -e {path} ] || [ -L {path} ] || exit 0\nguard_file {path} {sha} || exit 73\nrm -- {path}"
            ),
            restores_reference: false,
        };
        self.mutate(&action, pem.as_bytes(), undo).await
    }

    async fn replace_config(
        &mut self,
        backup_dir: &str,
        file: &str,
        source: &ConfigSource,
    ) -> Result<(), String> {
        let config = quote(file);
        let dir = quote(parent(file));
        let backup = quote(&format!("{backup_dir}{file}"));
        let new = edited_config(source);
        let before = quote(&source.sha256);
        let after = quote(&digest(&new));
        let action = format!(
            r#"
safe_dir {dir}
guard_file {backup} {before} || exit 73
guard_file {config} {before} || exit 73
file_temp {dir}
cat > "$tmp"
guard_file "$tmp" {after} || exit 73
chown --reference={backup} -- "$tmp"
chmod --reference={backup} -- "$tmp"
guard_file {config} {before} || exit 73
mv -fT -- "$tmp" {config}
"#
        );
        let undo = Undo {
            path: file.to_owned(),
            restores_reference: true,
            script: format!(
                r#"
safe_dir {dir}
guard_file {config} {before} && exit 0
guard_file {backup} {before} || exit 73
guard_file {config} {after} || exit 73
file_temp {dir}
cp -pT -- {backup} "$tmp"
guard_file {config} {after} || exit 73
mv -fT -- "$tmp" {config}
"#
            ),
        };
        self.mutate(&action, new.as_bytes(), undo).await
    }

    async fn replace_link(&mut self, change: &SymlinkChange) -> Result<(), String> {
        let path = quote(&change.link);
        let dir = quote(parent(&change.link));
        let old = quote(&change.current_target);
        let new = quote(&change.new_target);
        let script = |from: &str, to: &str| {
            format!(
                r#"
safe_dir {dir}
guard_link {path} {from} || exit 73
link_temp {dir}
ln -snf -- {to} "$tmp/link"
owner=$(stat -c %u:%g -- {path})
chown -h -- "$owner" "$tmp/link"
guard_link {path} {from} || exit 73
mv -fT -- "$tmp/link" {path}
"#
            )
        };
        let undo = Undo {
            path: change.link.clone(),
            script: format!(
                "safe_dir {dir}\nguard_link {path} {old} && exit 0\n{}",
                script(&new, &old)
            ),
            restores_reference: true,
        };
        self.mutate(&script(&old, &new), &[], undo).await
    }

    async fn apply(&mut self, prepared: &PreparedPlan) -> Result<Configtest, String> {
        let plan = &prepared.plan;
        for entry in &plan.create_folders {
            self.create_folder(entry).await?;
        }
        let mut certificate = prepared.leaf.clone();
        if plan.chain.is_none() || prepared.apache.client_ca_kept {
            certificate.push_str(&prepared.chain);
        }
        self.create_file(&plan.certificate, &certificate).await?;
        self.key_check(&plan.certificate.path, &prepared.key_path)
            .await?;
        if let Some(chain) = &plan.chain {
            self.create_file(chain, &prepared.chain).await?;
        }
        for change in &plan.config_changes {
            self.replace_config(
                &plan.backup_dir,
                &change.file,
                &prepared.apache.sources[&change.file],
            )
            .await?;
        }
        for change in &plan.symlink_changes {
            self.replace_link(change).await?;
        }
        self.configtest(self.deadline, false).await
    }

    async fn configtest(
        &mut self,
        deadline: Instant,
        rollback: bool,
    ) -> Result<Configtest, String> {
        let script = if rollback {
            format!("{UNDO_SCRIPT}\n{CONFIGTEST}")
        } else {
            let backup = quote(&self.backup_dir);
            let installed = quote(&child_path(&self.backup_dir, INSTALLED));
            let installing = quote(&child_path(&self.backup_dir, INSTALLING));
            format!(
                "sh -c {}\n(set -C; : > {installed})\nchown -- 0:0 {installed}\nsync -- {installed} {backup} 2>/dev/null || sync\nif ! rm -f -- {installing} 2>/dev/null; then printf '%s\\n' 'Could not remove the .installing marker'; fi",
                quote(CONFIGTEST)
            )
        };
        let mut output = self.run(&script, &[], deadline).await?;
        // Configtest writes to stderr. On successful install, stdout carries
        // only the marker cleanup warning.
        let warning =
            (!rollback && output.exit == Some(0) && !output.stdout.is_empty()).then(|| {
                command_output(&ExecOutput {
                    stdout: std::mem::take(&mut output.stdout),
                    ..ExecOutput::default()
                })
            });
        let detail = command_output(&output);
        if output.exit != Some(0) {
            return Err(ui_err(CONFIGTEST_FAILED).detail(detail).into());
        }
        Ok(Configtest {
            syntax_ok: true,
            output: detail,
            warning,
        })
    }

    async fn key_check(&mut self, cert: &str, key: &str) -> Result<(), String> {
        let cert = quote(cert);
        let key_dir = quote(parent(key));
        let key = quote(key);
        let allowed = super::super::OPENSSL_PATHS.join("|");
        let action = format!(
            r#"
PATH=/usr/bin:/bin:/usr/local/bin
openssl=$(command -v openssl) || exit 1
case "$openssl" in {allowed}) ;; *) exit 1;; esac
safe_dir {key_dir}
[ -f {key} ] && [ ! -L {key} ] || exit 1
cert_pub=$("$openssl" x509 -noout -pubkey -in {cert} 2>/dev/null) || exit 1
key_pub=$("$openssl" pkey -pubout -in {key} </dev/null 2>/dev/null) || exit 1
[ -n "$cert_pub" ] && [ -n "$key_pub" ] || exit 1
cert_hash=$(printf '%s\n' "$cert_pub" | sha256sum)
key_hash=$(printf '%s\n' "$key_pub" | sha256sum)
[ "$cert_hash" = "$key_hash" ]
"#
        );
        let output = self.run(&action, &[], self.deadline).await?;
        if output.exit != Some(0) {
            return Err(error(KEY_MISMATCH));
        }
        Ok(())
    }

    async fn rollback(&mut self, cause: String, backup_dir: &str) -> String {
        self.rollback_until(cause, backup_dir, Instant::now() + budget(self.undo.len()))
            .await
    }

    async fn rollback_until(
        &mut self,
        cause: String,
        backup_dir: &str,
        deadline: Instant,
    ) -> String {
        let mut undone = Vec::new();
        let mut remaining = Vec::new();
        let mut details = vec![crate::ui_error::log_line(&cause)];
        let mut keep_material = false;
        while let Some(undo) = self.undo.pop() {
            if keep_material && !undo.restores_reference {
                remaining.push(undo.path);
                continue;
            }
            let failure = match self
                .run(&format!("{UNDO_SCRIPT}\n{}", undo.script), &[], deadline)
                .await
            {
                Ok(output) if output.exit == Some(0) => {
                    undone.push(undo.path);
                    continue;
                }
                Ok(output) => format!("exit {:?}: {}", output.exit, command_output(&output)),
                Err(error) => crate::ui_error::log_line(&error),
            };
            keep_material |= undo.restores_reference;
            details.push(format!("Undo {}: {failure}", undo.path));
            remaining.push(undo.path);
        }
        if remaining.is_empty() {
            if undone.is_empty() {
                return cause;
            }
            let cause = crate::ui_error::UiError::from_wire(&cause)
                .unwrap_or_else(|| ui_err(WRITE_FAILED).detail(crate::ui_error::log_line(&cause)));
            let paths = undone
                .iter()
                .map(|path| format!("Undone {}", crate::certs::view::escape_ui(path)))
                .collect::<Vec<_>>()
                .join("\n");
            let mut detail = String::new();
            if let Some(output) = cause.detail.as_deref().filter(|output| !output.is_empty()) {
                let output = crate::certs::view::escape_ui_multiline(output);
                let budget = DETAIL_LIMIT.saturating_sub(paths.chars().count() + 1);
                if budget > 0 {
                    detail.extend(output.chars().take(budget));
                    detail.push('\n');
                }
            }
            detail.extend(paths.chars().take(DETAIL_LIMIT));
            return cause
                .arg("undone", undone.len().to_string())
                .detail(detail)
                .into();
        }
        let configtest = self.configtest(Instant::now() + PHASE, true).await;
        let result = match configtest {
            Ok(test) => format!("syntax ok: {}", test.output),
            Err(error) => crate::ui_error::log_line(&error),
        };
        details.push(format!("Configtest after rollback: {result}"));
        ui_err(ROLLBACK_INCOMPLETE)
            .arg("cause", code_of(&cause).unwrap_or(WRITE_FAILED))
            .arg("paths", remaining.join(", "))
            .arg("backupDir", backup_dir)
            .detail(details.join("\n"))
            .into()
    }
}

pub(super) fn deadline_command(seconds: u64, script: &str) -> String {
    // Keep a server-side deadline even if the SSH session disappears. The fallback
    // puts the script and its descendants in their own session for group termination.
    format!(
        r#"
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
if command -v timeout >/dev/null 2>&1; then
    timeout -k 2 {seconds} sh -c {script}
    status=$?
    [ "$status" -ne 124 ] && [ "$status" -lt 128 ] || exit 75
    exit "$status"
fi
command -v setsid >/dev/null 2>&1 || exit 78
exec 8<&0
setsid sh -c {script} <&8 &
worker=$!
(sleep {seconds} & timer=$!; trap 'kill "$timer" 2>/dev/null; exit' TERM; wait "$timer"
 trap '' TERM
 if kill -TERM "-$worker" 2>/dev/null; then
     sleep 2
     kill -KILL "-$worker" 2>/dev/null || :
 fi
 exit 75) </dev/null >/dev/null 2>&1 &
watchdog=$!
wait "$worker"
status=$?
kill "$watchdog" 2>/dev/null || :
wait "$watchdog" 2>/dev/null
watchdog_status=$?
[ "$watchdog_status" -ne 75 ] && [ "$status" -lt 128 ] || exit 75
exit "$status"
"#
    )
}

fn revert_commands(plan: &InstallPlan) -> Vec<String> {
    vec![
        "# Check installed config checksums and link targets, then restore the backups.".to_owned(),
        "# Run Apache configtest and reload the running server via systemd or SIGUSR1.".to_owned(),
        "# New certificate files can be removed later.".to_owned(),
        format!(
            "sudo sh {}",
            quote(&child_path(&plan.backup_dir, "revert.sh"))
        ),
    ]
}

fn revert_script(prepared: &PreparedPlan, dir: &str) -> String {
    let backup_dir = quote(dir);
    let mut script = format!(
        r#"#!/bin/sh
# To override changed-state checks, run with FORCE=1 (sudo env FORCE=1 sh ...).
# Config symlinks are always refused. New certificate files are kept.
login_uid={}
{HEADER}
safe_dir {backup_dir}
exec 9< {backup_dir}
flock -w 8 -E 75 9
if [ -e {backup_dir}/.rollback ] ||
    {{ [ -e {backup_dir}/{INSTALLING} ] && [ ! -e {backup_dir}/{INSTALLED} ]; }}; then
    printf '%s\n' 'Backup is from an unfinished or rolled-back install' >&2
    exit 1
fi

changed() {{
    printf '%s changed since install\n' "$1" >&2
    exit 1
}}
check_config() {{
    safe_dir "${{1%/*}}"
    safe_dir "${{2%/*}}"
    [ ! -L "$1" ] && {{ [ ! -e "$1" ] || [ -f "$1" ]; }} || changed "$1"
    guard_file "$2" "$3" || {{ printf '%s: invalid backup\n' "$2" >&2; exit 1; }}
    guard_file "$1" "$3" || guard_file "$1" "$4" || [ "${{FORCE:-}}" = 1 ] || changed "$1"
}}
restore_config() {{
    check_config "$@"
    guard_file "$1" "$3" && return 0
    tmp="$1.werkterm-revert"
    (set -C; : > "$tmp") || exit 1
    trap 'rm -f -- "$tmp" || :' EXIT
    trap 'exit 1' HUP INT TERM
    cp -pT --remove-destination -- "$2" "$tmp"
    check_config "$@"
    mv -fT -- "$tmp" "$1"
    trap - EXIT HUP INT TERM
}}
check_link() {{
    safe_dir "${{1%/*}}"
    guard_link "$1" "$2" || guard_link "$1" "$3" || [ "${{FORCE:-}}" = 1 ] || changed "$1"
}}
restore_link() {{
    check_link "$@"
    guard_link "$1" "$2" && return 0
    link_temp "${{1%/*}}"
    ln -s -- "$2" "$tmp/link"
    if [ -L "$1" ]; then
        owner=$(stat -c %u:%g -- "$1")
        chown -h -- "$owner" "$tmp/link"
    fi
    check_link "$@"
    mv -fT -- "$tmp/link" "$1"
    rmdir -- "$tmp"
    trap - EXIT HUP INT TERM
}}
"#,
        prepared.login_uid
    );
    let mut restore = String::new();
    for change in &prepared.plan.config_changes {
        let file = &change.file;
        let source = &prepared.apache.sources[file];
        let args = format!(
            "{} {} {} {}",
            quote(file),
            quote(&format!("{dir}{file}")),
            quote(&source.sha256),
            quote(&digest(edited_config(source))),
        );
        writeln!(script, "check_config {args}").expect("String write");
        writeln!(restore, "restore_config {args}").expect("String write");
    }
    for link in &prepared.plan.symlink_changes {
        let args = format!(
            "{} {} {}",
            quote(&link.link),
            quote(&link.current_target),
            quote(&link.new_target)
        );
        writeln!(script, "check_link {args}").expect("String write");
        writeln!(restore, "restore_link {args}").expect("String write");
    }
    script.push_str(&restore);
    let reload = quote(&format!(
        "sh -c {} || exit 81\n{}",
        quote(CONFIGTEST),
        super::reload::RELOAD_APACHE
    ));
    script.push_str(&deadline_command(PHASE.as_secs() - 5, &reload));
    script
}

fn edited_config(source: &ConfigSource) -> String {
    apply_edits(
        &source.content,
        &source.edits.values().cloned().collect::<Vec<_>>(),
    )
}

fn step_error(output: &ExecOutput, path: &str) -> String {
    let code = match output.exit {
        Some(73) => CHANGED,
        Some(74) => EXISTS,
        Some(78) => UNSAFE,
        _ => WRITE_FAILED,
    };
    let cause = ui_err(code).arg("path", path);
    let detail = command_output(output);
    if detail.is_empty() {
        cause.into()
    } else {
        cause.detail(detail).into()
    }
}

pub(super) fn command_output(output: &ExecOutput) -> String {
    let output = [&output.stdout[..], &output.stderr[..]].concat();
    crate::certs::view::escape_ui_multiline(String::from_utf8_lossy(&output).trim())
        .chars()
        .take(DETAIL_LIMIT)
        .collect()
}

pub(super) async fn install<'a>(
    remote: &'a mut impl RemoteWrite,
    password: &'a PasswordSource<'a>,
    status: &'a mut SudoStatus,
    mut prepared: PreparedPlan,
    expected_backup_dir: &str,
) -> Result<InstallResult, String> {
    let dir = parse_backup_dir(expected_backup_dir).ok_or_else(|| error(CHANGED))?;
    prepared.plan.backup_dir = dir;
    let plan = &prepared.plan;
    let revert_commands = revert_commands(plan);
    let steps =
        plan.create_folders.len() + plan.config_changes.len() + plan.symlink_changes.len() + 5;
    let mut transaction = Transaction {
        remote,
        password,
        status,
        login_uid: prepared.login_uid,
        deadline: Instant::now() + budget(steps),
        undo: Vec::new(),
        backup_dir: plan.backup_dir.clone(),
    };
    transaction.backup(&prepared, &plan.backup_dir).await?;
    let configtest = match transaction.apply(&prepared).await {
        Ok(configtest) => configtest,
        Err(cause) => return Err(transaction.rollback(cause, &plan.backup_dir).await),
    };
    Ok(InstallResult {
        backup_dir: plan.backup_dir.clone(),
        certificate_path: plan.certificate.path.clone(),
        chain_path: plan.chain.as_ref().map(|entry| entry.path.clone()),
        changed_files: plan
            .config_changes
            .iter()
            .map(|change| change.file.clone())
            .collect(),
        changed_links: plan
            .symlink_changes
            .iter()
            .map(|change| change.link.clone())
            .collect(),
        configtest,
        key_check: KeyCheck { ok: true },
        revert_commands,
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
