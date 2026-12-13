use super::*;
use crate::{certs::server::renewal::install as api, ui_error::code_of};
use x509_parser::pem::parse_x509_pem;

const HOST: &str = "renewal.example.test";
const CONF: &str = "/etc/apache2/sites-available/example site.conf";
const OLD: &str = "2026.01-2026.07";
const NEW: &str = "2026.07-2027.01";

struct Fixture {
    remote: FakeRemote,
    config: ServerConfig,
    certificate: String,
    key: String,
    csr: String,
    old_certificate: String,
    old_key: String,
    old_chain: String,
    new_certificate: String,
    new_chain: String,
    chain_pem: String,
    fingerprint: String,
}

fn node(remote: &mut FakeRemote, path: &str, kind: FileKind, mode: u32) {
    for (index, _) in path.match_indices('/').skip(1) {
        remote
            .tree
            .entry(path[..index].into())
            .or_insert_with(|| FakeNode::new(FileKind::Dir, 0o750, b""));
    }
    remote
        .tree
        .insert(path.into(), FakeNode::new(kind, mode, b""));
}

fn fixture(nested: bool) -> Fixture {
    let (cert, key, csr, old_cert, old_key) = if nested {
        let cert = |period| format!("/certs/{HOST}/{period}");
        let key = |period| format!("/keys/{HOST}/{period}/site.key");
        let csr = format!("/requests/{HOST}/{NEW}/site.csr");
        (cert(NEW), key(NEW), csr, cert(OLD), key(OLD))
    } else {
        let folder = |period| format!("/certs/{HOST}-{period}");
        (
            folder(NEW),
            format!("{}/site.key", folder(NEW)),
            format!("{}/site.csr", folder(NEW)),
            folder(OLD),
            format!("{}/site.key", folder(OLD)),
        )
    };
    let old_certificate = format!("{old_cert}/site.crt");
    let old_chain = format!("{old_cert}/issuer chain.pem");
    let new_certificate = format!("{cert}/site.crt");
    let new_chain = format!("{cert}/issuer chain.pem");
    let key_pair = KeyPair::generate().unwrap();
    let old_pem = certificate(&[HOST, "shop.example.test"], 4, &key_pair);
    let mut csr_params =
        CertificateParams::new(vec![HOST.into(), "shop.example.test".into()]).unwrap();
    csr_params.distinguished_name.push(DnType::CommonName, HOST);
    let signed_csr = csr_params.serialize_request(&key_pair).unwrap();
    let csr_der = signed_csr.der().to_vec();
    let old_der = parse_x509_pem(old_pem.as_bytes()).unwrap().1.contents;
    let fingerprint = crate::certs::view::view_bytes(old_pem.as_bytes(), None, NOW)
        .unwrap()
        .certificates
        .remove(0)
        .sha256;
    let mut remote = FakeRemote {
        dump: format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:2)\n"),
        install_includes: format!("Included configuration files:\n  (*) {CONF}\n"),
        nopasswd: true,
        install_public: Some((old_der, csr_der)),
        generated_csr: signed_csr.pem().unwrap(),
        openssl_path: Some("/usr/bin/openssl\n".into()),
        ..FakeRemote::default()
    };
    for (path, mode) in [
        (old_certificate.as_str(), 0o640),
        (old_key.as_str(), 0o600),
        (old_chain.as_str(), 0o644),
        (key.as_str(), 0o600),
        (csr.as_str(), 0o644),
        (CONF, 0o644),
    ] {
        node(&mut remote, path, FileKind::File, mode);
    }
    remote.tree.get_mut(&old_certificate).unwrap().meta.uid = Some(42);
    remote.tree.get_mut(&old_certificate).unwrap().meta.gid = Some(43);
    remote.file(&old_certificate, old_pem, false);
    let mut config = config();
    config.sudo = true;
    if nested {
        config.layout = StoreLayout::Nested;
        config.key_folder = Some("/keys".into());
        config.csr_folder = Some("/requests".into());
    }
    let mut fixture = Fixture {
        remote,
        config,
        key,
        csr,
        certificate: certificate(&[HOST], 200, &key_pair),
        chain_pem: certificate(&["issuer.example.test"], 200, &KeyPair::generate().unwrap()),
        old_certificate,
        old_key,
        old_chain,
        new_certificate,
        new_chain,
        fingerprint,
    };
    fixture.config_file(None, false);
    fixture
}

