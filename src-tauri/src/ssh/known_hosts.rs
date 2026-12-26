use crate::data_dir::atomic;
use data_encoding::BASE64;
use hmac::{Hmac, KeyInit, Mac};
use russh::keys::{HashAlg, PublicKey};
use serde::Serialize;
use sha1::Sha1;
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::Mutex,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredKey {
    pub line: usize,
    pub key_type: String,
    pub fingerprint: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Known,
    Unknown,
    Changed { stored: Vec<StoredKey> },
    Revoked { line: usize },
}

#[derive(Debug)]
pub enum Error {
    Read(io::Error),
    Save(io::Error),
    Changed,
}

fn address(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

fn matches(name: &[u8], target: &str) -> bool {
    let Some(hash) = name.strip_prefix(b"|1|") else {
        return name.eq_ignore_ascii_case(target.as_bytes());
    };
    let Some(separator) = hash.iter().position(|&b| b == b'|') else {
        return false;
    };
    let (Ok(salt), Ok(digest)) = (
        BASE64.decode(&hash[..separator]),
        BASE64.decode(&hash[separator + 1..]),
    ) else {
        return false;
    };
    Hmac::<Sha1>::new_from_slice(&salt).is_ok_and(|mac| {
        mac.chain_update(target.as_bytes())
            .verify_slice(&digest)
            .is_ok()
    })
}

// Retry only the most recent star, bounding work by pattern length times address length.
fn glob(pattern: &[u8], address: &[u8]) -> bool {
    let (mut p, mut a) = (0, 0);
    let mut star = None;
    while a < address.len() {
        match pattern.get(p) {
            Some(b'*') => {
                p += 1;
                star = Some((p, a));
            }
            Some(c) if *c == b'?' || c.eq_ignore_ascii_case(&address[a]) => {
                p += 1;
                a += 1;
            }
            _ => {
                let Some((resume, start)) = star else {
                    return false;
                };
                p = resume;
                a = start + 1;
                star = Some((p, a));
            }
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

fn pattern_matches(name: &[u8], target: &str) -> bool {
    if name.starts_with(b"|") {
        matches(name, target)
    } else {
        glob(name, target.as_bytes())
    }
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(missing) if missing.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            _ => Err(Error::Read(e)),
        },
        Err(e) => Err(Error::Read(e)),
    }
}

fn invalid() -> Error {
    Error::Read(io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid known_hosts entry",
    ))
}

// Use the same matching rules when checking and removing entries. Only rewrite
// the host field, preserving even non-UTF-8 comments and mixed line endings.
fn scan<'a>(
    bytes: &'a [u8],
    target: &str,
    key: &PublicKey,
    mut retained: Option<&mut Vec<u8>>,
) -> Result<(Status, Option<&'a [u8]>), Error> {
    let mut hash = None;
    let target = target.to_ascii_lowercase();
    let mut stored = Vec::new();
    let mut known = false;
    for (index, raw) in bytes.split_inclusive(|&b| b == b'\n').enumerate() {
        let line = index + 1;
        if let Some(out) = &mut retained {
            out.extend_from_slice(raw);
        }
        let body = raw.trim_ascii_start();
        let mut fields = body
            .split(u8::is_ascii_whitespace)
            .filter(|x| !x.is_empty());
        let Some(first) = fields.next() else { continue };
        if first.starts_with(b"#") || first == b"@cert-authority" {
            continue;
        }
        let revoked = first == b"@revoked";
        let names = if revoked {
            fields.next().ok_or_else(invalid)?
        } else {
            first
        };
        let entries = names.split(|&b| b == b',');
        if entries.clone().any(|name| {
            name.strip_prefix(b"!")
                .is_some_and(|pat| pattern_matches(pat, &target))
        }) {
            continue;
        }
        let mut positives = entries.clone().filter(|name| !name.starts_with(b"!"));
        if revoked {
            if !positives.any(|name| pattern_matches(name, &target)) {
                continue;
            }
        } else if let Some(token) = positives
            .clone()
            .find(|name| name.starts_with(b"|") && matches(name, &target))
        {
            hash = Some(token);
        } else if !positives.any(|name| name.eq_ignore_ascii_case(target.as_bytes())) {
            continue;
        }
        let kind = fields.next().ok_or_else(invalid)?;
        let blob = fields.next().ok_or_else(invalid)?;
        let encoded = [kind, blob].join(&b' ');
        let recorded =
            PublicKey::from_openssh(std::str::from_utf8(&encoded).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
        let same = recorded.key_data() == key.key_data();
        if revoked {
            if same {
                return Ok((Status::Revoked { line }, None));
            }
            continue;
        }
        known |= same;
        stored.push(StoredKey {
            line,
            key_type: recorded.algorithm().to_string(),
            fingerprint: recorded.fingerprint(HashAlg::Sha256).to_string(),
        });
        if let Some(out) = &mut retained {
            out.truncate(out.len() - raw.len());
            let others: Vec<_> = entries.filter(|name| !matches(name, &target)).collect();
            if !others.is_empty() {
                out.extend_from_slice(&raw[..raw.len() - body.len()]);
                out.extend(others.join(&b','));
                out.extend_from_slice(&body[names.len()..]);
            }
        }
    }
    Ok((
        if known {
            Status::Known
        } else if stored.is_empty() {
            Status::Unknown
        } else {
            Status::Changed { stored }
        },
        hash,
    ))
}

pub fn check(host: &str, port: u16, key: &PublicKey, path: &Path) -> Result<Status, Error> {
    scan(&read(path)?, &address(host, port), key, None).map(|(status, _)| status)
}

pub fn replace(
    host: &str,
    port: u16,
    key: &PublicKey,
    expected: &[StoredKey],
    path: &Path,
) -> Result<(), Error> {
    update(host, port, key, expected, path, true)
}
pub fn add(
    host: &str,
    port: u16,
    key: &PublicKey,
    expected: &[StoredKey],
    path: &Path,
) -> Result<(), Error> {
    update(host, port, key, expected, path, false)
}

fn update(
    host: &str,
    port: u16,
    key: &PublicKey,
    expected: &[StoredKey],
    path: &Path,
    replace: bool,
) -> Result<(), Error> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().map_err(|_| Error::Changed)?;
    let path = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => fs::canonicalize(path).map_err(Error::Read)?,
        Ok(meta) if meta.is_file() => path.to_owned(),
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(e) => return Err(Error::Read(e)),
    };
    let original = read(&path)?;
    let target = address(host, port);
    let mut out = Vec::new();
    let (status, hash) = scan(&original, &target, key, replace.then_some(&mut out))?;
    match status {
        Status::Known if !replace => return Ok(()),
        Status::Unknown if expected.is_empty() && !replace => (),
        Status::Changed { stored } if stored == expected => (),
        _ => return Err(Error::Changed),
    }
    if host.is_empty()
        || host.contains([',', '|', '*', '?', '!', '#', '@'])
        || host.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid());
    }
    let prefix = if replace { &out } else { &original };
    if !prefix.is_empty() && !prefix.ends_with(b"\n") {
        out.push(b'\n');
    }
    let encoded = key
        .to_openssh()
        .map_err(|e| Error::Save(io::Error::other(e)))?;
    out.extend_from_slice(hash.unwrap_or(target.as_bytes()));
    out.push(b' ');
    out.extend_from_slice(encoded.as_bytes());
    out.push(b'\n');
    if replace {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".old");
        atomic(Path::new(&backup), &original).map_err(Error::Save)?;
        replace_if_unchanged(&path, &original, &out)?;
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(Error::Save)?;
        }
        let mut options = fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(path)
            .and_then(|mut file| file.write_all(&out))
            .map_err(Error::Save)?;
    }
    Ok(())
}

