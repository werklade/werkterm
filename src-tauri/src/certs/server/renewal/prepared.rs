//! Read-only lookup of renewals prepared on the server, for the certificate scan.
//!
//! A prepared renewal is a period folder newer than the certificate's current period that
//! holds a key and/or CSR but no certificate yet. Only listings are used; files are never read.
use super::{Layout, Store, basename};
use crate::certs::server::{
    ServerConfig,
    discovery::{Discovery, ReadError, child_path},
    parse::{SchemeMonth, parse_period, parse_scheme_dir, valid_path_segment},
    write::{FileKind, RemoteWrite, validate_inspect_path, validate_write_path},
};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

/// Newest candidate periods inspected per certificate.
const MAX_CANDIDATES: usize = 8;
pub(in crate::certs::server) const PREPARED_UNREADABLE: &str = "SERVER_CERTS_PREPARED_UNREADABLE";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::certs::server) struct PreparedPeriod {
    period: String,
    key_path: Option<String>,
    csr_path: Option<String>,
}

type Listing = Vec<(String, FileKind)>;

/// Caches listings for one scan so shared folders are listed once.
#[derive(Default)]
pub(in crate::certs::server) struct PreparedLookup {
    listings: HashMap<String, Result<Listing, ReadError>>,
}

/// Orders periods by end, then start month.
type Range = (SchemeMonth, SchemeMonth);

fn newer(candidate: Range, current: Range) -> bool {
    (candidate.1, candidate.0) > (current.1, current.0)
}

fn child(parent: &str, name: &str) -> Option<String> {
    if !valid_path_segment(name) {
        return None;
    }
    let path = child_path(parent, name);
    validate_write_path(&path).ok().map(|_| path)
}

fn pick<'a>(listing: &'a Listing, preferred: &str, suffix: &str) -> Option<&'a str> {
    listing
        .iter()
        .filter(|(name, kind)| {
            *kind == FileKind::File
                && (name == preferred || name.ends_with(suffix))
                && valid_path_segment(name)
        })
        .map(|(name, _)| name.as_str())
        .min_by_key(|name| (*name != preferred, *name))
}

/// A period counts as issued once it holds the certificate name or any certificate-like file
/// (`.crt`, `.cer`, `.pem`, `.der`) other than the key and CSR, e.g. `fullchain.pem`.
fn has_certificate(listing: &Listing, certificate_name: &str, key_name: &str) -> bool {
    listing.iter().any(|(name, kind)| {
        let lower = name.to_ascii_lowercase();
        matches!(kind, FileKind::File | FileKind::Link)
            && (name == certificate_name
                || (name != key_name
                    && [".crt", ".cer", ".pem", ".der"]
                        .iter()
                        .any(|suffix| lower.ends_with(suffix))))
    })
}

