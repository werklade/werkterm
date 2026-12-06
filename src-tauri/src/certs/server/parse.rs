use serde::Serialize;
use std::collections::HashMap;

const MAX_INPUT: usize = 1024 * 1024;
const MAX_VHOSTS: usize = 2000;
const MAX_FIELD: usize = 4096;
const MAX_BLOCK_LINES: usize = 20_000;
const DEFAULT_SERVER_ROOT: &str = "/etc/apache2";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ParseError {
    TooLarge,
    TooMany,
    Unterminated,
    InvalidPath,
}

impl ParseError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::TooLarge => "SERVER_CERTS_TOO_LARGE",
            Self::TooMany => "SERVER_CERTS_TOO_MANY",
            Self::Unterminated => "SERVER_CERTS_UNTERMINATED",
            Self::InvalidPath => "SERVER_CERTS_INVALID_PATH",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VhostDump {
    pub(crate) server_root: Option<String>,
    pub(crate) vhosts: Vec<VhostRef>,
    pub(crate) skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VhostRef {
    pub(crate) address: String,
    pub(crate) port: u16,
    pub(crate) server_name: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VhostTls {
    pub(crate) server_name: Option<String>,
    pub(crate) aliases: Vec<String>,
    pub(crate) ssl_engine: Option<String>,
    pub(crate) certificate_files: Vec<String>,
    pub(crate) certificate_key_files: Vec<String>,
    pub(crate) certificate_chain_files: Vec<String>,
    pub(crate) ca_certificate_files: Vec<String>,
    pub(crate) macro_uses: Vec<String>,
    pub(crate) conditional: bool,
    pub(crate) unresolved: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchemeDir {
    pub(crate) fqdn: String,
    pub(crate) from: (u16, u8),
    pub(crate) to: (u16, u8),
}

pub(super) type SchemeMonth = (u16, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum DateOrder {
    MonthFirst,
    YearFirst,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct SchemePeriodRange {
    pub from: SchemeMonth,
    pub to: SchemeMonth,
    #[serde(skip)]
    pub order: DateOrder,
}

pub(super) fn parse_period(name: &str) -> Option<SchemePeriodRange> {
    let (from, to) = name.split_once('-')?;
    let order = if from.split_once('.')?.0.len() == 2 {
        DateOrder::MonthFirst
    } else {
        DateOrder::YearFirst
    };
    let date = |value: &str| {
        let (first, second) = value.split_once('.')?;
        let date = match order {
            DateOrder::MonthFirst => year_month(second, first),
            DateOrder::YearFirst => year_month(first, second),
        }?;
        (date.0 >= 1970).then_some(date)
    };
    let (from, to) = (date(from)?, date(to)?);
    (from <= to).then_some(SchemePeriodRange { from, to, order })
}

pub(super) fn format_period(from: SchemeMonth, to: SchemeMonth, order: DateOrder) -> String {
    let date = |(year, month)| match order {
        DateOrder::MonthFirst => format!("{month:02}.{year:04}"),
        DateOrder::YearFirst => format!("{year:04}.{month:02}"),
    };
    format!("{}-{}", date(from), date(to))
}

pub(super) fn valid_path_segment(name: &str) -> bool {
    (1..=255).contains(&name.len())
        && !matches!(name, "." | "..")
        && !name.starts_with('-')
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'@' | b'+' | b'-')
        })
}

pub(crate) fn parse_vhosts_dump(output: &str) -> Result<VhostDump, ParseError> {
    check_size(output)?;
    let mut dump = VhostDump::default();
    let mut in_vhosts = false;
    let mut group_address = None;
    let mut group_default = None;
    let mut current = None;
    let mut indices = HashMap::new();

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line == "VirtualHost configuration:" {
            in_vhosts = true;
            continue;
        }
        if let Some(value) = line.strip_prefix("ServerRoot:") {
            let value = value.trim();
            let root = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            dump.server_root = Some(root)
                .filter(|root| !root.is_empty() && root.len() <= MAX_FIELD)
                .map(str::to_owned);
            in_vhosts = false;
            continue;
        }
        if !in_vhosts {
            continue;
        }

        if let Some(alias) = line
            .strip_prefix("alias ")
            .or_else(|| line.strip_prefix("wild alias "))
        {
            if let Some(index) = current {
                let vhost: &mut VhostRef = &mut dump.vhosts[index];
                let alias = alias.trim();
                if !alias.is_empty() {
                    vhost.aliases.push(alias.to_owned());
                }
            }
            continue;
        }

        let Some((head, tail)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let tail = tail.trim_start();
        let (address, port, description, is_default) = match head {
            "default" => {
                let Some(address) = group_address else {
                    continue;
                };
                (
                    address,
                    address_port(address),
                    tail.strip_prefix("server "),
                    true,
                )
            }
            "port" => {
                let Some(address) = group_address else {
                    continue;
                };
                let Some((port, description)) = tail.split_once(char::is_whitespace) else {
                    continue;
                };
                (
                    address,
                    port.parse().ok(),
                    description.trim_start().strip_prefix("namevhost "),
                    false,
                )
            }
            _ if address_port(head).is_some() || head.ends_with(":*") => {
                group_default = None;
                group_address = (tail == "is a NameVirtualHost").then_some(head);
                (head, address_port(head), Some(tail), false)
            }
            _ => continue,
        };
        current = None;
        let Some((server_name, file, line)) = description.and_then(vhost_location) else {
            continue;
        };
        if is_default {
            group_default = Some((file, line));
        }
        let Some(port) = port else {
            continue;
        };

        // Apache prints a default entry immediately before the matching namevhost.
        let key = (address, file, line);
        if let Some(&index) = indices.get(&key) {
            let vhost: &mut VhostRef = &mut dump.vhosts[index];
            vhost.is_default |= is_default;
            if !is_default {
                vhost.port = port;
            }
            current = Some(index);
            continue;
        }
        if indices.len() >= MAX_VHOSTS {
            return Err(ParseError::TooMany);
        }
        let index = dump.vhosts.len();
        indices.insert(key, index);
        current = Some(index);
        dump.vhosts.push(VhostRef {
            address: address.to_owned(),
            port,
            server_name: server_name.to_owned(),
            aliases: Vec::new(),
            file: file.to_owned(),
            line,
            is_default: group_default == Some((file, line)),
        });
    }
    let count = dump.vhosts.len();
    dump.vhosts.retain(|vhost| {
        [&vhost.address, &vhost.server_name, &vhost.file]
            .into_iter()
            .chain(&vhost.aliases)
            .all(|field| field.len() <= MAX_FIELD)
    });
    dump.skipped = count - dump.vhosts.len();
    Ok(dump)
}

fn address_port(address: &str) -> Option<u16> {
    address.rsplit_once(':')?.1.parse().ok()
}

fn vhost_location(description: &str) -> Option<(&str, &str, usize)> {
    let (name, location) = description.strip_suffix(')')?.split_once(" (")?;
    let (file, line) = location.rsplit_once(':')?;
    let line = line.parse().ok()?;
    (!name.is_empty() && !file.is_empty() && line > 0).then_some((name, file, line))
}

pub(crate) fn parse_vhost_block(
    config: &str,
    line: usize,
    server_root: Option<&str>,
) -> Result<VhostTls, ParseError> {
    parse_vhost_directives(config, line, server_root, |_, _, _, _| {})
}

pub(super) fn parse_vhost_directives(
    config: &str,
    line: usize,
    server_root: Option<&str>,
    mut visit: impl FnMut(usize, usize, bool, &str),
) -> Result<VhostTls, ParseError> {
    check_size(config)?;
    let mut sections = Vec::new();
    let mut vhost = None;
    let mut tls = VhostTls::default();

    for logical in logical_lines(config) {
        let (start, end, logical) = logical?;
        if vhost.is_none() && start > line {
            break;
        }
        if vhost.is_some_and(|(_, opening)| end - opening >= MAX_BLOCK_LINES) {
            return Err(ParseError::Unterminated);
        }

        let content = logical.trim();
        if let Some((closing, section)) = section_tag(content) {
            if closing {
                if sections
                    .last()
                    .is_some_and(|open: &String| open.eq_ignore_ascii_case(section))
                {
                    if vhost.is_some_and(|(depth, _)| depth == sections.len()) {
                        return Ok(tls);
                    }
                    sections.pop();
                }
            } else {
                sections.push(section.to_owned());
                if vhost.is_some() && section.eq_ignore_ascii_case("Macro") {
                    tls.unresolved = true;
                }
                if (start..=end).contains(&line) && section.eq_ignore_ascii_case("VirtualHost") {
                    if end - start >= MAX_BLOCK_LINES {
                        return Err(ParseError::Unterminated);
                    }
                    vhost = Some((sections.len(), start));
                    tls.conditional = sections.iter().any(|open| is_conditional(open));
                    tls.unresolved = sections
                        .iter()
                        .any(|open| open.eq_ignore_ascii_case("Macro"));
                } else if vhost.is_some() && is_conditional(section) {
                    tls.conditional = true;
                }
            }
        } else if let Some((depth, _)) = vhost {
            visit(start, end, sections.len() == depth, content);
            collect_directive(content, server_root, &mut tls);
        }
    }
    Err(ParseError::Unterminated)
}

fn logical_lines(config: &str) -> impl Iterator<Item = Result<(usize, usize, String), ParseError>> {
    let mut lines = config.lines().enumerate();
    std::iter::from_fn(move || {
        let (index, physical) = lines.next()?;
        let start = index + 1;
        let mut end = start;
        let mut part = physical.trim_start();
        let comment = part.starts_with('#');
        let mut logical = String::new();
        while let Some(prefix) = part.strip_suffix('\\') {
            if !comment {
                logical.push_str(prefix);
            }
            let Some((index, next)) = lines.next() else {
                return Some(Err(ParseError::Unterminated));
            };
            end = index + 1;
            part = next;
        }
        if !comment {
            logical.push_str(part);
        }
        Some(Ok((start, end, logical)))
    })
}

pub(super) fn global_directives(
    config: &str,
    mut visit: impl FnMut(&str),
) -> Result<(), ParseError> {
    let mut in_vhost = false;
    for logical in logical_lines(config) {
        let (_, _, logical) = logical?;
        let content = logical.trim();
        if let Some((closing, section)) = section_tag(content) {
            if section.eq_ignore_ascii_case("VirtualHost") {
                in_vhost = !closing;
            }
        } else if !in_vhost {
            visit(content);
        }
    }
    Ok(())
}

fn section_tag(content: &str) -> Option<(bool, &str)> {
    let tag = content.strip_prefix('<')?.strip_suffix('>')?;
    let (closing, tag) = tag
        .strip_prefix('/')
        .map_or((false, tag), |tag| (true, tag));
    Some((closing, tag.split_ascii_whitespace().next()?))
}

fn is_conditional(section: &str) -> bool {
    [
        "IfModule",
        "IfDefine",
        "If",
        "ElseIf",
        "Else",
        "IfVersion",
        "IfFile",
    ]
    .iter()
    .any(|name| section.eq_ignore_ascii_case(name))
}

fn collect_directive(content: &str, server_root: Option<&str>, tls: &mut VhostTls) {
    let Some((directive, rest)) = content.split_once(char::is_whitespace) else {
        return;
    };
    let paths = match directive.to_ascii_lowercase().as_str() {
        "use" => {
            let invocation = rest.trim();
            if !invocation.is_empty() {
                tls.unresolved = true;
                tls.macro_uses.push(invocation.to_owned());
            }
            return;
        }
        "define" | "undefine" => {
            tls.unresolved |= arguments(rest).iter().any(|value| value.contains("${"));
            return;
        }
        // Included files are not followed: directives in them (e.g. a key file) stay unknown.
        "include" | "includeoptional" => {
            tls.unresolved |= !rest.trim().is_empty();
            return;
        }
        "servername" | "serveralias" | "sslengine" => {
            let values = arguments(rest);
            tls.unresolved |= values.iter().any(|value| value.contains("${"));
            if directive.eq_ignore_ascii_case("ServerAlias") {
                tls.aliases.extend(values);
            } else if let Some(value) = values.into_iter().next() {
                if directive.eq_ignore_ascii_case("ServerName") {
                    tls.server_name = Some(value);
                } else {
                    tls.ssl_engine = Some(value);
                }
            }
            return;
        }
        "sslcertificatefile" => &mut tls.certificate_files,
        "sslcertificatekeyfile" => &mut tls.certificate_key_files,
        "sslcertificatechainfile" => &mut tls.certificate_chain_files,
        "sslcacertificatefile" => &mut tls.ca_certificate_files,
        _ => return,
    };
    let Some(value) = arguments(rest).into_iter().next() else {
        return;
    };
    let unresolved = value.contains("${");
    tls.unresolved |= unresolved;
    if !value.is_empty() {
        paths.push(match server_root {
            Some(root) if !unresolved && !value.starts_with('/') => {
                let root = if root.is_empty() {
                    DEFAULT_SERVER_ROOT
                } else {
                    root
                };
                format!("{}/{value}", root.trim_end_matches('/'))
            }
            _ => value,
        });
    }
}

fn arguments(mut input: &str) -> Vec<String> {
    let mut values = Vec::new();
    loop {
        input = input.trim_start();
        if input.is_empty() || input.starts_with('#') {
            return values;
        }
        let (value, end, _) = directive_argument(input);
        values.push(value);
        input = &input[end..];
    }
}

/// Parses an Apache argument and returns its byte extent and opening quote.
pub(super) fn directive_argument(input: &str) -> (String, usize, Option<char>) {
    if let Some(quote @ ('"' | '\'')) = input.chars().next() {
        let mut chars = input[1..].chars();
        let mut value = String::new();
        while let Some(ch) = chars.next() {
            if ch == quote {
                break;
            }
            if ch == '\\' && chars.as_str().starts_with([quote, '\\']) {
                value.extend(chars.next());
            } else {
                value.push(ch);
            }
        }
        (value, input.len() - chars.as_str().len(), Some(quote))
    } else {
        let end = input.find(char::is_whitespace).unwrap_or(input.len());
        (input[..end].to_owned(), end, None)
    }
}

pub(crate) fn validate_remote_path(path: &str) -> Result<String, ParseError> {
    if !path.starts_with('/') || !valid_remote_path_text(path) {
        return Err(ParseError::InvalidPath);
    }
    Ok(path.to_owned())
}

pub(super) fn valid_remote_path_text(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_FIELD && !path.chars().any(|ch| {
        ch.is_control() || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

pub(crate) fn parse_scheme_dir(name: &str) -> Option<SchemeDir> {
    let (prefix, to) = name.rsplit_once('-')?;
    let (fqdn, from) = prefix.rsplit_once('-')?;
    let (from, to) = (scheme_date(from)?, scheme_date(to)?);
    let valid_fqdn = fqdn.contains('.')
        && fqdn
            .strip_suffix('.')
            .unwrap_or(fqdn)
            .split('.')
            .all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            });
    (valid_fqdn && from <= to).then(|| SchemeDir {
        fqdn: fqdn.to_owned(),
        from,
        to,
    })
}

fn scheme_date(date: &str) -> Option<(u16, u8)> {
    let (year, month) = date.split_once('.')?;
    year_month(year, month)
}

fn year_month(year: &str, month: &str) -> Option<(u16, u8)> {
    if year.len() != 4
        || month.len() != 2
        || !year
            .bytes()
            .chain(month.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let month = month.parse().ok()?;
    (1..=12)
        .contains(&month)
        .then_some((year.parse().ok()?, month))
}

fn check_size(input: &str) -> Result<(), ParseError> {
    if input.len() > MAX_INPUT {
        Err(ParseError::TooLarge)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "VirtualHost configuration:
*:443                  is a NameVirtualHost
         default server alpha.example.test (/etc/apache2/sites-enabled/alpha.conf:2)
         port 443 namevhost alpha.example.test (/etc/apache2/sites-enabled/alpha.conf:2)
                 alias www.alpha.example.test
                 wild alias *.alpha.example.test
         port 443 namevhost beta.example.test (/etc/apache2/sites-enabled/beta.conf:1)
*:80                   redirect.example.test (/etc/apache2/sites-enabled/000-default.conf:1)
[::]:8443              gamma.example.test (/etc/apache2/sites-enabled/gamma.conf:3)
ServerRoot: \"/etc/apache2\"
Main DocumentRoot: \"/var/www/html\"
Main ErrorLog: \"/var/log/apache2/error.log\"
Mutex default: dir=\"/var/run/apache2/\" mechanism=default
PidFile: \"/var/run/apache2/apache2.pid\"
Define: DUMP_VHOSTS
User: name=\"www-data\" id=33
";

    #[test]
    fn apache_dump() {
        let dump = parse_vhosts_dump(DUMP).unwrap();
        assert_eq!(dump.server_root.as_deref(), Some("/etc/apache2"));
        assert_eq!(dump.skipped, 0);
        assert_eq!(dump.vhosts.len(), 4);
        assert_eq!(
            dump.vhosts[0],
            VhostRef {
                address: "*:443".into(),
                port: 443,
                server_name: "alpha.example.test".into(),
                aliases: vec![
                    "www.alpha.example.test".into(),
                    "*.alpha.example.test".into()
                ],
                file: "/etc/apache2/sites-enabled/alpha.conf".into(),
                line: 2,
                is_default: true,
            }
        );
        assert_eq!(dump.vhosts[1].server_name, "beta.example.test");
        assert!(!dump.vhosts[1].is_default);
        assert_eq!(dump.vhosts[2].port, 80);
        assert_eq!(dump.vhosts[3].address, "[::]:8443");
        assert_eq!(dump.vhosts[3].port, 8443);
    }

    #[test]
    fn warnings_and_http_only() {
        let output = "AH00558: apache2: Could not reliably determine the server's fully qualified domain name
*:443 unrelated.example.test (/tmp/unrelated.conf:1)
VirtualHost configuration:
*:80 redirect.example.test (/srv/apache sites/redirect.conf:1)
unexpected diagnostic
";
        let dump = parse_vhosts_dump(output).unwrap();
        assert_eq!(dump.server_root, None);
        assert_eq!(dump.vhosts.len(), 1);
        assert_eq!(dump.vhosts[0].address, "*:80");
        assert_eq!(dump.vhosts[0].file, "/srv/apache sites/redirect.conf");
    }

    #[test]
    fn grouped_ipv6_uses_explicit_port_and_keeps_distinct_bindings() {
        let dump = parse_vhosts_dump(
            "VirtualHost configuration:
[::]:443 is a NameVirtualHost
 port 8443 namevhost alpha.example.test (/tmp/alpha.conf:2)
[::1]:8443 alpha.example.test (/tmp/alpha.conf:2)
",
        )
        .unwrap();
        assert_eq!(dump.vhosts.len(), 2);
        assert_eq!(dump.vhosts[0].address, "[::]:443");
        assert_eq!(dump.vhosts[0].port, 8443);
        assert_eq!(dump.vhosts[1].address, "[::1]:8443");
    }

    #[test]
    fn grouped_wildcard_address_gets_default_port_from_namevhost() {
        let dump = parse_vhosts_dump(
            "\
VirtualHost configuration:
*:* is a NameVirtualHost
 default server alpha.example.test (/tmp/alpha.conf:2)
 port 443 namevhost alpha.example.test (/tmp/alpha.conf:2)
",
        )
        .unwrap();
        assert_eq!(dump.vhosts.len(), 1);
        assert!(dump.vhosts[0].is_default);
        assert_eq!(dump.vhosts[0].port, 443);
    }

    #[test]
    fn dump_limits() {
        let oversized = " ".repeat(MAX_INPUT + 1);
        assert_eq!(parse_vhosts_dump(&oversized), Err(ParseError::TooLarge));
        assert_eq!(
            parse_vhost_block(&oversized, 1, Some("")),
            Err(ParseError::TooLarge)
        );
        assert_eq!(ParseError::TooLarge.code(), "SERVER_CERTS_TOO_LARGE");

        let mut output = String::from("VirtualHost configuration:\n*:443 is a NameVirtualHost\n");
        for line in 1..=MAX_VHOSTS {
            output.push_str(&format!(
                " port 443 namevhost alpha.example.test (/tmp/alpha.conf:{line})\n"
            ));
        }
        assert_eq!(parse_vhosts_dump(&output).unwrap().vhosts.len(), MAX_VHOSTS);
        output.push_str(" port 443 namevhost beta.example.test (/tmp/beta.conf:1)\n");
        assert_eq!(parse_vhosts_dump(&output), Err(ParseError::TooMany));

        let long = "é".repeat(MAX_FIELD / 2 + 1);
        let output = format!(
            "VirtualHost configuration:\n\
             *:443 {long} (/tmp/alpha.conf:1)\n\
             *:443 alpha.example.test (/{long}:2)\n\
             *:443 alpha.example.test (/tmp/alpha.conf:3)\n\
             alias {long}\n\
             *:443 beta.example.test (/tmp/beta.conf:1)\n"
        );
        let dump = parse_vhosts_dump(&output).unwrap();
        assert_eq!(dump.skipped, 3);
        assert_eq!(dump.vhosts.len(), 1);
        assert_eq!(dump.vhosts[0].server_name, "beta.example.test");
    }

    #[test]
    fn tls_directives_and_nested_sections() {
        let config = r#"<VirtualHost *:443>
    # ServerName ignored.example.test
    sErVeRnAmE "alpha.example.test"
    ServerAlias www.alpha.example.test \
        "*.alpha.example.test"
    ServerAlias beta.example.test
    <IfModule mod_ssl.c>
        SSLEngine ON
        SSLCertificateFile "ssl/a \"quote\".pem"
        SSLCertificateFile "/ssl/b.pem"
        SSLCertificateKeyFile keys/a#1.pem
        <Directory "/srv/alpha">
            SSLCACertificateFile "ssl/a\\b.pem"
        </Directory>
    </IfModule>
    SSLCertificateChainFile ../chain.pem
</vIrTuAlHoSt>
"#;
        let dump = parse_vhosts_dump("ServerRoot: \"/opt/httpd/\"").unwrap();
        let tls = parse_vhost_block(
            config,
            1,
            Some(dump.server_root.as_deref().unwrap_or_default()),
        )
        .unwrap();
        assert_eq!(tls.server_name.as_deref(), Some("alpha.example.test"));
        assert_eq!(
            tls.aliases,
            [
                "www.alpha.example.test",
                "*.alpha.example.test",
                "beta.example.test"
            ]
        );
        assert_eq!(tls.ssl_engine.as_deref(), Some("ON"));
        assert_eq!(
            tls.certificate_files,
            ["/opt/httpd/ssl/a \"quote\".pem", "/ssl/b.pem"]
        );
        assert_eq!(tls.certificate_key_files, ["/opt/httpd/keys/a#1.pem"]);
        assert_eq!(tls.certificate_chain_files, ["/opt/httpd/../chain.pem"]);
        assert_eq!(tls.ca_certificate_files, [r"/opt/httpd/ssl/a\b.pem"]);
        assert!(tls.conditional);
        assert!(!tls.unresolved);
    }

    #[test]
    fn includes_inside_a_vhost_mark_it_unresolved() {
        for directive in ["Include", "IncludeOptional", "include"] {
            let config = format!(
                "<VirtualHost *:443>\nSSLCertificateFile /c/a.crt\n{directive} /etc/apache2/ssl-a.conf\n</VirtualHost>"
            );
            assert!(parse_vhost_block(&config, 1, Some("")).unwrap().unresolved);
        }
    }

    #[test]
    fn macro_and_variables_independently_mark_unresolved() {
        let config = "<VirtualHost *:443>\nUse ExampleMacro alpha.example.test\n</VirtualHost>";
        let tls = parse_vhost_block(config, 1, Some("")).unwrap();
        assert!(tls.unresolved);
        assert!(!tls.conditional);
        assert_eq!(tls.macro_uses, ["ExampleMacro alpha.example.test"]);

        let config = r#"<IfDefine SSL>
<VirtualHost *:443>
    ServerName ${HOST}
    ServerAlias www.${HOST}
    SSLEngine ${SSL}
    SSLCertificateFile "ssl/${CERT}.pem"
    SSLCertificateKeyFile ssl/key.pem
</VirtualHost>
</IfDefine>"#;
        let tls = parse_vhost_block(config, 2, Some("")).unwrap();
        assert!(tls.unresolved);
        assert!(tls.conditional);
        assert_eq!(tls.server_name.as_deref(), Some("${HOST}"));
        assert_eq!(tls.aliases, ["www.${HOST}"]);
        assert_eq!(tls.ssl_engine.as_deref(), Some("${SSL}"));
        assert_eq!(tls.certificate_files, ["ssl/${CERT}.pem"]);
        assert_eq!(tls.certificate_key_files, ["/etc/apache2/ssl/key.pem"]);
    }

    #[test]
    fn define_without_interpolation_preserves_resolution_and_comment_boundaries() {
        let config = r#"<VirtualHost *:443>
Define SITENAME "alpha # beta" # ${ignored}
UnDefine OTHER
ServerAlias "a # b" 'c \' d' # ${ignored}
SSLCertificateFile "/ssl/a#b.pem"
</VirtualHost>"#;
        let result = parse_vhost_block(config, 1, None).unwrap();
        assert!(!result.unresolved);
        assert_eq!(result.aliases, ["a # b", "c ' d"]);
        assert_eq!(result.certificate_files, ["/ssl/a#b.pem"]);
        let config = config.replace("UnDefine OTHER", "Define OTHER ${VALUE}");
        assert!(parse_vhost_block(&config, 1, None).unwrap().unresolved);
    }

    #[test]
    fn continued_comments_consume_all_continuation_lines() {
        let config = r#"<VirtualHost *:443>
    # a continued comment \
    Include unexpected.conf \
    SSLCertificateFile /ignored.crt
    SSLCertificateFile /actual.crt
</VirtualHost>"#;
        let result = parse_vhost_block(config, 1, None).unwrap();
        assert_eq!(result.certificate_files, ["/actual.crt"]);
        assert!(!result.unresolved);
    }

    #[test]
    fn line_selects_second_vhost_including_continued_opening_tag() {
        let config = r#"<VirtualHost *:443>
    ServerName alpha.example.test
    SSLCertificateFile /ssl/alpha.pem
</VirtualHost>
<VirtualHost \
    192.0.2.1:443>
    ServerName beta.example.test
    SSLEngine off
</VirtualHost>"#;
        for line in [5, 6] {
            let tls = parse_vhost_block(config, line, Some("")).unwrap();
            assert_eq!(tls.server_name.as_deref(), Some("beta.example.test"));
            assert_eq!(tls.ssl_engine.as_deref(), Some("off"));
            assert!(tls.certificate_files.is_empty());
        }
        for line in [0, 3, 10] {
            assert_eq!(
                parse_vhost_block(config, line, Some("")),
                Err(ParseError::Unterminated)
            );
        }
    }

    #[test]
    fn missing_end_and_block_line_limit() {
        assert_eq!(
            parse_vhost_block("<VirtualHost *:443>\n# </VirtualHost>", 1, Some("")),
            Err(ParseError::Unterminated)
        );
        let comments = "# comment\n".repeat(MAX_BLOCK_LINES - 2);
        let config = format!("<VirtualHost *:443>\n{comments}</VirtualHost>\n");
        assert!(parse_vhost_block(&config, 1, Some("")).is_ok());
        let config = format!("<VirtualHost *:443>\n{comments}\n</VirtualHost>\n");
        assert_eq!(
            parse_vhost_block(&config, 1, Some("")),
            Err(ParseError::Unterminated)
        );
    }

    #[test]
    fn remote_posix_paths() {
        for path in ["/", "/certs/../a b#1.pem", "//certs/a.pem"] {
            assert_eq!(validate_remote_path(path).unwrap(), path);
        }
        for path in [
            "",
            "certs/a.pem",
            "C:/certs/a.pem",
            "/a\0b",
            "/a\nb",
            "/a\rb",
            "/a\tb",
            "/a\u{85}b",
            "/a\u{061c}b",
            "/a\u{200e}b",
            "/a\u{202e}b",
            "/a\u{2069}b",
        ] {
            assert_eq!(validate_remote_path(path), Err(ParseError::InvalidPath));
        }
        let max = format!("/{}", "a".repeat(MAX_FIELD - 1));
        assert_eq!(validate_remote_path(&max).unwrap(), max);
        assert_eq!(
            validate_remote_path(&format!("{max}a")),
            Err(ParseError::InvalidPath)
        );
    }

    #[test]
    fn certificate_scheme_names() {
        assert_eq!(
            parse_scheme_dir("alpha-test.example.test-2025.07-2026.06"),
            Some(SchemeDir {
                fqdn: "alpha-test.example.test".into(),
                from: (2025, 7),
                to: (2026, 6),
            })
        );
        assert!(parse_scheme_dir("alpha.example.test-2026.06-2026.06").is_some());
        for name in [
            "alpha.example.test-2025.00-2026.06",
            "alpha.example.test-2025.07-2026.13",
            "alpha.example.test-2025.07-2025.06",
            "alpha.example.test-2025.7-2026.06",
            "alpha.example.test-025.07-2026.06",
            "-2025.07-2026.06",
        ] {
            assert_eq!(parse_scheme_dir(name), None);
        }
    }

    /// Real `apache2ctl -S` output of the WSL test bed (Ubuntu 24.04, Apache 2.4), machine name replaced.
    const TESTBED_DUMP: &str = "VirtualHost configuration:
*:80                   default.example.test (/etc/apache2/sites-enabled/000-default.conf:1)
*:8443                 is a NameVirtualHost
         default server alpha.werkterm.test (/etc/apache2/sites-enabled/alpha-werkterm-test.conf:1)
         port 8443 namevhost alpha.werkterm.test (/etc/apache2/sites-enabled/alpha-werkterm-test.conf:1)
                 alias www.alpha.werkterm.test
         port 8443 namevhost beta.werkterm.test (/etc/apache2/sites-enabled/beta-werkterm-test.conf:1)
                 alias www.beta.werkterm.test
         port 8443 namevhost delta.werkterm.test (/etc/apache2/sites-enabled/delta-werkterm-test.conf:1)
         port 8443 namevhost epsilon.werkterm.test (/etc/apache2/sites-enabled/epsilon-werkterm-test.conf:1)
         port 8443 namevhost eta.werkterm.test (/etc/apache2/sites-enabled/eta-werkterm-test.conf:1)
         port 8443 namevhost gamma.werkterm.test (/etc/apache2/sites-enabled/gamma-werkterm-test.conf:1)
                 alias www.gamma.werkterm.test
         port 8443 namevhost theta.werkterm.test (/etc/apache2/sites-enabled/theta-werkterm-test.conf:1)
                 alias www.theta.werkterm.test
ServerRoot: \"/etc/apache2\"
Main DocumentRoot: \"/var/www/html\"
Main ErrorLog: \"/var/log/apache2/error.log\"
Mutex watchdog-callback: using_defaults
Mutex ssl-stapling-refresh: using_defaults
Mutex ssl-stapling: using_defaults
Mutex ssl-cache: using_defaults
Mutex default: dir=\"/var/run/apache2/\" mechanism=default 
PidFile: \"/var/run/apache2/apache2.pid\"
Define: DUMP_VHOSTS
Define: DUMP_RUN_CFG
User: name=\"www-data\" id=33 not_used
Group: name=\"www-data\" id=33 not_used
";

    #[test]
    fn test_bed_dump() {
        let dump = parse_vhosts_dump(TESTBED_DUMP).unwrap();
        assert_eq!(dump.server_root.as_deref(), Some("/etc/apache2"));
        assert_eq!(dump.skipped, 0);
        let names: Vec<_> = dump.vhosts.iter().map(|v| v.server_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "default.example.test",
                "alpha.werkterm.test",
                "beta.werkterm.test",
                "delta.werkterm.test",
                "epsilon.werkterm.test",
                "eta.werkterm.test",
                "gamma.werkterm.test",
                "theta.werkterm.test",
            ]
        );
        assert_eq!(dump.vhosts[0].port, 80);
        let alpha = &dump.vhosts[1];
        assert!(alpha.is_default);
        assert_eq!(alpha.port, 8443);
        assert_eq!(alpha.address, "*:8443");
        assert_eq!(alpha.aliases, ["www.alpha.werkterm.test"]);
        assert_eq!(
            alpha.file,
            "/etc/apache2/sites-enabled/alpha-werkterm-test.conf"
        );
        assert_eq!(alpha.line, 1);
        assert!(dump.vhosts[2..].iter().all(|v| !v.is_default));
    }

    #[test]
    fn test_bed_blocks() {
        let eta = "<VirtualHost *:8443>
    ServerName eta.werkterm.test
    <IfModule mod_ssl.c>
    SSLEngine on
    SSLCertificateFile /etc/apache2/cer/eta.werkterm.test-current/eta.werkterm.test.crt
    SSLCertificateKeyFile /etc/apache2/cer/eta.werkterm.test-current/eta.werkterm.test.key
    SSLCertificateChainFile /etc/apache2/cer/eta.werkterm.test-current/chain.pem
    </IfModule>
</VirtualHost>
";
        let tls = parse_vhost_block(eta, 1, Some("/etc/apache2")).unwrap();
        assert_eq!(tls.server_name.as_deref(), Some("eta.werkterm.test"));
        assert_eq!(tls.ssl_engine.as_deref(), Some("on"));
        assert!(tls.conditional);
        assert!(!tls.unresolved);
        assert_eq!(
            tls.certificate_files,
            ["/etc/apache2/cer/eta.werkterm.test-current/eta.werkterm.test.crt"]
        );

        let delta = "<VirtualHost *:8443>
    ServerName epsilon.werkterm.test
    SSLEngine on
    SSLCertificateFile \"/etc/apache2/cer/delta.werkterm.test-2026.11-2027.06/delta.werkterm.test.crt\"
    SSLCertificateKeyFile \"/etc/apache2/cer/delta.werkterm.test-2026.11-2027.06/delta.werkterm.test.key\"
    SSLCertificateChainFile \"/etc/apache2/cer/delta.werkterm.test-2026.11-2027.06/chain.pem\"
</VirtualHost>
";
        let tls = parse_vhost_block(delta, 1, Some("/etc/apache2")).unwrap();
        assert!(!tls.conditional);
        assert_eq!(
            tls.certificate_key_files,
            ["/etc/apache2/cer/delta.werkterm.test-2026.11-2027.06/delta.werkterm.test.key"]
        );
        let scheme = parse_scheme_dir("delta.werkterm.test-2026.11-2027.06").unwrap();
        assert_eq!(scheme.fqdn, "delta.werkterm.test");
        assert_eq!((scheme.from, scheme.to), ((2026, 11), (2027, 6)));
        assert_eq!(parse_scheme_dir("eta.werkterm.test-current"), None);
    }
}
