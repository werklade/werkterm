use super::*;
use crate::{
    certs::server::{ExecOutput, tests::FakeRemote},
    ui_error::code_of,
};
use std::{
    fs::{self, File},
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

const DIR: &str = "/var/backups/werkterm/20261206-120000";
const PID_FILES: &str = "/var/run/apache2/apache2.pid /run/apache2/apache2.pid /run/httpd/httpd.pid /var/run/httpd/httpd.pid";
const CONFIGTEST_FAILED: &str = "SERVER_CERTS_RELOAD_CONFIGTEST_FAILED";
const NOT_RUNNING: &str = "SERVER_CERTS_RELOAD_NOT_RUNNING";

fn executable(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn reload_runs_configtest_and_checks_apache_before_and_after() {
    for (scenario, expected, calls) in [
        (
            "systemctl",
            Ok("systemctl"),
            "configtest\nis-active\nshow\nreload\nis-active\nis-active\nis-active\nis-active\nis-active\nshow\n",
        ),
        (
            "httpd",
            Ok("systemctl"),
            "configtest\nis-active\nis-active\nshow\nreload\nis-active\nis-active\nis-active\nis-active\nis-active\nshow\n",
        ),
        ("usr1", Ok("graceful"), "configtest\n-USR1\n"),
        ("pid-reused", Err(FAILED), "configtest\n-USR1\n"),
        ("no-master", Err(NOT_RUNNING), "configtest\n"),
        ("foreign-pid", Err(NOT_RUNNING), "configtest\n"),
        ("symlink-pidfile", Err(NOT_RUNNING), "configtest\n"),
        ("oversize-pidfile", Err(NOT_RUNNING), "configtest\n"),
        (
            "inactive",
            Err(NOT_RUNNING),
            "configtest\nis-active\nis-active\n",
        ),
        ("bad-config", Err(CONFIGTEST_FAILED), "configtest\n"),
        (
            "stopped-after",
            Err(FAILED),
            "configtest\nis-active\nshow\nreload\nis-active\nstatus\n",
        ),
        (
            "changed-pid",
            Err(FAILED),
            "configtest\nis-active\nshow\nreload\nis-active\nis-active\nis-active\nis-active\nis-active\nshow\nstatus\n",
        ),
        ("no-manifest", Err(NO_INSTALL), ""),
        ("foreign", Err(NO_INSTALL), ""),
        ("invalid-manifest", Err(NO_INSTALL), ""),
        ("symlink-manifest", Err(NO_INSTALL), ""),
        ("installing", Err(NO_INSTALL), ""),
        ("installed", Ok("graceful"), "configtest\n-USR1\n"),
        ("rollback", Err(NO_INSTALL), ""),
        ("busy", Err("SERVER_CERTS_RELOAD_BUSY"), ""),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let root = base.join("backups");
        let dir = base.join("backups/werkterm/20261206-120000");
        let log = base.join("calls");
        fs::write(&log, "").unwrap();
        fs::create_dir_all(&dir).unwrap();
        if scenario != "no-manifest" {
            let manifest = dir.join("manifest.json");
            match scenario {
                "symlink-manifest" => symlink(&log, manifest).unwrap(),
                "foreign" => fs::write(manifest, r#"{"files":[],"symlinks":[]}"#).unwrap(),
                "invalid-manifest" => fs::write(
                    manifest,
                    "{\n  \"createdFiles\": [\n    \"/cert.pem\"\n  ],\n  \"createdFolders\": [],\n  \"files\": [],\n  \"symlinks\": [42]\n}\n",
                )
                .unwrap(),
                _ => fs::write(
                    manifest,
                    serde_json::to_string_pretty(&serde_json::json!({
                        "createdFiles": ["/cert.pem"],
                        "createdFolders": [],
                        "files": ["/apache/site\".conf", "/apache/other.conf"],
                        "symlinks": [{"path": "/cert", "oldTarget": "../old\\cert.pem"}]
                    }))
                    .unwrap(),
                )
                .unwrap(),
            }
        }
        let lock = File::open(&dir).unwrap();
        if scenario == "busy" {
            lock.lock().unwrap();
        }
        if matches!(scenario, "installing" | "installed" | "rollback") {
            fs::write(dir.join(INSTALLING), "").unwrap();
        }
        if matches!(scenario, "installed" | "rollback") {
            fs::write(dir.join(INSTALLED), "").unwrap();
        }
        if scenario == "rollback" {
            fs::write(dir.join(".rollback"), "").unwrap();
        }
        let bin = base.join("bin");
        fs::create_dir(&bin).unwrap();
        for utility in ["sh", "flock", "timeout", "head", "awk", "realpath"] {
            symlink(format!("/usr/bin/{utility}"), bin.join(utility)).unwrap();
        }
        executable(&bin.join("id"), "printf '0\n'");
        executable(
            &bin.join("stat"),
            r#"case "$2" in
    %u) printf '0\n' ;;
    %a) if [ "$4" = /tmp ]; then printf '755\n'; else exec /usr/bin/stat "$@"; fi ;;
    *) exec /usr/bin/stat "$@" ;;
esac"#,
        );
        executable(&bin.join("sleep"), "exit 0");
        executable(
            &bin.join(if scenario == "usr1" {
                "apachectl"
            } else {
                "apache2ctl"
            }),
            r#"
[ "$(umask)" = 0022 ] || exit 99
case "$1" in
    -S)
        if [ "$SCENARIO" = usr1 ]; then
            printf 'PidFile: "%s"\n' "$PIDFILE" >&2
        fi ;;
    configtest)
        printf '%s\n' "$1" >> "$CALLS"
        if [ "$SCENARIO" = bad-config ]; then
            printf '%s\n' "Invalid configuration" >&2
            exit 1
        fi
        printf '%s\n' "Syntax OK" >&2 ;;
    *) exit 99 ;;
