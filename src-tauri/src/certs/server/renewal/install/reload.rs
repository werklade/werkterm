use super::{
    BACKUP_ROOT, Configtest, PHASE, SudoStatus, error, exec, parse_backup_dir, quote,
    transaction::{CONFIGTEST, INSTALLED, INSTALLING, command_output, deadline_command},
};
use crate::{
    certs::server::{exec::PasswordSource, write::RemoteWrite},
    ui_error::ui_err,
};
use serde::Serialize;

const NO_INSTALL: &str = "SERVER_CERTS_RELOAD_NO_INSTALL";
const FAILED: &str = "SERVER_CERTS_RELOAD_FAILED";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReloadResult {
    method: &'static str,
    configtest: Configtest,
    active: bool,
}

pub(in crate::certs::server) fn validate_backup_dir(path: &str) -> Result<String, String> {
    parse_backup_dir(path).ok_or_else(|| error(NO_INSTALL))
}

// Match the canonical pretty-printed JSON written by the backup script.
const VALIDATE_MANIFEST: &str = r#"
awk '
function next_line() { if (getline != 1) exit 1 }
function paths(name, required, closing,    count) {
    next_line()
    if (!required && $0 == "  \"" name "\": [],") return
    if ($0 != "  \"" name "\": [") exit 1
    do {
        next_line()
        if ($0 !~ ("^    \"/" json_char "+\",?$")) exit 1
        count++
    } while (/,$/)
    next_line()
    if ($0 != closing || (required && count > 2)) exit 1
}
BEGIN {
    json_char = "([^\"\\\\[:cntrl:]]|\\\\([\"\\\\/bfnrt]|u[[:xdigit:]][[:xdigit:]][[:xdigit:]][[:xdigit:]]))"
    next_line()
    if ($0 != "{") exit 1
    paths("createdFiles", 1, "  ],")
    paths("createdFolders", 0, "  ],")
    paths("files", 0, "  ],")
    next_line()
    if ($0 != "  \"symlinks\": []") {
        if ($0 != "  \"symlinks\": [") exit 1
        do {
            next_line()
            if ($0 != "    {") exit 1
            next_line()
            if ($0 !~ ("^      \"oldTarget\": \"" json_char "+\",$")) exit 1
            next_line()
            if ($0 !~ ("^      \"path\": \"/" json_char "+\"$")) exit 1
            next_line()
            if ($0 != "    }" && $0 != "    },") exit 1
        } while (/,$/)
        next_line()
        if ($0 != "  ]") exit 1
    }
    next_line()
    if ($0 != "}" || getline != 0) exit 1
    exit 0
}' "$manifest" || exit 80
"#;

pub(super) const RELOAD_APACHE: &str = r#"
apache_pidfile() {
    for control in apache2ctl apachectl httpd; do
        command -v "$control" >/dev/null 2>&1 || continue
        "$control" -S 2>&1 | LC_ALL=C awk '
            /^PidFile: "\/[^"\047[:cntrl:]]*"$/ { print substr($0, 11, length($0) - 11); exit }
        '
        return
    done
}

valid_pid() {
    case "$1" in ''|0*|*[!0-9]*) return 1;; esac
    [ "${#1}" -le 10 ] && [ "$1" -le 2147483647 ]
}