impl Fixture {
    fn use_certificate_alias(&mut self, alias: &str) -> Value {
        // Fake file reads do not traverse the metadata tree.
        let contents = self.remote.files[&self.old_certificate].clone();
        self.remote.files.insert(alias.into(), contents);
        self.config_file(Some(alias), false);
        json!({"certificatePath": alias, "fingerprintSha256": self.fingerprint})
    }

    fn config_file(&mut self, cert_alias: Option<&str>, unresolved: bool) {
        let certificate = cert_alias.unwrap_or(&self.old_certificate);
        let include = if unresolved {
            "Include tls.conf\r\n"
        } else {
            ""
        };
        self.remote.file(CONF, format!(
            "<IfModule mod_ssl.c>\r\n<VirtualHost *:443>\r\nServerName {HOST}\r\n  \tSSLCertificateFile \"{certificate}\"  # leaf\r\n\tSSLCertificateKeyFile '{}'\r\n  SSLCertificateChainFile \"{}\"\r\n{include}</VirtualHost>\r\n</IfModule>\r\n",
            self.old_key, self.old_chain,
        ), false);
    }

    fn link(&mut self, path: &str, target: &str) {
        node(&mut self.remote, path, FileKind::Link, 0o777);
        self.remote.links.insert(
            path.strip_prefix("/certs/").unwrap_or(path).into(),
            (Ok(target.into()), false),
        );
    }

    fn options(&self, bundle: bool) -> api::Options {
        api::Options {
            target: serde_json::from_value(json!({
                "certificatePath": self.old_certificate,
                "fingerprintSha256": self.fingerprint,
            }))
            .unwrap(),
            period: serde_json::from_value(json!({"from":[2026,7],"to":[2027,1]})).unwrap(),
            key_path: self.key.clone(),
            csr_path: self.csr.clone(),
            certificate_pem: self.certificate.clone(),
            chain_pem: Some(self.chain_pem.clone()),
            bundle,
        }
    }

    async fn plan(&mut self, options: api::Options) -> Result<api::InstallPlan, String> {
        api::plan(
            &mut self.remote,
            &self.config,
            &|| Box::pin(async { Ok(None) }),
            &mut SudoStatus::Nopasswd,
            options,
            OffsetDateTime::from_unix_timestamp(NOW).unwrap(),
        )
        .await
    }

    async fn install(
        &mut self,
        options: api::Options,
        plan: api::InstallPlan,
    ) -> Result<api::InstallResult, String> {
        api::install(
            &mut self.remote,
            &self.config,
            &|| Box::pin(async { Ok(None) }),
            &mut SudoStatus::Nopasswd,
            options,
            plan,
            OffsetDateTime::from_unix_timestamp(NOW).unwrap(),
        )
        .await
    }
}