esac
"#,
        );
        let pid = std::process::id();
        let proc = base.join("proc");
        fs::create_dir_all(proc.join(pid.to_string())).unwrap();
        fs::write(
            proc.join(format!("{pid}/comm")),
            if scenario == "foreign-pid" {
                "other\n"
            } else {
                "apache2\n"
            },
        )
        .unwrap();
        let proc_stat = proc.join(format!("{pid}/stat"));
        fs::write(
            &proc_stat,
            format!("{pid} (apache2) S {} 42\n", "0 ".repeat(18)),
        )
        .unwrap();
        let pidfile = base.join("apache.pid");
        match scenario {
            "no-master" => fs::write(pidfile, "2147483647\n").unwrap(),
            "oversize-pidfile" => {
                fs::write(pidfile, format!("{pid}\n\n\n\n\n\n\n\n\n\n\n")).unwrap()
            }
            "symlink-pidfile" => {
                let real = base.join("real.pid");
                fs::write(&real, format!("{pid}\n")).unwrap();
                symlink(real, pidfile).unwrap();
            }
            _ => fs::write(pidfile, format!("{pid}\n")).unwrap(),
        }
        let systemd = base.join("systemd");
        if matches!(
            scenario,
            "systemctl" | "httpd" | "inactive" | "stopped-after" | "changed-pid"
        ) {
            fs::create_dir(&systemd).unwrap();
        }
        executable(
            &bin.join("systemctl"),
            r#"
printf '%s\n' "$1" >> "$CALLS"
unit=apache2
[ "$SCENARIO" != httpd ] || unit=httpd
case "$*" in
    "is-active --quiet $unit") [ "$SCENARIO" != inactive ] && [ ! -e "$MARKER" ] ;;
    "show --property=MainPID --value $unit")
        if [ "$SCENARIO" = changed-pid ] && [ -e "$MARKER.pid" ]; then
            printf '%s\n' 124
        else
            printf '%s\n' 123
        fi ;;
    "reload $unit")
        : > "$MARKER.pid"
        if [ "$SCENARIO" = stopped-after ]; then : > "$MARKER"; fi ;;
    "status $unit --no-pager -n 20") printf '%s\n' 'Apache status'; exit 3 ;;
    *) exit 99 ;;
