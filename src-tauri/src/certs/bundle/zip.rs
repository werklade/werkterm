use super::{Bundle, MAX_SOURCE_BYTES, extension};
use crate::ui_error::ui_code;
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::path::Path;

const INVALID: &str = ui_code("CERT_IMPORT_ZIP_INVALID");
const MAX_ENTRIES: usize = 100;
const MAX_ENTRY_BYTES: usize = 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MASKED_HEADER: usize = 1 << 13;
const ENCRYPTED_FLAGS: usize = 1 | (1 << 6) | MASKED_HEADER;
const END: &[u8] = b"PK\x05\x06";
const CENTRAL: &[u8] = b"PK\x01\x02";
const LOCAL: &[u8] = b"PK\x03\x04";

fn u16_at(data: &[u8], offset: usize) -> usize {
    u16::from_le_bytes(
        data[offset..offset + 2]
            .try_into()
            .expect("fixed ZIP header"),
    ) as usize
}

fn u32_at(data: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(
        data[offset..offset + 4]
            .try_into()
            .expect("fixed ZIP header"),
    ) as usize
}

fn check_extra(mut data: &[u8]) -> Option<()> {
    while !data.is_empty() {
        let header = data.get(..4)?;
        if u16_at(header, 0) == 1 {
            return None;
        }
        data = data.get(4 + u16_at(header, 2)..)?;
    }
    Some(())
}

struct Entry<'a> {
    name: &'a [u8],
    compressed: &'a [u8],
    size: usize,
    crc: usize,
    method: usize,
    flags: usize,
    mode: usize,
    directory: bool,
}

#[derive(Default)]
pub(super) struct Budget {
    bytes: usize,
    entries: usize,
    inflated: usize,
}

fn entries(data: &[u8]) -> Option<Vec<Entry<'_>>> {
    if !(22..=MAX_SOURCE_BYTES as usize).contains(&data.len()) {
        return None;
    }
    (data.len().saturating_sub(22 + u16::MAX as usize)..=data.len() - 22)
        .rev()
        .filter(|&offset| {
            &data[offset..offset + 4] == END
                && offset + 22 + u16_at(data, offset + 20) == data.len()
        })
        .find_map(|end| entries_at(data, end))
}

fn entries_at(data: &[u8], end: usize) -> Option<Vec<Entry<'_>>> {
    let count = u16_at(data, end + 10);
    if u32_at(data, end + 4) != 0
        || count != u16_at(data, end + 8)
        || count > MAX_ENTRIES
        || (end >= 20 && &data[end - 20..end - 16] == b"PK\x06\x07")
    {
        return None;
    }
    let start = u32_at(data, end + 16);
    let mut central = data.get(start..end)?;
    if central.len() != u32_at(data, end + 12) {
        return None;
    }

    let mut result = Vec::with_capacity(count);
    let mut regions = Vec::with_capacity(count);
    let locals = &data[..start];
    for _ in 0..count {
        let header = central.get(..46)?;
        if &header[..4] != CENTRAL || u16_at(header, 34) != 0 {
            return None;
        }
        let name_end = 46 + u16_at(header, 28);
        let extra_end = name_end + u16_at(header, 30);
        let name = central.get(46..name_end)?;
        check_extra(central.get(name_end..extra_end)?)?;
        central = central.get(extra_end + u16_at(header, 32)..)?;

        let flags = u16_at(header, 8);
        let method = u16_at(header, 10);
        let crc = u32_at(header, 16);
        let compressed_size = u32_at(header, 20);
        let size = u32_at(header, 24);
        let offset = u32_at(header, 42);
        if [compressed_size, size, offset].contains(&(u32::MAX as usize)) {
            return None;
        }
        let local = locals.get(offset..)?;
        let local_header = local.get(..30)?;
        if &local_header[..4] != LOCAL
            || u16_at(local_header, 6) != flags
            || u16_at(local_header, 8) != method
        {
            return None;
        }
        let local_name_end = 30 + u16_at(local_header, 26);
        if flags & MASKED_HEADER == 0 && local.get(30..local_name_end)? != name {
            return None;
        }
        let body_start = local_name_end + u16_at(local_header, 28);
        check_extra(local.get(local_name_end..body_start)?)?;
        let body_end = body_start.checked_add(compressed_size)?;
        let compressed = local.get(body_start..body_end)?;
        let fields = [crc, compressed_size, size];
        let local_fields = [
            u32_at(local_header, 14),
            u32_at(local_header, 18),
            u32_at(local_header, 22),
        ];
        let mut record_end = body_end;
        if flags & 8 == 0 {
            if flags & MASKED_HEADER == 0 && local_fields != fields {
                return None;
            }
        } else {
            // Streaming writers place CRC and sizes after the compressed data.
            if flags & MASKED_HEADER == 0
                && local_fields
                    .iter()
                    .zip(fields)
                    .any(|(&local, central)| local != 0 && local != central)
            {
                return None;
            }
            let descriptor = local.get(body_end..)?;
            let matches = |bytes: &[u8]| {
                bytes.len() >= 12
                    && [u32_at(bytes, 0), u32_at(bytes, 4), u32_at(bytes, 8)] == fields
            };
            record_end += if matches(descriptor) {
                12
            } else if descriptor.strip_prefix(b"PK\x07\x08").is_some_and(matches) {
                16
            } else {
                return None;
            };
        }
        regions.push((offset, offset + record_end));
        let attrs = u32_at(header, 38);
        result.push(Entry {
            name,
            compressed,
            size,
            crc,
            method,
            flags,
            mode: (attrs >> 16) & 0o170000,
            directory: attrs & 0x10 != 0,
        });
    }
    regions.sort_unstable();
    if !central.is_empty() || regions.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return None;
    }
    Some(result)
}

