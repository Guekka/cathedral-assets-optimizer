use std::{collections::BTreeMap, fs, path::Path};

use color_eyre::eyre::{Result, WrapErr};

const HEADER_SIZE: usize = 24;
const FIELD_HEADER_SIZE: usize = 6;
const REASONABLE_MAX_PATH: usize = 2048;

const TES4: &[u8; 4] = b"TES4";
const GRUP: &[u8; 4] = b"GRUP";
const HDPT: &[u8; 4] = b"HDPT";
const MODL: &[u8; 4] = b"MODL";
const LTEX: &[u8; 4] = b"LTEX";
const TNAM: &[u8; 4] = b"TNAM";
const TXST: &[u8; 4] = b"TXST";
const TX00: &[u8; 4] = b"TX00";

#[derive(Clone, Copy)]
struct Header {
    kind: [u8; 4],
    size: usize,
    label: [u8; 4],
    record_id: u32,
}

/// Reads headpart mesh paths from a plugin file.
///
/// # Errors
/// Returns a report if the plugin cannot be read from disk.
pub fn list_headparts(path: impl AsRef<Path>) -> Result<Vec<String>> {
    let path = path.as_ref();
    let data = fs::read(path).wrap_err_with(|| format!("reading plugin {}", path.display()))?;
    Ok(list_headparts_bytes(&data))
}

/// Reads headpart mesh paths from plugin bytes.
#[must_use]
pub fn list_headparts_bytes(data: &[u8]) -> Vec<String> {
    let mut output = Vec::new();
    for (group, start, end) in top_level_groups(data) {
        if group.label != *HDPT {
            continue;
        }

        let mut offset = start;
        while offset < end {
            let Some(record) = read_header(data, offset) else {
                break;
            };
            let Some(record_end) = checked_record_end(offset, record.size, end) else {
                break;
            };
            let mut field_offset = offset + HEADER_SIZE;
            while field_offset < record_end {
                let Some((field_type, size, payload)) = read_field(data, field_offset, record_end)
                else {
                    break;
                };
                let field_end = payload + size;
                if field_type == *MODL && size <= REASONABLE_MAX_PATH {
                    output.push(canonize_path(&data[payload..field_end], b"meshes/"));
                }
                field_offset = field_end;
            }
            offset = record_end;
        }
    }

    output.sort_unstable();
    output.dedup();
    output
}

/// Reads landscape diffuse textures from a plugin file.
///
/// # Errors
/// Returns a report if the plugin cannot be read from disk.
pub fn list_landscape_textures(path: impl AsRef<Path>) -> Result<Vec<String>> {
    let path = path.as_ref();
    let data = fs::read(path).wrap_err_with(|| format!("reading plugin {}", path.display()))?;
    Ok(list_landscape_textures_bytes(&data))
}

/// Reads landscape diffuse textures from plugin bytes.
#[must_use]
pub fn list_landscape_textures_bytes(data: &[u8]) -> Vec<String> {
    let mut form_ids = Vec::new();
    let mut textures = BTreeMap::new();

    for (group, start, end) in top_level_groups(data) {
        if group.label != *LTEX && group.label != *TXST {
            continue;
        }

        let mut offset = start;
        while offset < end {
            let Some(record) = read_header(data, offset) else {
                break;
            };
            let Some(record_end) = checked_record_end(offset, record.size, end) else {
                break;
            };
            let mut field_offset = offset + HEADER_SIZE;
            while field_offset < record_end {
                let Some((field_type, size, payload)) = read_field(data, field_offset, record_end)
                else {
                    break;
                };
                let field_end = payload + size;
                if group.label == *LTEX && field_type == *TNAM {
                    if size > 0 {
                        let mut form_id = [0_u8; 4];
                        let copy_len = size.min(form_id.len());
                        form_id[..copy_len].copy_from_slice(&data[payload..payload + copy_len]);
                        form_ids.push(u32::from_le_bytes(form_id));
                    }
                } else if group.label == *TXST && field_type == *TX00 && size <= REASONABLE_MAX_PATH
                {
                    textures
                        .entry(record.record_id)
                        .or_insert_with(|| canonize_path(&data[payload..field_end], b"textures/"));
                }
                field_offset = field_end;
            }
            offset = record_end;
        }
    }

    let mut output = form_ids
        .into_iter()
        .filter_map(|form_id| textures.get(&form_id).cloned())
        .collect::<Vec<_>>();
    output.sort_unstable();
    output.dedup();
    output
}

fn read_header(data: &[u8], offset: usize) -> Option<Header> {
    let end = offset.checked_add(HEADER_SIZE)?;
    let bytes = data.get(offset..end)?;
    Some(Header {
        kind: bytes[0..4].try_into().ok()?,
        size: u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize,
        label: bytes[8..12].try_into().ok()?,
        record_id: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
    })
}

fn top_level_groups(data: &[u8]) -> Vec<(Header, usize, usize)> {
    let Some(tes4) = read_header(data, 0) else {
        return Vec::new();
    };
    if tes4.kind != *TES4 {
        return Vec::new();
    }

    let Some(mut offset) = HEADER_SIZE.checked_add(tes4.size) else {
        return Vec::new();
    };
    let mut groups = Vec::new();
    while let Some(group) = read_header(data, offset) {
        if group.kind != *GRUP || group.size < HEADER_SIZE {
            break;
        }
        let Some(end) = offset.checked_add(group.size) else {
            break;
        };
        if end > data.len() {
            break;
        }
        groups.push((group, offset + HEADER_SIZE, end));
        offset = end;
    }
    groups
}

fn checked_record_end(offset: usize, data_size: usize, group_end: usize) -> Option<usize> {
    let end = offset.checked_add(HEADER_SIZE)?.checked_add(data_size)?;
    (end <= group_end).then_some(end)
}

fn read_field(data: &[u8], offset: usize, record_end: usize) -> Option<([u8; 4], usize, usize)> {
    let header_end = offset.checked_add(FIELD_HEADER_SIZE)?;
    if header_end > record_end {
        return None;
    }
    let kind = data.get(offset..offset + 4)?.try_into().ok()?;
    let size = u16::from_le_bytes(data.get(offset + 4..header_end)?.try_into().ok()?) as usize;
    let payload_end = header_end.checked_add(size)?;
    (payload_end <= record_end).then_some((kind, size, header_end))
}

fn canonize_path(raw: &[u8], prefix: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let lowered = text.to_lowercase().replace('\\', "/");
    let trimmed =
        lowered.trim_matches(|character: char| character.is_whitespace() || character == '\0');
    let prefix = std::str::from_utf8(prefix).expect("ASCII path prefix");
    match trimmed.find(prefix) {
        Some(index) => trimmed[index + prefix.len()..].to_owned(),
        None => trimmed.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{canonize_path, list_headparts_bytes, list_landscape_textures_bytes};

    #[test]
    fn canonicalizes_plugin_asset_paths() {
        assert_eq!(
            canonize_path(b"  Meshes\\Actors\\Human.NIF\0", b"meshes/"),
            "actors/human.nif"
        );
        assert_eq!(
            canonize_path(b"textures\\landscape.dds\0", b"textures/"),
            "landscape.dds"
        );
    }

    #[test]
    fn malformed_and_non_plugin_bytes_return_empty_lists() {
        assert_eq!(list_headparts_bytes(b"not a plugin"), Vec::<String>::new());
        assert_eq!(
            list_landscape_textures_bytes(b"not a plugin"),
            Vec::<String>::new()
        );
    }
}