impl<R: RemoteWrite> Discovery<'_, R> {
    async fn prepared_listing(
        &mut self,
        lookup: &mut PreparedLookup,
        path: &str,
    ) -> Result<Listing, ReadError> {
        if let Some(result) = lookup.listings.get(path) {
            return result.clone();
        }
        let result = self.list_counted(path).await.map(|entries| {
            entries
                .into_iter()
                .map(|entry| (entry.name, entry.meta.kind))
                .collect()
        });
        // A missing folder simply holds nothing prepared.
        let result = match result {
            Err(ReadError::NotFound) => Ok(Vec::new()),
            result => result,
        };
        lookup.listings.insert(path.to_owned(), result.clone());
        result
    }

    async fn list_counted(
        &mut self,
        path: &str,
    ) -> Result<Vec<crate::certs::server::write::FileEntry>, ReadError> {
        validate_inspect_path(path)?;
        self.count_read()?;
        match self.remote.list_files(path, false).await {
            Err(ReadError::Denied) => {
                // Do not start sudo when the read budget leaves no room for the retry.
                self.retry_budget()?;
                if !self.elevated().await {
                    return Err(ReadError::Denied);
                }
                self.count_read()?;
                self.remote.list_files(path, true).await
            }
            result => result,
        }
    }

    /// Lists renewals prepared next to `certificate`. Certificates outside the configured store
    /// layout cost no remote calls.
    pub(in crate::certs::server) async fn prepared_periods(
        &mut self,
        lookup: &mut PreparedLookup,
        config: &ServerConfig,
        certificate: &str,
        key: Option<&str>,
    ) -> Result<Vec<PreparedPeriod>, ReadError> {
        if validate_write_path(certificate).is_err() {
            return Ok(Vec::new());
        }
        let Ok(Some(store)) = Store::locate(config, certificate) else {
            return Ok(Vec::new());
        };
        let certificate_name = basename(certificate);
        let default_key = format!("{}.key", store.domain);
        let preferred_key = key
            .filter(|key| validate_write_path(key).is_ok())
            .map_or(default_key.as_str(), basename);
        let preferred_csr = format!("{}.csr", store.domain);
        match store.layout {
            Layout::Nested => {
                let Some(current) = parse_period(store.previous) else {
                    return Ok(Vec::new());
                };
                let current = (current.from, current.to);
                let (Some(key_domain), Some(csr_domain), Some(cert_domain)) = (
                    child(store.key_root, store.domain),
                    child(store.csr_root, store.domain),
                    child(store.cert_root, store.domain),
                ) else {
                    return Ok(Vec::new());
                };
                let key_periods = self.prepared_listing(lookup, &key_domain).await?;
                let csr_periods = self.prepared_listing(lookup, &csr_domain).await?;
                let mut candidates = BTreeSet::new();
                for (name, kind) in key_periods.iter().chain(&csr_periods) {
                    if *kind == FileKind::Dir
                        && let Some(range) = parse_period(name)
                        && newer((range.from, range.to), current)
                    {
                        candidates.insert((range.to, range.from, name.clone()));
                    }
                }
                if candidates.is_empty() {
                    return Ok(Vec::new());
                }
                let cert_periods = self.prepared_listing(lookup, &cert_domain).await?;
                let mut result = Vec::new();
                for (_, _, name) in candidates.into_iter().rev().take(MAX_CANDIDATES) {
                    let is_dir = |listing: &Listing| {
                        listing
                            .iter()
                            .any(|(entry, kind)| entry == &name && *kind == FileKind::Dir)
                    };
                    let (Some(key_dir), Some(csr_dir), Some(cert_dir)) = (
                        child(&key_domain, &name),
                        child(&csr_domain, &name),
                        child(&cert_domain, &name),
                    ) else {
                        continue;
                    };
                    if cert_periods.iter().any(|(entry, _)| entry == &name) {
                        if !is_dir(&cert_periods) {
                            continue;
                        }
                        let certs = self.prepared_listing(lookup, &cert_dir).await?;
                        if has_certificate(&certs, certificate_name, preferred_key) {
                            continue;
                        }
                    }
                    let keys = if is_dir(&key_periods) {
                        self.prepared_listing(lookup, &key_dir).await?
                    } else {
                        Vec::new()
                    };
                    let csrs = if is_dir(&csr_periods) {
                        self.prepared_listing(lookup, &csr_dir).await?
                    } else {
                        Vec::new()
                    };
                    let key_path =
                        pick(&keys, preferred_key, ".key").and_then(|file| child(&key_dir, file));
                    let csr_path =
                        pick(&csrs, &preferred_csr, ".csr").and_then(|file| child(&csr_dir, file));
                    if key_path.is_some() || csr_path.is_some() {
                        result.push(PreparedPeriod {
                            period: name,
                            key_path,
                            csr_path,
                        });
                    }
                }
                Ok(result)
            }
            Layout::Flat => {
                let Some(current) = parse_scheme_dir(store.previous) else {
                    return Ok(Vec::new());
                };
                let current = (current.from, current.to);
                let root = if store.cert_root.is_empty() {
                    "/"
                } else {
                    store.cert_root
                };
                let folders = self.prepared_listing(lookup, root).await?;
                let mut candidates = BTreeSet::new();
                for (name, kind) in &folders {
                    if *kind == FileKind::Dir
                        && let Some(scheme) = parse_scheme_dir(name)
                        && scheme.fqdn == store.domain
                        && newer((scheme.from, scheme.to), current)
                    {
                        candidates.insert((scheme.to, scheme.from, name.clone()));
                    }
                }
                let mut result = Vec::new();
                for (_, _, name) in candidates.into_iter().rev().take(MAX_CANDIDATES) {
                    let Some(dir) = child(root, &name) else {
                        continue;
                    };
                    let files = self.prepared_listing(lookup, &dir).await?;
                    if has_certificate(&files, certificate_name, preferred_key) {
                        continue;
                    }
                    let key_path =
                        pick(&files, preferred_key, ".key").and_then(|file| child(&dir, file));
                    let csr_path =
                        pick(&files, &preferred_csr, ".csr").and_then(|file| child(&dir, file));
                    if key_path.is_some() || csr_path.is_some() {
                        let period = name
                            .strip_prefix(store.domain)
                            .and_then(|rest| rest.strip_prefix('-'))
                            .unwrap_or(&name)
                            .to_owned();
                        result.push(PreparedPeriod {
                            period,
                            key_path,
                            csr_path,
                        });
                    }
                }
                Ok(result)
            }
            Layout::None => Ok(Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(names: &[&str]) -> Listing {
        names
            .iter()
            .map(|name| ((*name).to_owned(), FileKind::File))
            .collect()
    }

    #[test]
    fn certificate_like_files_other_than_the_key_mark_a_period_as_issued() {
        assert!(has_certificate(
            &listing(&["fullchain.pem", "site.key"]),
            "cert.pem",
            "site.key"
        ));
        assert!(has_certificate(
            &listing(&["x.CRT"]),
            "cert.pem",
            "site.key"
        ));
        assert!(!has_certificate(
            &listing(&["site.pem", "site.csr"]),
            "cert.pem",
            "site.pem"
        ));
        assert!(!has_certificate(
            &listing(&["site.key", "site.csr"]),
            "cert.pem",
            "site.key"
        ));
    }
}