#[tokio::test]
async fn prepares_and_plans_install_through_certificate_aliases() {
    for (nested, file_link, absolute) in [
        (false, false, false),
        (false, false, true),
        (true, false, false),
        (false, true, true),
    ] {
        let mut f = fixture(nested);
        let (link, alias, old, new) = if file_link {
            let link = "/certs/current.crt".to_owned();
            (
                link.clone(),
                link,
                f.old_certificate.clone(),
                f.new_certificate.clone(),
            )
        } else {
            let old_dir = f.old_certificate.strip_suffix("/site.crt").unwrap();
            let new_dir = f.new_certificate.strip_suffix("/site.crt").unwrap();
            let (parent, old_name) = old_dir.rsplit_once('/').unwrap();
            let new_name = new_dir.rsplit_once('/').unwrap().1;
            let link = format!("{parent}/{HOST}-current");
            let alias = format!("{link}/site.crt");
            let (old, new) = if absolute {
                (old_dir, new_dir)
            } else {
                (old_name, new_name)
            };
            (link, alias, old.to_owned(), new.to_owned())
        };
        f.link(&link, &old);
        let target = f.use_certificate_alias(&alias);
        let install_public = f.remote.install_public.take();
        let period = json!({"from":[2026,7],"to":[2027,1]});
        let expected_key = f.key.clone();
        f.remote.tree.remove(&f.key);
        f.remote.tree.remove(&f.csr);
        for path in [&f.key, &f.csr] {
            f.remote.tree.remove(path.rsplit_once('/').unwrap().0);
        }
        let plan = renewal_plan_with_period(
            &mut f.remote,
            &f.config,
            target.clone(),
            Some(period.clone()),
        )
        .await
        .unwrap();
        let previous = f.old_certificate.rsplit('/').nth(1).unwrap();
        assert_eq!(plan["previousPeriod"], previous);
        assert_eq!(plan["previousFiles"]["certificate"], alias);
        assert_eq!(plan["keyPath"], expected_key);
        if nested {
            f.csr = format!("/requests/{HOST}/{NEW}/{HOST}.csr");
        } else {
            f.csr = format!("/certs/{HOST}-{NEW}/{HOST}.csr");
        }
        assert_eq!(plan["csrPath"], f.csr);
        let expect = json!({
            "periodName": NEW,
            "keyPath": plan["keyPath"],
            "csrPath": plan["csrPath"],
            "names": plan["names"],
            "create": plan["create"].as_array().unwrap().iter().map(|entry| &entry["path"]).collect::<Vec<_>>(),
        });
        f.remote.key_to_generate.clone_from(&f.key);
        let temp = tempfile::tempdir().unwrap();
        let prepared = renewal::prepare::prepare(
            &mut f.remote,
            &f.config,
            &|| Box::pin(async { Ok(None) }),
            &mut SudoStatus::Nopasswd,
            renewal::prepare::Options {
                target: serde_json::from_value(target.clone()).unwrap(),
                expect: serde_json::from_value(expect).unwrap(),
                period: Some(serde_json::from_value(period).unwrap()),
                key: serde_json::from_value(json!({"kind":"ec", "curve":"P-256"})).unwrap(),
                subject_org: None,
                store: serde_json::from_value(json!({"base": temp.path()})).unwrap(),
            },
            OffsetDateTime::now_utc(),
        )
        .await
        .unwrap();
        let prepared = serde_json::to_value(prepared).unwrap();
        assert_eq!(prepared["keyPath"], f.key);
        assert_eq!(prepared["csrPath"], f.csr);
        let scanned = scan(&mut f.remote, &f.config, None).await;
        let summary = &scanned["vhosts"][0]["certificates"][0];
        assert_eq!(summary["path"], alias);
        assert_eq!(
            summary["preparedPeriods"],
            json!([
                {"period": NEW, "keyPath": f.key, "csrPath": f.csr}
            ])
        );
        f.remote.install_public = install_public;
        let mut options = f.options(false);
        options.target = serde_json::from_value(target).unwrap();
        let install = serde_json::to_value(f.plan(options).await.unwrap()).unwrap();
        assert_eq!(install["certificate"]["path"], f.new_certificate);
        assert_eq!(install["checks"]["keyMatchesCertificate"], true);
        assert_eq!(
            install["symlinkChanges"],
            json!([
                {"link": link, "currentTarget": old, "newTarget": new}
            ])
        );
        assert!(f.remote.file_reads.contains(&alias));
        assert!(!f.remote.file_reads.contains(&f.old_certificate));
    }
}

#[tokio::test]
async fn invalid_certificate_aliases_keep_renewal_local() {
    let link = "/certs/current";
    let alias = "/certs/current/site.crt";
    for target in ["/outside", "current", "missing", "hop-0"] {
        let mut f = fixture(false);
        f.link(link, target);
        let old_dir = f.old_certificate.rsplit_once('/').unwrap().0.to_owned();
        // A chain that leaves the scheme and comes back is also rejected.
        f.link("/outside", &old_dir);
        for i in 0..8 {
            let next = if i == 7 {
                old_dir.clone()
            } else {
                format!("hop-{}", i + 1)
            };
            f.link(&format!("/certs/hop-{i}"), &next);
        }
        let target = f.use_certificate_alias(alias);
        let plan = renewal_plan(&mut f.remote, &f.config, target)
            .await
            .unwrap();
        assert_eq!(plan["layout"], "none");
        assert_eq!(plan["create"], json!([]));
        let scanned = scan(&mut f.remote, &f.config, None).await;
        let summary = &scanned["vhosts"][0]["certificates"][0];
        assert_eq!(summary["path"], alias);
        assert_eq!(summary["preparedPeriods"], json!([]));
    }
}

