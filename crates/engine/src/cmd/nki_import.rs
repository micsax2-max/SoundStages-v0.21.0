//! Pure-Rust importer for unencrypted Kontakt `.nki` instruments (Kontakt 4.2+ `hsin`/FastLZ
//! binary format and legacy XML `.nki` format) into SoundStages `ZoneInstrumentSpec`.

use soundcraft_dsp::{GroupSpec, GroupTrigger, ModSlot, ModSource, ModTarget, UiControlKind, UiControlSpec, ZoneInstrumentSpec, ZoneSpec};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Parsed `.nki` instrument ready to be decoded into the session audio pool.
pub struct ImportedNki {
    pub spec: ZoneInstrumentSpec,
    pub total_raw_zones: usize,
    pub resolved_files: usize,
    pub missing_files: usize,
}

/// Parses an unencrypted `.nki` file from `bytes` and resolves its sample paths relative to `nki_path`.
pub fn parse_nki(bytes: &[u8], nki_path: &Path) -> Result<ImportedNki, String> {
    let base_dir = nki_path.parent().unwrap_or_else(|| Path::new("."));
    let fallback_name = nki_path.file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Imported NKI").to_string();

    // Build a quick case-insensitive basename index of sibling sample folders for resilient lookup.
    let sample_index = build_sample_index(base_dir);

    if let Some(res) = try_parse_hsin_fastlz(bytes, base_dir, &sample_index, &fallback_name)? {
        return Ok(res);
    }

    if let Some(res) = try_parse_legacy_xml(bytes, base_dir, &sample_index, &fallback_name)? {
        return Ok(res);
    }

    Err("Unsupported or encrypted .nki file (only unencrypted Kontakt 1-5 .nki instruments can be imported)".into())
}

// ── FastLZ (Level 1 & Level 2) Pure-Rust Decompressor ────────────────────────

fn fastlz_decompress(src: &[u8], max_out: usize) -> Option<Vec<u8>> {
    if src.is_empty() {
        return None;
    }
    let level = (src[0] >> 5) + 1;
    let mut out = Vec::with_capacity(max_out.min(4 * 1024 * 1024));
    let mut ip = 1usize;
    let mut ctrl = usize::from(src[0] & 31);

    loop {
        if ctrl >= 32 {
            let mut len = (ctrl >> 5) - 1;
            let mut ofs = (ctrl & 31) << 8;
            if level == 2 {
                if len == 6 {
                    while ip < src.len() {
                        let code = usize::from(src[ip]);
                        ip += 1;
                        len += code;
                        if code != 255 {
                            break;
                        }
                    }
                }
                if ip >= src.len() {
                    break;
                }
                let code = usize::from(src[ip]);
                ip += 1;
                ofs += code;
                if code == 255 && (ctrl & 31) == 31 {
                    if ip + 1 >= src.len() {
                        break;
                    }
                    ofs = (usize::from(src[ip]) << 8) + usize::from(src[ip + 1]) + 8191;
                    ip += 2;
                }
            } else {
                if len == 6 {
                    if ip >= src.len() {
                        break;
                    }
                    len += usize::from(src[ip]);
                    ip += 1;
                }
                if ip >= src.len() {
                    break;
                }
                ofs += usize::from(src[ip]);
                ip += 1;
            }
            if ofs + 1 > out.len() {
                return None;
            }
            let r_start = out.len() - ofs - 1;
            len += 3;
            if out.len().saturating_add(len) > max_out.saturating_add(65_536) {
                return None;
            }
            for r in (r_start..).take(len) {
                let b = out[r];
                out.push(b);
            }
        } else {
            let lit = ctrl + 1;
            if ip + lit > src.len() {
                return None;
            }
            out.extend_from_slice(&src[ip..ip + lit]);
            ip += lit;
        }
        if ip >= src.len() {
            break;
        }
        ctrl = usize::from(src[ip]);
        ip += 1;
    }
    Some(out)
}

// ── Kontakt 4.2+ `hsin` / FastLZ Binary Parser ──────────────────────────────