fn inflate(compressed: &[u8], size: usize) -> Option<Vec<u8>> {
    // Finish must reach the end of the stream within the already bounded output buffer.
    let mut bytes = vec![0; size.max(1)];
    let mut decoder = Decompress::new(false);
    let status = decoder
        .decompress(compressed, &mut bytes, FlushDecompress::Finish)
        .ok()?;
    if status != Status::StreamEnd
        || decoder.total_in() != compressed.len() as u64
        || decoder.total_out() != size as u64
    {
        return None;
    }
    bytes.truncate(size);
    Some(bytes)
}

fn unsafe_name(name: &str) -> bool {
    name.is_empty()
        || name.starts_with(['/', '\\'])
        || name.contains('\0')
        || name
            .split(['/', '\\'])
            .any(|component| component == ".." || component.contains(':'))
}

pub(super) fn decode(data: &[u8], bundle: &mut Bundle) -> Result<(), String> {
    bundle.zip_budget.bytes += data.len();
    if bundle.zip_budget.bytes > MAX_SOURCE_BYTES as usize {
        return Err(INVALID.into());
    }
    let entries = entries(data).ok_or(INVALID)?;
    bundle.zip_budget.entries += entries.len();
    if bundle.zip_budget.entries > MAX_ENTRIES {
        return Err(INVALID.into());
    }
    for entry in entries {
        let name = String::from_utf8_lossy(entry.name);
        let reason = if entry.flags & ENCRYPTED_FLAGS != 0 {
            "encrypted"
        } else if unsafe_name(&name) {
            "unsafe_name"
        } else if entry.mode == 0o120000 {
            "symlink"
        } else if entry.directory || entry.mode == 0o040000 || name.ends_with(['/', '\\']) {
            continue;
        } else if !matches!(entry.method, 0 | 8) {
            "unsupported_method"
        } else {
            let ext = extension(Path::new(name.rsplit(['/', '\\']).next().unwrap_or(&name)));
            match ext.as_str() {
                "zip" => "nested_zip",
                "crt" | "cer" | "pem" | "txt" | "ca-bundle" | "p7b" | "p7c" => {
                    if entry.size > MAX_ENTRY_BYTES
                        || entry.size > MAX_TOTAL_BYTES - bundle.zip_budget.inflated
                    {
                        return Err(INVALID.into());
                    }
                    let inflated;
                    let bytes = if entry.method == 8 {
                        inflated = inflate(entry.compressed, entry.size).ok_or(INVALID)?;
                        &inflated
                    } else {
                        if entry.compressed.len() != entry.size {
                            return Err(INVALID.into());
                        }
                        entry.compressed
                    };
                    let mut crc = Crc::new();
                    crc.update(bytes);
                    if crc.sum() as usize != entry.crc {
                        return Err(INVALID.into());
                    }
                    bundle.zip_budget.inflated += bytes.len();
                    bundle.decode(&name, bytes)?;
                    continue;
                }
                _ => "ignored_extension",
            }
        };
        bundle.ignore(&name, reason);
    }
    Ok(())
}