#[tokio::test]
async fn plans_nested_and_flat_layouts_with_existing_chain_or_bundle() {
    for (nested, bundle) in [(true, false), (false, true)] {
        let mut f = fixture(nested);
        let plan = serde_json::to_value(f.plan(f.options(bundle)).await.unwrap()).unwrap();
        assert_eq!(
            plan["certificate"],
            json!({ "path": f.new_certificate, "mode": 0o640, "uid": 42, "gid": 43 })
        );
        assert_eq!(
            plan["createFolders"].as_array().unwrap().len(),
            usize::from(nested)
        );
        if nested {
            assert_eq!(plan["createFolders"][0]["mode"], 0o750);
            assert_eq!(plan["chain"]["path"], f.new_chain);
        } else {
            assert!(plan["chain"].is_null());
        }
        let source = &plan["configChanges"][0];
        assert_eq!(source["file"], CONF);
        assert_eq!(source["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(
            source["edits"][0]["after"],
            format!("  \tSSLCertificateFile \"{}\"  # leaf", f.new_certificate)
        );
        assert_eq!(
            source["edits"][1]["after"],
            format!("\tSSLCertificateKeyFile '{}'", f.key)
        );
        assert_eq!(source["edits"][2]["directive"], "SSLCertificateChainFile");
        assert_eq!(
            source["edits"][2]["after"],
            if bundle {
                Value::Null
            } else {
                json!(format!("  SSLCertificateChainFile \"{}\"", f.new_chain))
            }
        );
        assert_eq!(plan["checks"]["keyMatchesCertificate"], true);
        assert_eq!(plan["checks"]["namesMissing"], json!(["shop.example.test"]));
        assert!(
            !f.remote
                .file_reads
                .iter()
                .any(|path| path == &f.key || path == &f.old_key)
        );
        assert!(f.remote.write_calls.is_empty());
    }
}

#[tokio::test]
async fn retargets_directory_and_file_links_and_detects_a_stale_target() {
    for directory in [true, false] {
        let mut f = fixture(false);
        let (link, old, alias, new) = if directory {
            let link = format!("/certs/{HOST}-current");
            (
                link.clone(),
                format!("{HOST}-{OLD}"),
                format!("{link}/site.crt"),
                format!("{HOST}-{NEW}"),
            )
        } else {
            (
                "/certs/site current.crt".into(),
                f.old_certificate.clone(),
                "/certs/site current.crt".into(),
                f.new_certificate.clone(),
            )
        };
        f.link(&link, &old);
        f.config_file(Some(&alias), false);
        let plan = f.plan(f.options(false)).await.unwrap();
        let data = serde_json::to_value(&plan).unwrap();
        assert_eq!(
            data["symlinkChanges"],
            json!([{ "link": link, "currentTarget": old, "newTarget": new }])
        );
        assert_eq!(
            data["configChanges"][0]["edits"].as_array().unwrap().len(),
            2
        );
        assert!(
            data["warnings"]
                .as_array()
                .unwrap()
                .contains(&json!("LINK_SHARED_OUTSIDE_APACHE"))
        );
        f.link(&link, "changed");
        let answer = f.install(f.options(false), plan).await.unwrap_err();
        assert_eq!(code_of(&answer), Some("SERVER_CERTS_INSTALL_CHANGED"));
    }
}

#[tokio::test]
async fn refuses_unresolved_vhosts_and_detects_a_stale_config() {
    let mut f = fixture(false);
    let plan = f.plan(f.options(false)).await.unwrap();
    f.config_file(None, true);
    let answer = f.install(f.options(false), plan).await.unwrap_err();
    assert_eq!(code_of(&answer), Some("SERVER_CERTS_INSTALL_CHANGED"));
    let answer = f.plan(f.options(false)).await.unwrap_err();
    assert_eq!(code_of(&answer), Some("SERVER_CERTS_INSTALL_UNRESOLVED"));
    assert!(answer.contains("tls.conf") && answer.contains(HOST));
}

#[tokio::test]
async fn reports_key_mismatch_in_plan_and_refuses_to_install() {
    let mut f = fixture(true);
    f.certificate = certificate(&[HOST], 200, &KeyPair::generate().unwrap());
    let plan = f.plan(f.options(true)).await.unwrap();
    assert_eq!(
        serde_json::to_value(&plan).unwrap()["checks"]["keyMatchesCertificate"],
        false
    );
    let answer = f.install(f.options(true), plan).await.unwrap_err();
    assert_eq!(code_of(&answer), Some("SERVER_CERTS_INSTALL_KEY_MISMATCH"));
    assert!(f.remote.write_calls.is_empty());
}

#[tokio::test]
async fn rejects_path_traversal_outside_store_and_existing_destinations() {
    let mut f = fixture(false);
    for path in ["/certs/../requests/site.csr", "/elsewhere/site.csr"] {
        let mut options = f.options(false);
        options.csr_path = path.into();
        let answer = f.plan(options).await.unwrap_err();
        assert!(matches!(
            code_of(&answer),
            Some("SERVER_CERTS_INVALID_PATH" | "SERVER_CERTS_WRITE_UNSAFE_PATH")
        ));
    }
    node(&mut f.remote, &f.new_certificate, FileKind::File, 0o644);
    let answer = f.plan(f.options(false)).await.unwrap_err();
    assert_eq!(code_of(&answer), Some("SERVER_CERTS_WRITE_EXISTS"));
}

fn config_edits(plan: &Value) -> &Vec<Value> {
    plan["configChanges"][0]["edits"].as_array().unwrap()
}

#[tokio::test]
async fn keeps_client_ca_and_bundles_chain() {
    for (verify, outside) in [("require", false), ("none", true), ("", false)] {
        for bundle in [false, true] {
            let mut f = fixture(false);
            let ca = if outside {
                "/etc/ssl/certs/ca-certificates.crt"
            } else {
                &f.old_chain
            };
            let contents = format!(
                "<VirtualHost *:443>\nSSLCertificateFile \"{}\"\nSSLCertificateKeyFile \"{}\"\nSSLCACertificateFile \"{ca}\"\n{}</VirtualHost>\n",
                f.old_certificate,
                f.old_key,
                if verify.is_empty() {
                    String::new()
                } else {
                    format!("SSLVerifyClient {verify}\n")
                },
            );
            f.remote.file(CONF, contents, false);
            f.remote.dump = format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n");
            let plan = serde_json::to_value(f.plan(f.options(bundle)).await.unwrap()).unwrap();
            assert!(plan["chain"].is_null());
            assert_eq!(config_edits(&plan).len(), 2);
            assert!(
                plan["warnings"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("CLIENT_CA_KEPT"))
            );
        }
    }
}

#[tokio::test]
async fn keeps_period_client_ca_and_bundles_chain_even_with_verify_client_none() {
    for bundle in [false, true] {
        let mut f = fixture(false);
        let contents = format!(
            "<VirtualHost *:443>\nSSLCertificateFile \"{}\"\nSSLCertificateKeyFile \"{}\"\nSSLCACertificateFile \"{}\"\nSSLVerifyClient none\n</VirtualHost>\n",
            f.old_certificate, f.old_key, f.old_chain,
        );
        f.remote.file(CONF, contents, false);
        f.remote.dump = format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n");
        let plan = serde_json::to_value(f.plan(f.options(bundle)).await.unwrap()).unwrap();
        assert_eq!(config_edits(&plan).len(), 2);
        assert!(plan["chain"].is_null());
        let warnings = plan["warnings"].as_array().unwrap();
        assert!(warnings.contains(&json!("CLIENT_CA_KEPT")));
        assert!(warnings.contains(&json!("OLD_PERIOD_STILL_REFERENCED")));
    }
}

#[tokio::test]
async fn warns_about_kept_period_client_ca_without_a_supplied_chain() {
    let mut f = fixture(false);
    f.remote.file(
        CONF,
        format!(
            "<VirtualHost *:443>\nSSLCertificateFile \"{}\"\nSSLCertificateKeyFile \"{}\"\nSSLCACertificateFile \"{}\"\n</VirtualHost>\n",
            f.old_certificate, f.old_key, f.old_chain,
        ),
        false,
    );
    f.remote.dump = format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n");
    let mut options = f.options(false);
    options.chain_pem = None;
    let plan = serde_json::to_value(f.plan(options).await.unwrap()).unwrap();
    assert!(plan["chain"].is_null());
    assert_eq!(config_edits(&plan).len(), 2);
    let warnings = plan["warnings"].as_array().unwrap();
    assert!(warnings.contains(&json!("CLIENT_CA_KEPT")));
    assert!(warnings.contains(&json!("OLD_PERIOD_STILL_REFERENCED")));
}

#[tokio::test]
async fn edits_only_the_affected_tls_vhost_and_pair_in_a_shared_file() {
    let mut f = fixture(false);
    f.remote.file(
        CONF,
        format!(
            "<VirtualHost *:80>\nInclude redirect.conf\nUse Redirect host\n</VirtualHost>\n\
             <VirtualHost *:443>\nUse Unrelated host\nSSLCertificateFile /other.crt\n</VirtualHost>\n\
             <VirtualHost *:443>\nsslcertificatefile \"{}\" # RSA\nsslcertificatekeyfile \"{}\"\n\
             sslcertificatefile /other-ecdsa.crt\nsslcertificatekeyfile /other-ecdsa.key\n</VirtualHost>\n",
            f.old_certificate, f.old_key,
        ),
        false,
    );
    f.remote.dump = format!(
        "VirtualHost configuration:\n*:80 redirect.test ({CONF}:1)\n*:443 unrelated.test ({CONF}:5)\n*:443 {HOST} ({CONF}:9)\n",
    );
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    let edits = config_edits(&plan);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0]["vhost"], format!("{HOST}:443"));
    assert_eq!(
        edits[0]["after"],
        format!("sslcertificatefile \"{}\" # RSA", f.new_certificate)
    );
    assert_eq!(
        edits[1]["after"],
        format!("sslcertificatekeyfile \"{}\"", f.key)
    );
}