fn replace_if_unchanged(path: &Path, original: &[u8], out: &[u8]) -> Result<(), Error> {
    if read(path)? != original {
        return Err(Error::Changed);
    }
    atomic(path, out).map_err(Error::Save)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::{
        Handler, HostKeyDecision, HostKeyRequest, PromptFuture, Prompter, SecretKind, SshTarget,
    };
    use russh::client::Handler as _;
    use std::sync::Arc;
    const OLD: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    const NEW: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G2sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X";
    const HASH: &str = "|1|AAAAAAAAAAAAAAAAAAAAAAAAAAA=|C7wEvqYZ5bHaPQq4zzylu7lEaQM=";
    fn key(value: &str) -> PublicKey {
        PublicKey::from_openssh(value).unwrap()
    }

    #[test]
    fn add_rechecks_and_revocation_overrides_any_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("known_hosts");
        let new = key(NEW);
        assert_eq!(check("host", 22, &new, path).unwrap(), Status::Unknown);
        assert!(matches!(
            check("host", 22, &new, dir.path()),
            Err(Error::Read(_))
        ));
        fs::write(path, "host ssh-ed25519 ???").unwrap();
        assert!(matches!(check("host", 22, &new, path), Err(Error::Read(_))));
        let original = format!("# first\r\n\n  HOST\t{OLD}");
        fs::write(path, &original).unwrap();
        let Status::Changed { stored } = check("host", 22, &new, path).unwrap() else {
            panic!()
        };
        assert_eq!(stored[0].line, 3);
        assert!(matches!(
            add("host", 22, &new, &[], path),
            Err(Error::Changed)
        ));
        add("host", 22, &new, &stored, path).unwrap();
        let both = format!("{original}\nhost {NEW}\n");
        assert_eq!(fs::read_to_string(path).unwrap(), both);
        add("host", 22, &new, &stored, path).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), both);
        for offered in [key(OLD), new.clone()] {
            assert_eq!(check("host", 22, &offered, path).unwrap(), Status::Known);
        }
        assert!(matches!(
            replace("host", 22, &new, &stored, path),
            Err(Error::Changed)
        ));
        assert!(!path.with_extension("old").exists());
        fs::write(path, format!("{both}  @revoked\thost\t{NEW}\r\n")).unwrap();
        assert_eq!(
            check("HOST", 22, &new, path).unwrap(),
            Status::Revoked { line: 5 }
        );
    }

    #[test]
    fn replace_preserves_unrelated_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("known_hosts");
        let mut original = b"# \xff\r\n".to_vec();
        let tail = format!(
            "@revoked [server]:2222 {OLD}\n@cert-authority [server]:2222 {NEW}\r\nserver {OLD}"
        );
        original
            .extend(format!("  a,[SERVER]:2222,b\t{OLD} note\r\n{HASH} {OLD}\n{tail}").as_bytes());
        fs::write(&file, &original).unwrap();
        #[cfg(unix)]
        let path = {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let path = file.clone();
        let new = key(NEW);
        let Status::Changed { stored } = check("Server", 2222, &new, &path).unwrap() else {
            panic!()
        };
        assert_eq!(stored.len(), 2);
        replace("Server", 2222, &new, &stored, &path).unwrap();
        assert_eq!(fs::read(file.with_extension("old")).unwrap(), original);
        let mut expected = b"# \xff\r\n".to_vec();
        expected.extend(format!("  a,b\t{OLD} note\r\n{tail}\n{HASH} {NEW}\n").as_bytes());
        assert_eq!(fs::read(&file).unwrap(), expected);
        assert_eq!(check("server", 2222, &new, &path).unwrap(), Status::Known);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(path.is_symlink());
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn patterns_apply_to_revocations_and_all_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("known_hosts");
        let status = |lines: String, port| {
            fs::write(path, lines).unwrap();
            check("host", port, &key(NEW), path).unwrap()
        };
        for pattern in ["*", "H?S*", "*ost"] {
            assert_eq!(
                status(format!("host {NEW}\n@revoked {pattern} {NEW}"), 22),
                Status::Revoked { line: 2 }
            );
        }
        for pattern in ["*,!host", "!H?S*,*"] {
            assert_eq!(
                status(format!("host {NEW}\n@revoked {pattern} {NEW}"), 22),
                Status::Known
            );
        }
        for pattern in ["!host,host", "host,!h*t", "h*"] {
            assert_eq!(status(format!("{pattern} {NEW}"), 22), Status::Unknown);
        }
        assert_eq!(
            status(format!("@revoked [H*]:22?? {NEW}"), 2222),
            Status::Revoked { line: 1 }
        );
        assert_eq!(
            status(format!("@revoked host {NEW}"), 2222),
            Status::Unknown
        );
        assert!(!glob(
            format!("{}b", "*a".repeat(64)).as_bytes(),
            &[b'a'; 128]
        ));
    }

    #[test]
    fn add_reuses_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("known_hosts");
        fs::write(path, format!("{HASH} {OLD}")).unwrap();
        let new = key(NEW);
        let Status::Changed { stored } = check("server", 2222, &new, path).unwrap() else {
            panic!()
        };
        add("server", 2222, &new, &stored, path).unwrap();
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("{HASH} {OLD}\n{HASH} {NEW}\n")
        );
        assert_eq!(check("server", 2222, &new, path).unwrap(), Status::Known);
    }

    #[test]
    fn replacement_refuses_concurrent_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("known_hosts");
        fs::write(path, b"# original\n# appended").unwrap();
        assert!(matches!(
            replace_if_unchanged(path, b"# original", b"replacement"),
            Err(Error::Changed)
        ));
        assert_eq!(fs::read(path).unwrap(), b"# original\n# appended");
    }

    #[cfg(unix)]
    #[test]
    fn add_creates_private_file_and_preserves_existing_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("missing/known_hosts");
        let mode = || fs::metadata(path).unwrap().permissions().mode() & 0o777;
        add("host", 22, &key(NEW), &[], path).unwrap();
        assert_eq!(mode(), 0o600);
        fs::set_permissions(path, fs::Permissions::from_mode(0o640)).unwrap();
        add("other", 22, &key(OLD), &[], path).unwrap();
        assert_eq!(mode(), 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_link_is_a_read_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = &dir.path().join("known_hosts");
        std::os::unix::fs::symlink("missing", path).unwrap();
        let new = key(NEW);
        assert!(matches!(check("host", 22, &new, path), Err(Error::Read(_))));
        assert!(matches!(
            add("host", 22, &new, &[], path),
            Err(Error::Read(_))
        ));
        assert!(matches!(
            replace("host", 22, &new, &[], path),
            Err(Error::Read(_))
        ));
        assert!(path.is_symlink() && !path.exists());
    }

    struct Answer(HostKeyDecision);
    impl Prompter for Answer {
        fn confirm_host_key(&self, request: HostKeyRequest) -> PromptFuture<HostKeyDecision> {
            assert_eq!(request.host, "user@host");
            Box::pin(std::future::ready(self.0))
        }
        fn ask_secret(
            &self,
            _: SecretKind,
            _: String,
            _: Option<super::super::KeyFileNotice>,
        ) -> PromptFuture<Option<String>> {
            panic!()
        }
    }
    #[tokio::test]
    async fn invalid_answers_never_write() {
        use HostKeyDecision::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        for decision in [Add, Replace, Reject, Accept] {
            let mut handler = Handler {
                target: SshTarget {
                    host: "host".into(),
                    user: "user".into(),
                    port: 22,
                },
                path: path.clone(),
                prompter: Arc::new(Answer(decision)),
                prompt_active: tokio::sync::watch::channel(false).0,
            };
            let offered = key(NEW).into();
            if decision != Accept {
                assert!(!handler.check_server_key(&offered).await.unwrap());
                assert!(!path.exists());
            }
            if matches!(decision, Accept | Reject) {
                let before = format!("# comment\nhost {OLD}\n");
                fs::write(&path, &before).unwrap();
                let error = handler.check_server_key(&offered).await.unwrap_err();
                assert_eq!(
                    crate::ui_error::code_of(&error.to_string()),
                    Some("SSH_HOST_KEY_CHANGED")
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            }
        }
    }
}