esac
"#,
        );
        let mut remote = FakeRemote::default();
        let mut count = 0;
        let base = base.to_owned();
        let exec_log = log.clone();
        remote.install_exec = Some(Box::new(move |command, stdin| {
            assert!(stdin.is_empty());
            count += 1;
            assert_eq!(count, 1);
            let command = command
                .replace(
                    "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
                    &format!("PATH={}", quote(bin.to_str().unwrap())),
                )
                .replace("/var/backups", root.to_str().unwrap())
                .replace(
                    "for parent in /var ",
                    &format!("for parent in {} ", base.display()),
                )
                .replace(
                    PID_FILES,
                    base.join(if scenario == "usr1" {
                        "missing.pid"
                    } else {
                        "apache.pid"
                    })
                    .to_str()
                    .unwrap(),
                )
                .replace("/proc/$pid", &format!("{}/$pid", proc.display()))
                .replace("/run/systemd/system", systemd.to_str().unwrap())
                .replace("flock -w 8", "flock -w 0")
                .replace(
                    "valid_pid() {",
                    &format!(
                        r#"
kill() {{
    if [ "$1" = -USR1 ]; then
        [ "$2" = {pid} ] || exit 99
        printf "%s\n" "$1" >> "$CALLS"
        if [ "$SCENARIO" = pid-reused ]; then
            printf "%s\n" "{pid} (apache2) S {fields} 43" > "$PROC_STAT"
        fi
    else
        command kill "$@"
    fi
}}
valid_pid() {{"#,
                        fields = "0 ".repeat(18)
                    ),
                );
            let output = Command::new("/bin/sh")
                .args(["-c", &command])
                .env("CALLS", &exec_log)
                .env("SCENARIO", scenario)
                .env("MARKER", base.join("stopped"))
                .env("PIDFILE", base.join("apache.pid"))
                .env("PROC_STAT", &proc_stat)
                .output()
                .unwrap();
            Ok(ExecOutput {
                stdout: output.stdout,
                stderr: output.stderr,
                exit: output.status.code().map(|code| code as u32),
            })
        }));
        let result = reload(
            &mut remote,
            &|| Box::pin(async { Ok(None) }),
            &mut SudoStatus::Nopasswd,
            &validate_backup_dir(DIR).unwrap(),
        )
        .await;
        match expected {
            Ok(method) => {
                let result = result.unwrap_or_else(|error| panic!("{scenario}: {error}"));
                assert_eq!(result.method, method);
                assert!(result.active);
                assert!(result.configtest.syntax_ok);
                assert_eq!(result.configtest.output, "Syntax OK");
            }
            Err(code) => {
                let error = result.unwrap_err();
                assert_eq!(code_of(&error), Some(code), "{scenario}: {error}");
                if scenario == "stopped-after" {
                    assert!(error.contains("Apache status"));
                }
                if scenario == "changed-pid" {
                    assert!(error.contains("Apache MainPID changed"));
                }
                if scenario == "bad-config" {
                    assert!(error.contains("Invalid configuration"));
                }
            }
        }
        assert_eq!(fs::read_to_string(log).unwrap(), calls, "{scenario}");
    }
}

#[test]
fn rejects_invalid_backup_paths() {
    for dir in [
        "/tmp/20261206-120000",
        "/var/backups/werkterm/../20261206-120000",
        "/var/backups/werkterm/20261206-120000/",
        "/var/backups/werkterm/20260230-120000",
        "/var/backups/werkterm/20261206-120000' ; false",
    ] {
        assert_eq!(validate_backup_dir(dir).unwrap_err(), NO_INSTALL);
    }
}

#[test]
fn apache_reload_candidates_are_ordered() {
    let script = script(DIR);
    assert!(script.contains("for candidate in apache2 httpd; do"));
    assert!(script.contains(&format!(
        "for candidate in \"$configured_pidfile\" {PID_FILES}; do"
    )));
}

#[test]
fn apache_pidfile_requires_an_absolute_path_without_quotes_or_control_characters() {
    let temp = tempfile::tempdir().unwrap();
    symlink("/usr/bin/awk", temp.path().join("awk")).unwrap();
    executable(
        &temp.path().join("httpd"),
        r#"[ "$1" = -S ] && printf '%s\n' "$DUMP" >&2"#,
    );
    let parser = RELOAD_APACHE.split_once("valid_pid()").unwrap().0;
    for (dump, expected) in [
        (
            "PidFile: \"/run/httpd/httpd.pid\"",
            "/run/httpd/httpd.pid\n",
        ),
        ("PidFile: \"run/httpd/httpd.pid\"", ""),
        ("PidFile: \"/run/httpd/a\"b.pid\"", ""),
        ("PidFile: \"/run/httpd/a'b.pid\"", ""),
        ("PidFile: \"/run/httpd/a\tb.pid\"", ""),
        ("PidFile: \"/run/httpd/a\rb.pid\"", ""),
        ("PidFile: \"/run/httpd/a\nb.pid\"", ""),
    ] {
        let output = Command::new("/bin/sh")
            .args(["-c", &format!("{parser}\napache_pidfile")])
            .env("PATH", temp.path())
            .env("DUMP", dump)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, expected.as_bytes(), "{dump:?}");
    }
}