#[tokio::test]
async fn edits_all_files_that_use_the_same_certificate() {
    let mut f = fixture(false);
    let other = "/etc/apache2/other-vhost.conf";
    f.remote.file(
        other,
        format!(
            "<VirtualHost *:443>\nSSLCertificateFile {}\nSSLCertificateKeyFile {}\n</VirtualHost>",
            f.old_certificate, f.old_key,
        ),
        false,
    );
    node(&mut f.remote, other, FileKind::File, 0o644);
    f.remote
        .dump
        .push_str(&format!("*:443 other.test ({other}:1)\n"));
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    let changes = plan["configChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["file"], other);
    assert_eq!(changes[1]["file"], CONF);
}

#[tokio::test]
async fn refuses_to_modify_a_continued_certificate_directive() {
    let mut f = fixture(false);
    f.remote.file(CONF, format!(
        "<VirtualHost *:443>\nSSLCertificateFile \\\n \"{}\"\nSSLCertificateKeyFile {}\n</VirtualHost>",
        f.old_certificate, f.old_key,
    ), false);
    f.remote.dump = format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n");
    let error = f.plan(f.options(true)).await.unwrap_err();
    assert_eq!(code_of(&error), Some("SERVER_CERTS_INSTALL_UNRESOLVED"));
}

#[tokio::test]
async fn refuses_shared_link_with_unaffected_inherited_or_global_certificate() {
    for use_kind in [
        "unaffected",
        "inherited",
        "SSLCertificateFile",
        "SSLCertificateKeyFile",
        "SSLCertificateChainFile",
        "SSLCACertificateFile",
    ] {
        let mut f = fixture(false);
        let link = format!("/certs/{HOST}-current");
        f.link(&link, &format!("{HOST}-{OLD}"));
        let extra = match use_kind {
            "unaffected" => format!(
                "<VirtualHost *:443>\nSSLCertificateFile /other.crt\nSSLCertificateKeyFile {link}/other.key\n</VirtualHost>\n"
            ),
            "inherited" => "<VirtualHost *:443>\nSSLEngine on\n</VirtualHost>\n".into(),
            _ => String::new(),
        };
        let ssl = "/etc/apache2/global-ssl.conf";
        f.remote
            .file(ssl, format!("{use_kind} {link}/site.key\n"), false);
        node(&mut f.remote, ssl, FileKind::File, 0o644);
        if use_kind.starts_with("SSL") {
            f.remote
                .install_includes
                .push_str(&format!("  (12) {ssl}\n"));
        }
        f.remote.file(
            CONF,
            format!(
                "<VirtualHost *:443>\nSSLCertificateFile {link}/site.crt\nSSLCertificateKeyFile {}\n</VirtualHost>\n{extra}",
                f.old_key,
            ),
            false,
        );
        f.remote.dump = format!("VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n");
        if !extra.is_empty() {
            f.remote
                .dump
                .push_str(&format!("*:443 other.test ({CONF}:5)\n"));
        }
        let error = f.plan(f.options(false)).await.unwrap_err();
        assert_eq!(
            code_of(&error),
            Some("SERVER_CERTS_INSTALL_UNRESOLVED"),
            "{use_kind}"
        );
    }
}

#[tokio::test]
async fn rejects_an_expected_plan_with_only_the_rendered_edit_changed() {
    let mut f = fixture(false);
    let mut plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    plan["configChanges"][0]["edits"][0]["after"] = json!("SSLCertificateFile /unexpected");
    let error = f
        .install(f.options(false), serde_json::from_value(plan).unwrap())
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), Some("SERVER_CERTS_INSTALL_CHANGED"));
}