read_pid() {
    # Resolve /var/run, then check the directory chain before opening the file.
    pid_parent=${1%/*}
    pid_dir=$(realpath -e -- "${pid_parent:-/}" 2>/dev/null) || return 1
    pidfile="$pid_dir/${1##*/}"
    while [ "$pid_dir" != / ] && [ -n "$pid_dir" ]; do
        [ -d "$pid_dir" ] && [ ! -L "$pid_dir" ] &&
            [ "$(stat -c %u -- "$pid_dir")" = 0 ] || return 1
        mode=$(stat -c %a -- "$pid_dir") || return 1
        [ "$((0$mode & 022))" = 0 ] || return 1
        pid_dir=${pid_dir%/*}
    done
    [ -f "$pidfile" ] && [ ! -L "$pidfile" ] &&
        [ "$(stat -c %u -- "$pidfile")" = 0 ] || return 1
    mode=$(stat -c %a -- "$pidfile") || return 1
    [ "$((0$mode & 022))" = 0 ] || return 1
    size=$(stat -c %s -- "$pidfile") || return 1
    [ "$size" -gt 0 ] && [ "$size" -le 11 ] || return 1
    pid=$(head -c 12 -- "$pidfile" | awk 'NR == 1 && /^[1-9][0-9]*$/ { pid=$0 } END { if (NR != 1 || pid == "") exit 1; print pid }') || return 1
    valid_pid "$pid"
}

apache_alive() {
    kill -0 "$pid" 2>/dev/null || return 1
    read -r process 2>/dev/null < "/proc/$pid/comm" || return 1
    case "$process" in apache2|httpd) ;; *) return 1;; esac
    read -r proc_stat 2>/dev/null < "/proc/$pid/stat" || return 1
    case "$proc_stat" in "$pid ($process) "*) ;; *) return 1;; esac
    # After removing pid and comm, state is field 1 and starttime is field 20.
    set -- ${proc_stat#*) }
    case "${1:-}" in ''|Z|X|x) return 1;; esac
    [ -n "${20:-}" ] && [ "${started:-${20}}" = "${20}" ] || return 1
    started=${20}
}

systemd_status() {
    systemctl status "$1" --no-pager -n 20 2>&1 | head -c 8192
    exit 83
}

if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    unit=
    for candidate in apache2 httpd; do
        if systemctl is-active --quiet "$candidate"; then
            unit=$candidate
            break
        fi
    done
    [ -n "$unit" ] || exit 82
    pid=$(systemctl show --property=MainPID --value "$unit") && valid_pid "$pid" || systemd_status "$unit"
    printf '%s\n' systemctl
    systemctl reload "$unit" 2>&1 || systemd_status "$unit"
    for poll in 1 2 3 4 5; do
        sleep 1 && systemctl is-active --quiet "$unit" || systemd_status "$unit"
    done
    [ "$(systemctl show --property=MainPID --value "$unit")" = "$pid" ] || {
        printf '%s\n' 'Apache MainPID changed after reload'
        systemd_status "$unit"
    }
    exit 0
fi

configured_pidfile=$(apache_pidfile) || configured_pidfile=
for candidate in "$configured_pidfile" /var/run/apache2/apache2.pid /run/apache2/apache2.pid /run/httpd/httpd.pid /var/run/httpd/httpd.pid; do
    [ -n "$candidate" ] || continue
    started=
    read_pid "$candidate" && apache_alive || continue
    printf '%s\n' graceful
    kill -USR1 "$pid" || exit 83
    for poll in 1 2 3 4 5; do
        sleep 1 && apache_alive || {
            printf '%s\n' 'Apache master exited or changed after reload'
            exit 83
        }
    done
    exit 0
done
printf '%s\n' 'No running Apache master found in the Apache pidfiles' >&2
exit 82
"#;

fn script(dir: &str) -> String {
    let dir = quote(dir);
    let root = quote(BACKUP_ROOT);
    let configtest = quote(CONFIGTEST);
    format!(
        r#"
export LC_ALL=C
[ "$(id -u)" = 0 ] || exit 78
dir={dir}
for parent in /var /var/backups {root} "$dir"; do
    [ -d "$parent" ] && [ ! -L "$parent" ] || exit 80
    [ "$(stat -c %u -- "$parent")" = 0 ] || exit 80
    mode=$(stat -c %a -- "$parent") || exit 80
    [ "$((0$mode & 022))" = 0 ] || exit 80
done
exec 9< "$dir"
flock -w 8 -E 84 9
case "$?" in 0) ;; 84) exit 84;; *) exit 83;; esac
manifest="$dir/manifest.json"
[ -f "$manifest" ] && [ ! -L "$manifest" ] && [ -s "$manifest" ] &&
    [ "$(stat -c %u -- "$manifest")" = 0 ] &&
    [ ! -e "$dir/.rollback" ] &&
    {{ [ ! -e "$dir/{INSTALLING}" ] || [ -e "$dir/{INSTALLED}" ]; }} || exit 80
{VALIDATE_MANIFEST}
sh -c {configtest} >&2 || exit 81
{RELOAD_APACHE}
"#
    )
}

pub(in crate::certs::server) async fn reload<'a>(
    remote: &mut impl RemoteWrite,
    password: &PasswordSource<'a>,
    status: &mut SudoStatus,
    backup_dir: &str,
) -> Result<ReloadResult, String> {
    let command = deadline_command(PHASE.as_secs() - 5, &quote(&script(backup_dir)));
    let mut output = exec(remote, Some(password), status, &command, &[], 64 * 1024).await?;
    let method = if output.stdout.starts_with(b"systemctl\n") {
        Some("systemctl")
    } else if output.stdout.starts_with(b"graceful\n") {
        Some("graceful")
    } else {
        None
    };
    if let Some(method) = method {
        if output.exit == Some(0) {
            output.stdout.clear();
            return Ok(ReloadResult {
                method,
                configtest: Configtest {
                    syntax_ok: true,
                    warning: None,
                    output: command_output(&output),
                },
                active: true,
            });
        }
        output.stdout.drain(..method.len() + 1);
    }
    let code = match output.exit {
        Some(80) => NO_INSTALL,
        Some(81) => "SERVER_CERTS_RELOAD_CONFIGTEST_FAILED",
        Some(84) => "SERVER_CERTS_RELOAD_BUSY",
        Some(82) => "SERVER_CERTS_RELOAD_NOT_RUNNING",
        _ => FAILED,
    };
    Err(ui_err(code).detail(command_output(&output)).into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