fn u16_le(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_le(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn i32_le(b: &[u8], off: usize) -> Option<i32> {
    b.get(off..off + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn utf16_le_str(b: &[u8]) -> String {
    let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units)
}

fn find_fastlz_payload(bytes: &[u8]) -> Option<Vec<u8>> {
    // Locate the `hsin` container's FastLZ preset block: `<u32 uncomp_sz><u32 comp_sz><fastlz_data>`
    // right after a `DSIN` marker inside the outer `hsin` chunk.
    for pos in 0..bytes.len().saturating_sub(32) {
        if &bytes[pos..pos + 4] != b"DSIN" {
            continue;
        }
        for delta in 4..=64 {
            let hdr = pos + delta;
            if hdr + 12 > bytes.len() {
                break;
            }
            let Some(uncomp) = u32_le(bytes, hdr).map(|v| v as usize) else { continue };
            let Some(comp) = u32_le(bytes, hdr + 4).map(|v| v as usize) else { continue };
            if !(256..=64 * 1024 * 1024).contains(&uncomp) || comp < 32 || hdr + 8 + comp > bytes.len() {
                continue;
            }
            let payload = &bytes[hdr + 8..hdr + 8 + comp];
            if let Some(dec) = fastlz_decompress(payload, uncomp)
                && dec.len() == uncomp
            {
                return Some(dec);
            }
        }
    }
    None
}

fn find_bp_program_offset(dec: &[u8]) -> Option<(usize, usize)> {
    // Find top-level BProgram chunk (`0x0028`, u32 size) followed by valid sibling chunks to EOF.
    for pos in 0..dec.len().min(512).saturating_sub(8) {
        let Some(cid) = u16_le(dec, pos) else { continue };
        let Some(csz) = u32_le(dec, pos + 2).map(|v| v as usize) else { continue };
        if cid == 0x0028 && csz >= 64 && pos + 6 + csz <= dec.len() && dec.get(pos + 6) == Some(&1) {
            return Some((pos, csz));
        }
    }
    None
}

fn parse_filename_list(dec: &[u8], start_after_prog: usize) -> Vec<String> {
    let mut pos = start_after_prog;
    while pos + 6 <= dec.len() {
        let Some(cid) = u16_le(dec, pos) else { break };
        let Some(csz) = u32_le(dec, pos + 2).map(|v| v as usize) else { break };
        if pos + 6 + csz > dec.len() {
            break;
        }
        if cid == 0x004b {
            let fl = &dec[pos + 6..pos + 6 + csz];
            let Some(count) = u32_le(fl, 10).map(|v| v as usize) else { return Vec::new() };
            let mut fpos = 14usize;
            let mut out = Vec::with_capacity(count.min(16_384));
            for _ in 0..count {
                let Some(segs) = u32_le(fl, fpos).map(|v| v as usize) else { break };
                fpos += 4;
                let mut parts = Vec::with_capacity(segs.min(16));
                for _ in 0..segs {
                    if fpos + 5 > fl.len() {
                        break;
                    }
                    let _kind = fl[fpos];
                    fpos += 1;
                    let Some(slen) = u32_le(fl, fpos).map(|v| v as usize) else { break };
                    fpos += 4;
                    let byte_len = slen.saturating_mul(2);
                    if fpos + byte_len > fl.len() {
                        break;
                    }
                    parts.push(utf16_le_str(&fl[fpos..fpos + byte_len]));
                    fpos += byte_len;
                }
                out.push(parts.join("/"));
            }
            return out;
        }
        pos += 6 + csz;
    }
    Vec::new()
}

fn parse_bp_children(prog: &[u8]) -> Option<(String, Vec<(u16, usize, usize)>)> {
    let pub_len = u32_le(prog, 3)? as usize;
    let priv_off = 7 + pub_len;
    let priv_len = u32_le(prog, priv_off)? as usize;
    let priv_data = prog.get(priv_off + 4..priv_off + 4 + priv_len)?;

    // Instrument name at priv_data[0..4] = u32 char_len, UTF-16LE
    let inst_name = u32_le(priv_data, 0)
        .and_then(|n| {
            let bl = (n as usize).checked_mul(2)?;
            priv_data.get(4..4 + bl).map(utf16_le_str)
        })
        .unwrap_or_default();

    let ch_start = priv_off + 4 + priv_len + 4;
    let mut pos = ch_start;
    let mut chunks = Vec::new();
    while pos + 6 <= prog.len() {
        let cid = u16_le(prog, pos)?;
        let csz = u32_le(prog, pos + 2)? as usize;
        if cid == 0 || cid > 0x100 || pos + 6 + csz > prog.len() {
            break;
        }
        chunks.push((cid, pos + 6, csz));
        pos += 6 + csz;
    }
    Some((inst_name, chunks))
}

fn parse_groups(gl: &[u8]) -> Vec<GroupSpec> {
    let Some(g_cnt) = u32_le(gl, 0).map(|v| v as usize) else { return Vec::new() };
    let mut gpos = 4usize;
    let mut groups = Vec::with_capacity(g_cnt.min(512));

    for gi in 0..g_cnt {
        if gpos + 7 > gl.len() {
            break;
        }
        let Some(pub_len) = u32_le(gl, gpos + 3).map(|v| v as usize) else { break };
        let priv_off = gpos + 7 + pub_len;
        let Some(priv_len) = u32_le(gl, priv_off).map(|v| v as usize) else { break };
        let Some(priv_data) = gl.get(priv_off + 4..priv_off + 4 + priv_len) else { break };
        let ch_off = priv_off + 4 + priv_len;
        let Some(ch_len) = u32_le(gl, ch_off).map(|v| v as usize) else { break };
        let next_pos = ch_off + 4 + ch_len;
        if next_pos > gl.len() {
            break;
        }
        gpos = next_pos;

        let raw_name = u32_le(priv_data, 0)
            .filter(|&n| n > 0 && n < 128)
            .and_then(|n| priv_data.get(4..4 + (n as usize) * 2).map(utf16_le_str))
            .unwrap_or_else(|| format!("Group #{}", gi + 1));
        let clean_name = raw_name.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
        let name = if clean_name.is_empty() { format!("Group #{}", gi + 1) } else { clean_name };
        let lower = name.to_ascii_lowercase();
        let is_release = lower.contains("rel") || lower.contains("rt ") || lower.ends_with(" rt");

        groups.push(GroupSpec {
            name,
            trigger: if is_release { GroupTrigger::KeyRelease } else { GroupTrigger::KeyDown },
            decay_on: is_release,
            ..GroupSpec::default()
        });
    }
    groups
}

fn try_parse_hsin_fastlz(
    bytes: &[u8],
    base_dir: &Path,
    sample_index: &HashMap<String, PathBuf>,
    fallback_name: &str,
) -> Result<Option<ImportedNki>, String> {
    if !bytes.windows(4).any(|w| w == b"hsin") {
        return Ok(None);
    }
    let Some(dec) = find_fastlz_payload(bytes) else {
        return Ok(None);
    };
    let Some((prog_pos, prog_sz)) = find_bp_program_offset(&dec) else {
        return Ok(None);
    };
    let prog = &dec[prog_pos + 6..prog_pos + 6 + prog_sz];
    let filenames = parse_filename_list(&dec, prog_pos + 6 + prog_sz);
    let Some((inst_name, children)) = parse_bp_children(prog) else {
        return Ok(None);
    };

    let mut groups = Vec::new();
    let mut zones_raw: Vec<(i32, i32, u8, u8, u8, u8, u8)> = Vec::new();

    for (cid, off, sz) in children {
        let slice = &prog[off..off + sz];
        if cid == 0x0033 {
            groups = parse_groups(slice);
        } else if cid == 0x0034 {
            let Some(z_cnt) = u32_le(slice, 0).map(|v| v as usize) else { continue };
            let mut zpos = 4usize;
            for _ in 0..z_cnt {
                if zpos + 11 > slice.len() {
                    break;
                }
                let grp_id = i32_le(slice, zpos).unwrap_or(-1);
                zpos += 4;
                let Some(pub_len) = u32_le(slice, zpos + 3).map(|v| v as usize) else { break };
                let priv_off = zpos + 7 + pub_len;
                let Some(priv_len) = u32_le(slice, priv_off).map(|v| v as usize) else { break };
                let Some(priv_data) = slice.get(priv_off + 4..priv_off + 4 + priv_len) else { break };
                let ch_off = priv_off + 4 + priv_len;
                let Some(ch_len) = u32_le(slice, ch_off).map(|v| v as usize) else { break };
                let next_pos = ch_off + 4 + ch_len;
                if next_pos > slice.len() {
                    break;
                }
                zpos = next_pos;

                let vel_lo = u16_le(priv_data, 12).unwrap_or(0).min(127) as u8;
                let vel_hi = u16_le(priv_data, 14).unwrap_or(127).min(127) as u8;
                let key_lo = u16_le(priv_data, 16).unwrap_or(0).min(127) as u8;
                let key_hi = u16_le(priv_data, 18).unwrap_or(127).min(127) as u8;
                let root_key = u16_le(priv_data, 28).unwrap_or(u16::from(key_lo)).min(127) as u8;
                let file_idx = i32_le(priv_data, 48).unwrap_or(-1);
                zones_raw.push((grp_id, file_idx, key_lo, key_hi, root_key, vel_lo, vel_hi));
            }
        }
    }

    let total_raw_zones = zones_raw.len();
    let mut zones = Vec::new();
    let mut resolved_files = 0usize;
    let mut missing_files = 0usize;

    for (zi, (grp_id, file_idx, key_lo, key_hi, root_key, vel_lo, vel_hi)) in zones_raw.into_iter().enumerate() {
        let rel = usize::try_from(file_idx).ok().and_then(|i| filenames.get(i)).map(String::as_str).unwrap_or("");
        let resolved = resolve_sample_path(base_dir, rel, sample_index);
        let Some(disk_path) = resolved else {
            missing_files += 1;
            continue;
        };
        resolved_files += 1;
        let audio_file = disk_path.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("sample.wav").to_string();
        let group = usize::try_from(grp_id).ok().filter(|&g| g < groups.len());
        let name = Path::new(&audio_file).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Zone").to_string();
        zones.push(ZoneSpec {
            name: if name.is_empty() { format!("Zone #{}", zi + 1) } else { name },
            audio_file,
            source_id: None,
            file_path: Some(disk_path.to_string_lossy().to_string()),
            root_key,
            group,
            key_lo: key_lo.min(key_hi),
            key_hi: key_lo.max(key_hi),
            vel_lo: vel_lo.min(vel_hi),
            vel_hi: vel_lo.max(vel_hi),
            pitch_track: true,
            fade_in_ms: 1.5,
            fade_out_ms: 80.0,
            ..ZoneSpec::default()
        });
    }

    // Prune empty groups and remap zone group indices cleanly.
    let mut used_map: HashMap<usize, usize> = HashMap::new();
    let mut compact_groups = Vec::new();
    for z in &mut zones {
        if let Some(old_g) = z.group {
            let new_g = *used_map.entry(old_g).or_insert_with(|| {
                let idx = compact_groups.len();
                compact_groups.push(groups[old_g].clone());
                idx
            });
            z.group = Some(new_g);
        }
    }

    let name = if inst_name.trim().is_empty() { fallback_name.to_string() } else { inst_name.trim().to_string() };
    let spec = ZoneInstrumentSpec {
        name,
        groups: compact_groups,
        zones,
        mods: vec![
            ModSlot { source: ModSource::Velocity, target: ModTarget::Volume, amount: 0.55, invert: false },
            ModSlot { source: ModSource::Velocity, target: ModTarget::Cutoff, amount: 0.30, invert: false },
        ],
        ui_controls: default_perf_controls(),
        ..ZoneInstrumentSpec::default()
    };

    Ok(Some(ImportedNki { spec, total_raw_zones, resolved_files, missing_files }))
}

// ── Legacy Unencrypted XML `.nki` (Kontakt 1–4.1) ───────────────────────────

fn try_parse_legacy_xml(
    bytes: &[u8],
    base_dir: &Path,
    sample_index: &HashMap<String, PathBuf>,
    fallback_name: &str,
) -> Result<Option<ImportedNki>, String> {
    let text = if let Ok(s) = std::str::from_utf8(bytes)
        && s.contains("<K2")
    {
        s.to_string()
    } else {
        return Ok(None);
    };

    let mut zones = Vec::new();
    let mut resolved_files = 0usize;
    let mut missing_files = 0usize;
    let mut total_raw_zones = 0usize;

    for chunk in text.split("<Zone ").skip(1) {
        total_raw_zones += 1;
        let file = xml_attr(chunk, "file").unwrap_or_default();
        let Some(disk_path) = resolve_sample_path(base_dir, file, sample_index) else {
            missing_files += 1;
            continue;
        };
        resolved_files += 1;
        let key_lo = xml_attr(chunk, "lowKey").and_then(|s| s.parse::<u8>().ok()).unwrap_or(0).min(127);
        let key_hi = xml_attr(chunk, "highKey").and_then(|s| s.parse::<u8>().ok()).unwrap_or(127).min(127);
        let root_key = xml_attr(chunk, "rootKey").and_then(|s| s.parse::<u8>().ok()).unwrap_or(key_lo).min(127);
        let vel_lo = xml_attr(chunk, "lowVelocity").and_then(|s| s.parse::<u8>().ok()).unwrap_or(0).min(127);
        let vel_hi = xml_attr(chunk, "highVelocity").and_then(|s| s.parse::<u8>().ok()).unwrap_or(127).min(127);
        let audio_file = disk_path.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("sample.wav").to_string();
        let name = Path::new(&audio_file).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Zone").to_string();
        zones.push(ZoneSpec {
            name,
            audio_file,
            file_path: Some(disk_path.to_string_lossy().to_string()),
            root_key,
            key_lo: key_lo.min(key_hi),
            key_hi: key_lo.max(key_hi),
            vel_lo: vel_lo.min(vel_hi),
            vel_hi: vel_lo.max(vel_hi),
            pitch_track: true,
            ..ZoneSpec::default()
        });
    }

    if total_raw_zones == 0 {
        return Ok(None);
    }

    let spec = ZoneInstrumentSpec { name: fallback_name.to_string(), zones, ui_controls: default_perf_controls(), ..ZoneInstrumentSpec::default() };
    Ok(Some(ImportedNki { spec, total_raw_zones, resolved_files, missing_files }))
}

fn xml_attr<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let start = s.find(&needle)? + needle.len();
    let rest = s.get(start..)?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

// ── Resilient Sample Path Resolution ─────────────────────────────────────────

fn build_sample_index(base_dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let Ok(rd) = std::fs::read_dir(base_dir) else { return map };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(n) = p.file_name().and_then(std::ffi::OsStr::to_str) {
                map.entry(n.to_ascii_lowercase()).or_insert(p);
            }
        } else if p.is_dir()
            && let Ok(sub) = std::fs::read_dir(&p)
        {
            for se in sub.flatten() {
                let sp = se.path();
                if sp.is_file()
                    && let Some(n) = sp.file_name().and_then(std::ffi::OsStr::to_str)
                {
                    map.entry(n.to_ascii_lowercase()).or_insert(sp);
                }
            }
        }
    }
    map
}

fn resolve_sample_path(base_dir: &Path, raw: &str, index: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    let direct = base_dir.join(&normalized);
    if direct.is_file() {
        return Some(direct);
    }
    let fname = Path::new(&normalized).file_name().and_then(std::ffi::OsStr::to_str)?;
    index.get(&fname.to_ascii_lowercase()).cloned()
}

fn default_perf_controls() -> Vec<UiControlSpec> {
    vec![
        UiControlSpec {
            label: "Dynamics".into(),
            kind: UiControlKind::VSlider,
            param: "volume".into(),
            x: 0.14,
            y: 0.50,
            size: 136.0,
            color: [224, 184, 96],
        },
        UiControlSpec {
            label: "Tone".into(),
            kind: UiControlKind::Knob,
            param: "cutoff".into(),
            x: 0.50,
            y: 0.48,
            size: 86.0,
            color: [224, 184, 96],
        },
        UiControlSpec {
            label: "Release".into(),
            kind: UiControlKind::VSlider,
            param: "release".into(),
            x: 0.86,
            y: 0.50,
            size: 136.0,
            color: [66, 198, 242],
        },
    ]
}