#[tokio::test]
async fn rejects_an_unsafe_parent_when_planning_a_new_period_folder() {
    let mut f = fixture(true);
    f.remote
        .tree
        .get_mut(&format!("/certs/{HOST}"))
        .unwrap()
        .meta
        .uid = Some(42);
    let error = f.plan(f.options(false)).await.unwrap_err();
    assert_eq!(code_of(&error), Some("SERVER_CERTS_WRITE_UNSAFE_PATH"));
}

#[tokio::test]
async fn reports_denied_reads_and_an_unwritable_new_period_parent() {
    for kind in ["openssl x509", "openssl req"] {
        let mut f = fixture(false);
        f.remote.install_public_denied = Some(kind);
        let error = f.plan(f.options(false)).await.unwrap_err();
        assert_eq!(code_of(&error), Some("SERVER_CERTS_FILE_DENIED"));
    }
    let mut f = fixture(true);
    f.remote.install_period_denied = true;
    let error = f.plan(f.options(false)).await.unwrap_err();
    assert_eq!(code_of(&error), Some("SERVER_CERTS_FILE_DENIED"));
}

#[tokio::test]
async fn unresolved_unaffected_vhost_blocks_only_link_retargeting() {
    for retarget in [false, true] {
        let mut f = fixture(false);
        let link = format!("/certs/{HOST}-current");
        let alias = format!("{link}/site.crt");
        f.link(&link, &format!("{HOST}-{OLD}"));
        f.link("/certs/loop", "loop");
        let certificate = if retarget { &alias } else { &f.old_certificate };
        f.remote.file(
            CONF,
            format!(
                "<VirtualHost *:443>\nSSLCertificateFile {certificate}\nSSLCertificateKeyFile {}\n</VirtualHost>\n<VirtualHost *:443>\nSSLCertificateFile /other.crt\nSSLCertificateKeyFile /certs/loop/site.key\n</VirtualHost>\n",
                f.old_key,
            ),
            false,
        );
        f.remote.dump = format!(
            "VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n*:443 other.test ({CONF}:5)\n"
        );
        let result = f.plan(f.options(false)).await;
        if retarget {
            assert_eq!(
                code_of(&result.unwrap_err()),
                Some("SERVER_CERTS_INSTALL_UNRESOLVED")
            );
        } else {
            let plan = serde_json::to_value(result.unwrap()).unwrap();
            assert_eq!(plan["symlinkChanges"], json!([]));
            assert_eq!(config_edits(&plan).len(), 2);
        }
    }
}

