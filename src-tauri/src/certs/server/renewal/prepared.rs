//! Read-only lookup of renewals prepared on the server, for the certificate scan.
//!
//! A prepared renewal is a period folder newer than the certificate's current period that
//! holds a key and/or CSR but no certificate yet. File contents are never read.
use super::{Layout, Store, basename, install::PathCache};
use crate::certs::server::{
    ServerConfig,
    discovery::{Discovery, ReadError, child_path},
    parse::{SchemeMonth, parse_period, parse_scheme_dir, valid_path_segment},
    write::{FileKind, RemoteWrite, validate_inspect_path, validate_write_path},
};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

/// Maximum number of candidates without an issued certificate to inspect.
const MAX_CANDIDATES: usize = 8;
const MAX_INSPECTED: usize = 2 * MAX_CANDIDATES;
pub(in crate::certs::server) const PREPARED_UNREADABLE: &str = "SERVER_CERTS_PREPARED_UNREADABLE";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::certs::server) struct PreparedPeriod {
    period: String,
    key_path: Option<String>,
    csr_path: Option<String>,
}

#[derive(Default)]
pub(in crate::certs::server) struct PreparedPeriods {
    pub periods: Vec<PreparedPeriod>,
    pub had_error: bool,
}

type Listing = Vec<(String, FileKind)>;

/// Caches listings and alias resolution metadata for one scan.
pub(in crate::certs::server) struct PreparedLookup {
    listings: HashMap<String, Result<Listing, ReadError>>,
    paths: PathCache,
}

impl Default for PreparedLookup {
    fn default() -> Self {
        Self {
            listings: HashMap::new(),
            paths: PathCache::for_scan(),
        }
    }
}

/// Orders periods by end, then start month.
type Range = (SchemeMonth, SchemeMonth);

/// A prepared period is any other period that does not start before the current one. A new
/// period may end earlier than the current one (shorter maximum validity), so the end month alone
/// cannot decide.
fn newer(candidate: Range, current: Range) -> bool {
    candidate != current && candidate.0 >= current.0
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

    async fn candidate_listing(
        &mut self,
        lookup: &mut PreparedLookup,
        path: Option<&str>,
        result: &mut PreparedPeriods,
    ) -> Result<Option<Listing>, ReadError> {
        let Some(path) = path else {
            return Ok(Some(Vec::new()));
        };
        match self.prepared_listing(lookup, path).await {
            Ok(listing) => Ok(Some(listing)),
            Err(ReadError::Limit) => Err(ReadError::Limit),
            Err(_) => {
                result.had_error = true;
                Ok(None)
            }
        }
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

    /// Lists renewals prepared next to `certificate`. Paths outside the scheme folder cost no
    /// remote calls.
    pub(in crate::certs::server) async fn prepared_periods(
        &mut self,
        lookup: &mut PreparedLookup,
        config: &ServerConfig,
        certificate: &str,
        key: Option<&str>,
    ) -> Result<PreparedPeriods, ReadError> {
        if validate_write_path(certificate).is_err() {
            return Ok(PreparedPeriods::default());
        }
        let Ok(store_path) =
            Store::certificate_path(self, &mut lookup.paths, config, certificate).await
        else {
            return Ok(PreparedPeriods::default());
        };
        let Ok(Some(store)) = Store::locate(config, &store_path) else {
            return Ok(PreparedPeriods::default());
        };
        let certificate_name = basename(&store_path);
        let default_key = format!("{}.key", store.domain);
        let preferred_key = key
            .filter(|key| validate_write_path(key).is_ok())
            .map_or(default_key.as_str(), basename);
        let preferred_csr = format!("{}.csr", store.domain);
        match store.layout {
            Layout::Nested => {
                let Some(current) = parse_period(store.previous) else {
                    return Ok(PreparedPeriods::default());
                };
                let current = (current.from, current.to);
                let (Some(key_domain), Some(csr_domain), Some(cert_domain)) = (
                    child(store.key_root, store.domain),
                    child(store.csr_root, store.domain),
                    child(store.cert_root, store.domain),
                ) else {
                    return Ok(PreparedPeriods::default());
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
                    return Ok(PreparedPeriods::default());
                }
                let cert_periods = self.prepared_listing(lookup, &cert_domain).await?;
                let mut result = PreparedPeriods::default();
                let mut remaining = MAX_CANDIDATES;
                for (_, _, name) in candidates.into_iter().rev().take(MAX_INSPECTED) {
                    if remaining == 0 {
                        break;
                    }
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
                        let Some(certs) = self
                            .candidate_listing(lookup, Some(&cert_dir), &mut result)
                            .await?
                        else {
                            continue;
                        };
                        if has_certificate(&certs, certificate_name, preferred_key) {
                            continue;
                        }
                    }
                    let Some(keys) = self
                        .candidate_listing(
                            lookup,
                            is_dir(&key_periods).then_some(key_dir.as_str()),
                            &mut result,
                        )
                        .await?
                    else {
                        continue;
                    };
                    let Some(csrs) = self
                        .candidate_listing(
                            lookup,
                            is_dir(&csr_periods).then_some(csr_dir.as_str()),
                            &mut result,
                        )
                        .await?
                    else {
                        continue;
                    };
                    let key_path =
                        pick(&keys, preferred_key, ".key").and_then(|file| child(&key_dir, file));
                    let csr_path =
                        pick(&csrs, &preferred_csr, ".csr").and_then(|file| child(&csr_dir, file));
                    if key_path.is_some() || csr_path.is_some() {
                        remaining -= 1;
                        result.periods.push(PreparedPeriod {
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
                    return Ok(PreparedPeriods::default());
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
                let mut result = PreparedPeriods::default();
                let mut remaining = MAX_CANDIDATES;
                for (_, _, name) in candidates.into_iter().rev().take(MAX_INSPECTED) {
                    if remaining == 0 {
                        break;
                    }
                    let Some(dir) = child(root, &name) else {
                        continue;
                    };
                    let Some(files) = self
                        .candidate_listing(lookup, Some(&dir), &mut result)
                        .await?
                    else {
                        continue;
                    };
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
                        remaining -= 1;
                        result.periods.push(PreparedPeriod {
                            period,
                            key_path,
                            csr_path,
                        });
                    }
                }
                Ok(result)
            }
            Layout::None => Ok(PreparedPeriods::default()),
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

    fn range(name: &str) -> Range {
        let period = parse_period(name).unwrap();
        (period.from, period.to)
    }

    #[test]
    fn a_shorter_period_starting_with_the_current_one_counts_as_prepared() {
        let current = range("2026.12-2027.12");
        assert!(newer(range("2026.12-2027.06"), current));
        assert!(newer(range("2027.01-2027.06"), current));
        assert!(!newer(range("2026.12-2027.12"), current));
        assert!(!newer(range("2025.12-2026.12"), current));
        assert!(!newer(range("2026.11-2027.12"), current));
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
