use super::*;
use crate::certs::server::tests::FakeRemote;
use std::{
    fs,
    io::Write as _,
    os::unix::{
        fs::{MetadataExt, PermissionsExt, symlink},
        process::ExitStatusExt,
    },
    process::{Command, Stdio},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Success,
    MarkerCleanupFailure,
    ConfigtestFailure,
    KeyMismatch,
    RollbackTimeout,
    UncertainWrite,
    FailedRestore,
    MkdirRace,
    UncertainFolder,
    BackupFailure,
}

async fn exercise(scenario: Scenario) {
    let uncertain = matches!(scenario, Scenario::UncertainWrite | Scenario::FailedRestore);
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let metadata = fs::metadata(base).unwrap();
    let (uid, gid) = (metadata.uid(), metadata.gid());
    let ancestor_uid = fs::metadata(base.parent().unwrap()).unwrap().uid();
    let base = base.to_str().unwrap();
    let fake_backups = format!("{base}/backups");
    let work = format!("{base}/site's certificate files");
    fs::create_dir(&work).unwrap();
    let file = format!("{work}/apache site.conf");
    let second = format!("{work}/second.conf");
    let link = format!("{work}/live cert");
    let folder = format!("{work}/new period");
    let crt = format!("{folder}/new cert.pem");
    let chain = format!("{folder}/new chain.pem");
    let before = "  SSLCertificateFile \"live cert\" # comment\r\n\r\n";
    let after = "  SSLCertificateFile \"new path\" # comment\r\n\r\n";
    let old_target = "old period/site's cert.pem";
    let new_target = "new period/new cert.pem";
    let backup_dir = "/var/backups/werkterm/20261206-120000";
    let key_path = format!("{work}/new key.pem");
    let keys = rcgen::KeyPair::generate().unwrap();
    let leaf_pem = rcgen::CertificateParams::new(vec!["test.example".into()])
        .unwrap()
        .self_signed(&keys)
        .unwrap()
        .pem();
    let private = if scenario == Scenario::KeyMismatch {
        rcgen::KeyPair::generate().unwrap().serialize_pem()
    } else {
        keys.serialize_pem()
    };
    fs::write(&key_path, private).unwrap();
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
    let expected_pem = leaf_pem.clone();
    let chain_pem = "test chain payload\n";
    fs::write(&file, before).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(old_target, &link).unwrap();
    let edits = [Edit {
        line: 1,
        vhost: "test:443".into(),
        directive: "SSLCertificateFile".into(),
        before: before.lines().next().unwrap().into(),
        after: Some(after.lines().next().unwrap().into()),
    }];
    let sha256 = digest(before);
    let links = [SymlinkChange {
        link: link.clone(),
        current_target: old_target.into(),
        new_target: new_target.into(),
    }];
    let entry = |path: &str, mode| Entry {
        path: path.into(),
        mode,
        uid,
        gid,
    };
    let mut prepared = PreparedPlan {
        plan: InstallPlan {
            check_targets: Vec::new(),
            certificate: entry(&crt, 0o644),
            chain: Some(entry(&chain, 0o640)),
            create_folders: vec![entry(&folder, 0o750)],
            config_changes: vec![ConfigChange {
                file: file.clone(),
                sha256: sha256.clone(),
                edits: edits.to_vec(),
            }],
            symlink_changes: links.to_vec(),
            backup_dir: backup_dir.into(),
            checks: Checks {
                key_matches_certificate: true,
                names_missing: vec![],
                not_yet_valid: false,
                expired: false,
            },
            warnings: vec![],
            sha256: String::new(),
        },
        leaf: leaf_pem,
        chain: chain_pem.into(),
        apache: Apache {
            sources: BTreeMap::from([(
                file.clone(),
                ConfigSource {
                    content: before.into(),
                    sha256,
                    edits: BTreeMap::from([(1, edits[0].clone())]),
                },
            )]),
            ..Apache::default()
        },
        key_path,
        login_uid: uid,
        observed_links: BTreeMap::from([(link.clone(), old_target.into())]),
    };
    if uncertain {
        fs::write(&second, before).unwrap();
        let mut change = prepared.plan.config_changes[0].clone();
        change.file.clone_from(&second);
        prepared.apache.sources.insert(
            second.clone(),
            ConfigSource {
                content: before.into(),
                sha256: change.sha256.clone(),
                edits: BTreeMap::from([(1, edits[0].clone())]),
            },
        );
        prepared.plan.config_changes.push(change);
    }
    if scenario == Scenario::BackupFailure {
        prepared
            .observed_links
            .insert(link.clone(), new_target.into());
    }
    let script_folder = folder.clone();
    let apply_paths = (file.clone(), link.clone(), crt.clone(), chain.clone());
    let script_backups = fake_backups.clone();
    let script_parent = quote(base);
    let fake_bin = format!("{base}/configtest-bin");
    fs::create_dir(&fake_bin).unwrap();
    let ctl = format!("{fake_bin}/apache2ctl");
    fs::write(&ctl, "#!/bin/sh\nprintf '%s\\n' 'Syntax OK' >&2\n").unwrap();
    fs::set_permissions(ctl, fs::Permissions::from_mode(0o700)).unwrap();
    let marker = child_path(
        &backup_dir.replace("/var/backups", &fake_backups),
        INSTALLING,
    );
    let mut remote = FakeRemote::default();
    let mut configtests = 0;
    let mut key_checked = false;
    remote.install_exec = Some(Box::new(move |script, bytes| {
        let backup = script.contains(BACKUP_SCRIPT);
        if scenario == Scenario::BackupFailure {
            assert!(backup, "backup failure must abort before live steps");
        }
        if scenario == Scenario::MkdirRace {
            assert!(
                !script.contains(UNDO_SCRIPT),
                "mkdir race must not enqueue undo"
            );
        }
        let create_folder =
            !backup && !script.contains(UNDO_SCRIPT) && script.contains("mkdir -m 700 --");
        let key_check = script.contains("key_pub=");
        if key_check {
            assert_eq!(fs::read_to_string(&apply_paths.0).unwrap(), before);
            assert_eq!(
                fs::read_link(&apply_paths.1).unwrap().to_str(),
                Some(old_target)
            );
            assert_eq!(fs::read_to_string(&apply_paths.2).unwrap(), expected_pem);
            assert!(!std::path::Path::new(&apply_paths.3).exists());
        }
        if script.contains("mv -fT") || script.contains("configtest") {
            assert!(key_checked);
        }
        if uncertain && script.contains("second.conf") {
            assert_eq!(fs::read_to_string(&apply_paths.0).unwrap(), after);
            if !script.contains(UNDO_SCRIPT) && scenario == Scenario::FailedRestore {
                return Ok(ExecOutput {
                    stderr: b"Uncertain write".to_vec(),
                    exit: Some(75),
                    ..ExecOutput::default()
                });
            }
        }
        if scenario == Scenario::FailedRestore
            && script.contains(UNDO_SCRIPT)
            && script.contains("apache site.conf")
        {
            return Ok(ExecOutput {
                stderr: b"Restore failed".to_vec(),
                exit: Some(1),
                ..ExecOutput::default()
            });
        }
        if script.contains("configtest") {
            assert!(script.contains("umask 022"));
            configtests += 1;
            if configtests == 1 && !uncertain {
                assert_eq!(fs::read_to_string(&apply_paths.0).unwrap(), after);
                assert_eq!(
                    fs::read_link(&apply_paths.1).unwrap().to_str(),
                    Some(new_target)
                );
                assert_eq!(fs::read_to_string(&apply_paths.2).unwrap(), expected_pem);
                assert_eq!(fs::read_to_string(&apply_paths.3).unwrap(), chain_pem);
            }
            let configtest_ok = !matches!(
                scenario,
                Scenario::ConfigtestFailure | Scenario::RollbackTimeout
            );
            if scenario != Scenario::MarkerCleanupFailure {
                return Ok(ExecOutput {
                    stderr: if configtest_ok {
                        b"Syntax OK".to_vec()
                    } else {
                        b"Bad configuration".to_vec()
                    },
                    exit: Some(u32::from(!configtest_ok)),
                    ..ExecOutput::default()
                });
            }
            // A directory at the marker path makes rm -f fail even as root.
            fs::remove_file(&marker).unwrap();
            fs::create_dir(&marker).unwrap();
        }
        // Run the production shell templates inside the fixture. The fake replaces the
        // privilege check, ownership of the backup root, and the system backup prefix.
        let adapt = |script: &str| {
            script
                .replace("/var/backups", &script_backups)
                .replace("safe_dir /var\n", &format!("safe_dir {script_parent}\n"))
                .replace(
                    "stat -c %u -- /var)",
                    &format!("stat -c %u -- {script_parent})"),
                )
                .replace("= 0 ] || exit 78", &format!("= {uid} ] || exit 78"))
                .replace(
                    "[ \"$owner\" = 0 ]",
                    &format!("[ \"$owner\" = {ancestor_uid} ]"),
                )
                .replace("0:0:700", &format!("{uid}:{gid}:700"))
                .replace("chown -- 0:0 ", &format!("chown -- {uid}:{gid} "))
        };
        let mut script = adapt(script);
        if scenario == Scenario::MarkerCleanupFailure && script.contains("configtest") {
            script = script.replace(
                "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
                &format!("PATH={fake_bin}:/usr/sbin:/usr/bin:/sbin:/bin"),
            );
        }
        if scenario == Scenario::MkdirRace && create_folder {
            // The first mkdir represents a competing creator after the existence check.
            script = script.replace(
                "flock -w 8 -E 75 9",
                "flock -w 8 -E 75 9\nmkdir() { command mkdir \"$@\"; command mkdir \"$@\"; }",
            );
        }
        let script = if scenario == Scenario::KeyMismatch {
            script.replace(
                "if command -v timeout >/dev/null 2>&1; then",
                "if false; then",
            )
        } else {
            script
        };
        let adjusted;
        let bytes = if script.contains(BACKUP_SCRIPT) {
            adjusted = adapt(std::str::from_utf8(bytes).unwrap());
            adjusted.as_bytes()
        } else {
            bytes
        };
        let mut process = Command::new("sh")
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        process.stdin.take().unwrap().write_all(bytes).unwrap();
        let process = process.wait_with_output().unwrap();
        assert!(process.status.signal().is_none());
        if scenario == Scenario::UncertainFolder && create_folder {
            assert!(process.status.success());
            // Simulate a missing exit status after stat, with final modes unavailable
            // to the fallback so this exercises the device/inode check.
            fs::set_permissions(&script_folder, fs::Permissions::from_mode(0o700)).unwrap();
            return Ok(ExecOutput {
                stdout: process.stdout,
                ..ExecOutput::default()
            });
        }
        if key_check {
            key_checked = process.status.success();
        }
        if scenario == Scenario::UncertainWrite
            && script.contains("second.conf")
            && !script.contains(UNDO_SCRIPT)
        {
            assert!(process.status.success());
            return Ok(ExecOutput {
                stderr: b"Uncertain write".to_vec(),
                exit: Some(1),
                ..ExecOutput::default()
            });
        }
        Ok(ExecOutput {
            stdout: process.stdout,
            stderr: process.stderr,
            exit: process.status.code().map(|value| value as u32),
        })
    }));
    if scenario == Scenario::BackupFailure {
        let cause = install(
            &mut remote,
            &|| Box::pin(async { Ok(None) }),
            &mut SudoStatus::Nopasswd,
            prepared,
            backup_dir,
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&cause), Some(CHANGED));
        assert!(cause.contains(backup_dir));
        let backup = backup_dir.replace("/var/backups", &fake_backups);
        assert_eq!(
            fs::read_to_string(format!("{backup}{file}")).unwrap(),
            before
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        assert_eq!(fs::read_link(&link).unwrap().to_str(), Some(old_target));
        assert!(!std::path::Path::new(&folder).exists());
        return;
    }
    let mut transaction = Transaction {
        remote: &mut remote,
        password: &|| Box::pin(async { Ok(None) }),
        status: &mut SudoStatus::Nopasswd,
        login_uid: uid,
        deadline: Instant::now() + SCAN_BUDGET,
        undo: Vec::new(),
        backup_dir: backup_dir.into(),
    };
    assert_eq!(
        revert_commands(&prepared.plan).last().unwrap(),
        &format!("sudo sh {}", quote(&child_path(backup_dir, "revert.sh")))
    );
    transaction.backup(&prepared, backup_dir).await.unwrap();
    let configtest = transaction.apply(&prepared).await;
    if matches!(scenario, Scenario::Success | Scenario::MarkerCleanupFailure) {
        let result = configtest.unwrap();
        assert!(result.syntax_ok);
        assert_eq!(result.output, "Syntax OK");
        assert_eq!(
            result.warning.as_deref(),
            (scenario == Scenario::MarkerCleanupFailure)
                .then_some("Could not remove the .installing marker")
        );
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
        assert_eq!(fs::metadata(&chain).unwrap().mode() & 0o777, 0o640);
    } else {
        let cause = configtest.unwrap_err();
        let expected = match scenario {
            Scenario::KeyMismatch => KEY_MISMATCH,
            Scenario::UncertainWrite | Scenario::FailedRestore | Scenario::UncertainFolder => {
                WRITE_FAILED
            }
            Scenario::MkdirRace => EXISTS,
            _ => CONFIGTEST_FAILED,
        };
        assert_eq!(code_of(&cause), Some(expected), "{cause}");
        let answer = if scenario == Scenario::RollbackTimeout {
            transaction
                .rollback_until(cause, backup_dir, Instant::now())
                .await
        } else {
            transaction.rollback(cause, backup_dir).await
        };
        if scenario == Scenario::RollbackTimeout {
            assert_eq!(code_of(&answer), Some(ROLLBACK_INCOMPLETE));
            for path in [&file, &link, &crt, &chain, &folder] {
                assert!(answer.contains(path), "{answer}");
            }
            assert!(answer.contains("Bad configuration"));
            assert!(answer.contains("Configtest after rollback"));
        } else if scenario == Scenario::FailedRestore {
            assert_eq!(code_of(&answer), Some(ROLLBACK_INCOMPLETE));
            for path in [&file, &crt, &chain, &folder] {
                assert!(answer.contains(path), "{answer}");
            }
            let payload: serde_json::Value =
                serde_json::from_str(answer.split_once(": ").unwrap().1).unwrap();
            assert!(!payload["args"]["paths"].as_str().unwrap().contains(&second));
            assert!(answer.contains("Restore failed"));
            assert!(answer.contains("Uncertain write"));
            assert!(answer.contains("Configtest after rollback"));
            assert!(std::path::Path::new(&crt).exists());
            assert!(std::path::Path::new(&chain).exists());
        } else {
            assert_eq!(code_of(&answer), Some(expected));
            assert_eq!(fs::read_to_string(&file).unwrap(), before);
            assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
            assert_eq!(fs::read_link(&link).unwrap().to_str(), Some(old_target));
            assert_eq!(
                std::path::Path::new(&folder).exists(),
                scenario == Scenario::MkdirRace
            );
        }
    }
    let backup = backup_dir.replace("/var/backups", &fake_backups);
    assert_eq!(fs::metadata(&backup).unwrap().mode() & 0o777, 0o700);
    assert_eq!(
        fs::read_to_string(format!("{backup}{file}")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_to_string(format!("{backup}{link}")).unwrap(),
        old_target
    );
    let revert_path = child_path(&backup, "revert.sh");
    let metadata = fs::metadata(&revert_path).unwrap();
    assert_eq!(metadata.mode() & 0o777, 0o700);
    assert_eq!(metadata.uid(), uid);
    if matches!(scenario, Scenario::Success | Scenario::MarkerCleanupFailure) {
        let installing = child_path(&backup, INSTALLING);
        let installed = child_path(&backup, INSTALLED);
        if scenario == Scenario::Success {
            // This scenario mocks the final configtest and marker cleanup.
            fs::remove_file(&installing).unwrap();
        } else {
            assert!(fs::metadata(&installing).unwrap().is_dir());
            let metadata = fs::metadata(&installed).unwrap();
            assert!(metadata.is_file());
            assert_eq!(metadata.mode() & 0o777, 0o600);
            assert_eq!((metadata.uid(), metadata.gid()), (uid, gid));
        }
        let bin = format!("{base}/bin");
        fs::create_dir(&bin).unwrap();
        for (name, body) in [
            (
                "apache2ctl",
                r#"[ "$1" = configtest ] && [ "$(umask)" = 0022 ]"#,
            ),
            ("sleep", "exit 0"),
            (
                "systemctl",
                r#"case "$1" in is-active|reload) exit 0;; show) printf '42\n';; *) exit 99;; esac"#,
            ),
        ] {
            let path = format!("{bin}/{name}");
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let systemd = format!("{base}/systemd");
        fs::create_dir(&systemd).unwrap();
        let sandboxed = fs::read_to_string(revert_path)
            .unwrap()
            .replace(
                "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
                &format!("PATH={bin}:/usr/sbin:/usr/bin:/sbin:/bin"),
            )
            .replace("/run/systemd/system", &systemd);
        let script = format!("{base}/revert.sh");
        fs::write(&script, sandboxed).unwrap();
        let run = |force: &str| {
            Command::new("sh")
                .arg(&script)
                .env("FORCE", force)
                .output()
                .unwrap()
        };
        if scenario == Scenario::MarkerCleanupFailure {
            let assert_blocked = || {
                let result = run("1");
                assert!(!result.status.success());
                assert!(
                    String::from_utf8_lossy(&result.stderr)
                        .contains("Backup is from an unfinished or rolled-back install")
                );
            };
            let saved = format!("{installed}.saved");
            fs::rename(&installed, &saved).unwrap();
            assert_blocked();
            fs::rename(&saved, &installed).unwrap();
            let rollback = child_path(&backup, ".rollback");
            fs::write(&rollback, "").unwrap();
            assert_blocked();
            fs::remove_file(rollback).unwrap();
        }
        fs::write(&file, "edited after install").unwrap();
        let refused = run("");
        assert!(!refused.status.success());
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .contains(&format!("{file} changed since install"))
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "edited after install");
        assert_eq!(fs::read_link(&link).unwrap().to_str(), Some(new_target));

        fs::remove_file(&file).unwrap();
        symlink(&crt, &file).unwrap();
        assert!(!run("1").status.success());
        assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
        fs::remove_file(&file).unwrap();
        fs::write(&file, after).unwrap();
        let first = run("");
        assert!(first.status.success(), "{first:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
        assert_eq!(fs::read_link(&link).unwrap().to_str(), Some(old_target));
        let config_inode = fs::metadata(&file).unwrap().ino();
        let link_inode = fs::symlink_metadata(&link).unwrap().ino();
        let second = run("");
        assert!(second.status.success(), "{second:?}");
        assert_eq!(fs::metadata(&file).unwrap().ino(), config_inode);
        assert_eq!(fs::symlink_metadata(&link).unwrap().ino(), link_inode);

        fs::write(&file, "edited again").unwrap();
        let forced = run("1");
        assert!(forced.status.success(), "{forced:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(child_path(&backup, "manifest.json")).unwrap()).unwrap();
    let files = if uncertain {
        vec![&file, &second]
    } else {
        vec![&file]
    };
    assert_eq!(manifest["files"], serde_json::json!(files));
    assert_eq!(manifest["createdFiles"], serde_json::json!([crt, chain]));
    assert_eq!(manifest["createdFolders"], serde_json::json!([folder]));
    if uncertain {
        assert_eq!(fs::read_to_string(&second).unwrap(), before);
    }
    assert_eq!(
        manifest["symlinks"],
        serde_json::json!([{"path": link, "oldTarget": old_target}])
    );
}

async fn changed_mutation(after_success: bool) -> (String, String) {
    let mut remote = FakeRemote::default();
    remote.install_exec = Some(Box::new(|script, _| {
        if script.contains("guarded mutation") {
            return Ok(ExecOutput {
                exit: Some(73),
                stderr: b"Checksum changed".to_vec(),
                ..ExecOutput::default()
            });
        }
        assert!(script.contains(UNDO_SCRIPT) || script.contains("successful mutation"));
        Ok(ExecOutput {
            exit: Some(0),
            ..ExecOutput::default()
        })
    }));
    let backup_dir = "/var/backups/werkterm/20261206-120000";
    let mut transaction = Transaction {
        remote: &mut remote,
        password: &|| Box::pin(async { Ok(None) }),
        status: &mut SudoStatus::Nopasswd,
        login_uid: 0,
        deadline: Instant::now() + SCAN_BUDGET,
        undo: Vec::new(),
        backup_dir: backup_dir.into(),
    };
    let undo = |path: &str| Undo {
        path: path.into(),
        script: "true".into(),
        restores_reference: false,
    };
    if after_success {
        transaction
            .mutate("# successful mutation", &[], undo("/etc/first.crt"))
            .await
            .unwrap();
    }
    let cause = transaction
        .mutate("# guarded mutation", &[], undo("/etc/changed.conf"))
        .await
        .unwrap_err();
    let result = transaction.rollback(cause.clone(), backup_dir).await;
    assert_eq!(code_of(&result), Some(CHANGED));
    (cause, result)
}

#[tokio::test]
async fn changed_after_mutation_reports_undone_step() {
    let (_, result) = changed_mutation(true).await;
    let payload: serde_json::Value =
        serde_json::from_str(result.split_once(": ").unwrap().1).unwrap();
    assert_eq!(payload["args"]["path"], "/etc/changed.conf");
    assert_eq!(payload["args"]["undone"], "1");
    assert_eq!(payload["detail"], "Checksum changed\nUndone /etc/first.crt");
}

#[tokio::test]
async fn changed_on_first_mutation_preserves_error() {
    let (cause, result) = changed_mutation(false).await;
    assert_eq!(result, cause);
    assert!(!result.contains("undone"));
}

#[tokio::test]
async fn atomic_install_quotes_paths_and_writes_backups() {
    exercise(Scenario::Success).await;
}

#[tokio::test]
async fn configtest_failure_restores_config_and_link_and_removes_new_files() {
    exercise(Scenario::ConfigtestFailure).await;
}

#[tokio::test]
async fn rollback_timeout_lists_pending_paths_and_retains_backup() {
    exercise(Scenario::RollbackTimeout).await;
}

#[tokio::test]
async fn verifies_new_key_before_publishing_and_rolls_back_on_mismatch() {
    exercise(Scenario::KeyMismatch).await;
}

#[tokio::test]
async fn undoes_config_step_when_it_changes_the_file_then_reports_failure() {
    exercise(Scenario::UncertainWrite).await;
}

#[tokio::test]
async fn failed_config_restore_keeps_new_certificate_and_chain() {
    exercise(Scenario::FailedRestore).await;
}

#[tokio::test]
async fn mkdir_race_leaves_the_competing_folder_alone() {
    exercise(Scenario::MkdirRace).await;
}

#[tokio::test]
async fn uncertain_folder_creation_removes_the_matching_inode() {
    exercise(Scenario::UncertainFolder).await;
}

#[tokio::test]
async fn late_backup_guard_failure_keeps_the_partial_backup_and_aborts() {
    exercise(Scenario::BackupFailure).await;
}

#[tokio::test]
async fn marker_cleanup_failure_preserves_successful_install() {
    exercise(Scenario::MarkerCleanupFailure).await;
}