#[tokio::test]
async fn strips_group_and_world_write_from_copied_certificate_and_chain_modes() {
    let mut f = fixture(false);
    f.remote.tree.get_mut(&f.old_certificate).unwrap().meta.mode = 0o666;
    f.remote.tree.get_mut(&f.old_chain).unwrap().meta.mode = 0o662;
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    assert_eq!(plan["certificate"]["mode"], 0o644);
    assert_eq!(plan["chain"]["mode"], 0o640);
}

#[tokio::test]
async fn edits_certificate_path_through_system_link_above_period() {
    let mut f = fixture(false);
    f.link("/srv/certs", "/certs");
    let alias = format!("/srv{}", f.old_certificate);
    f.config_file(Some(&alias), false);
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    assert_eq!(plan["symlinkChanges"], json!([]));
    assert_eq!(
        config_edits(&plan)[0]["after"],
        format!("  \tSSLCertificateFile \"{}\"  # leaf", f.new_certificate)
    );
}

#[tokio::test]
async fn edits_only_the_affected_vhost_when_a_system_link_is_shared() {
    let mut f = fixture(false);
    f.link("/srv/certs", "/certs");
    let other = "/certs/unrelated/site.crt";
    node(&mut f.remote, other, FileKind::File, 0o640);
    f.remote.file(
        CONF,
        format!(
            "<VirtualHost *:443>\nSSLCertificateFile \"/srv{}\"\nSSLCertificateKeyFile \"{}\"\n</VirtualHost>\n<VirtualHost *:443>\nSSLCertificateFile \"/srv{other}\"\n</VirtualHost>\n",
            f.old_certificate, f.old_key,
        ),
        false,
    );
    f.remote.dump = format!(
        "VirtualHost configuration:\n*:443 {HOST} ({CONF}:1)\n*:443 unrelated.test ({CONF}:5)\n"
    );
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    assert_eq!(plan["symlinkChanges"], json!([]));
    assert_eq!(plan["configChanges"].as_array().unwrap().len(), 1);
    let edits = config_edits(&plan);
    assert_eq!(edits.len(), 2);
    assert!(
        edits
            .iter()
            .all(|edit| edit["vhost"] == format!("{HOST}:443"))
    );
    assert_eq!(
        edits[0]["after"],
        format!("SSLCertificateFile \"{}\"", f.new_certificate)
    );
    assert_eq!(
        edits[1]["after"],
        format!("SSLCertificateKeyFile \"{}\"", f.key)
    );
}

#[tokio::test]
async fn retargets_the_matching_alias_below_a_system_link() {
    let mut f = fixture(false);
    f.link("/srv/certs", "/certs");
    let link = format!("/certs/{HOST}-current");
    f.link(&link, &format!("{HOST}-{OLD}"));
    f.config_file(Some(&format!("/srv{link}/site.crt")), false);
    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    assert_eq!(
        plan["symlinkChanges"],
        json!([{"link": link, "currentTarget": format!("{HOST}-{OLD}"), "newTarget": format!("{HOST}-{NEW}")}])
    );
}

#[tokio::test]
async fn plans_check_targets_for_concrete_names_on_each_tls_port() {
    let mut f = fixture(false);
    f.remote.dump =
        format!("VirtualHost configuration:\n*:8443 {HOST} ({CONF}:2)\n*:443 {HOST} ({CONF}:2)\n");
    let (config, _) = &f.remote.files[CONF];
    let config = String::from_utf8(config.clone()).unwrap().replace(
        "ServerName ",
        "SSLEngine on\r\nServerAlias shop.example.test SHOP.EXAMPLE.TEST *.example.test a?.example.test\r\nServerName ",
    );
    f.remote.file(CONF, config, false);

    let plan = serde_json::to_value(f.plan(f.options(false)).await.unwrap()).unwrap();
    assert_eq!(
        plan["checkTargets"],
        json!([
            {"serverName": HOST, "port": 8443},
            {"serverName": "shop.example.test", "port": 8443},
            {"serverName": HOST, "port": 443},
            {"serverName": "shop.example.test", "port": 443}
        ])
    );
}
