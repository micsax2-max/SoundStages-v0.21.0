//! Commands for the multi-sample ZoneSampler instrument editor.

use super::{CommandSpec, bad, has_selection, str_param, tracks_required};
use crate::{Engine, EngineError, Result, cmd};
use craft_audio::{AudioBuffer, BitDepth, EncodeFormat, EncodeOptions};
use serde_json::{Value, json};
use soundcraft_dsp::{GroupSpec, GroupTrigger, ZoneInstrumentSpec, ZoneSpec};
use soundcraft_model::{FileFormat, Insert, SourceId, TrackId, TrackKind};
use std::collections::HashMap;
use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;

pub const ZONE_SAMPLER: &str = "zone_sampler";
const MAX_SAMPLE_VALUES: usize = 192_000 * 600 * 2;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "mix.zone_sampler_set_spec",
            "Update ZoneSampler Instrument",
            [],
            None,
            "{track?, spec}: replaces the ZoneSampler zones & groups definition on an instrument track",
            has_selection,
            set_spec
        ),
        cmd!(
            "mix.zone_sampler_load_samples",
            "Load Samples into ZoneSampler",
            [],
            None,
            "{track?, paths: [String], group?: usize | null, root_start?: u8}: decodes audio files into the pool and maps them as zones",
            has_selection,
            load_samples
        ),
        cmd!(
            "mix.zone_sampler_set_zone_sample",
            "Set ZoneSampler Zone Audio",
            [],
            None,
            "{track?, zone_index: usize, path: String}: decodes an audio file and assigns it to an existing zone",
            has_selection,
            set_zone_sample
        ),
        cmd!(
            noundo "mix.zone_sampler_save_instrument",
            "Save ZoneSampler Instrument",
            [],
            None,
            "{track?, path: String}: saves the ZoneSampler instrument definition (.scinst JSON) to disk",
            has_selection,
            save_instrument
        ),
        cmd!(
            "mix.zone_sampler_open_instrument",
            "Open ZoneSampler Instrument",
            [],
            None,
            "{track?, path: String}: loads a .scinst JSON instrument definition and decodes its sample files",
            has_selection,
            open_instrument
        ),
        cmd!(
            "mix.zone_sampler_import_nki",
            "Import Unencrypted Kontakt .nki Instrument",
            [],
            None,
            "{track?, path: String}: parses an unencrypted .nki instrument and maps its groups and zones into ZoneSampler",
            has_selection,
            import_nki
        ),
        cmd!(
            "mix.zone_sampler_load_demo_kit",
            "Load Demo Multi-Sample Kit",
            [],
            None,
            "{track?}: synthesizes a ready-to-play multi-group drum + keys kit into ZoneSampler",
            has_selection,
            load_demo_kit
        ),
    ]
}

fn instrument_track(e: &Engine, id: &str, p: &Value) -> Result<TrackId> {
    let t = tracks_required(e, id, p)?.first().copied().ok_or_else(|| bad(id, "no track"))?;
    if e.session().track(t).map(|tr| tr.kind) != Some(TrackKind::Instrument) {
        return Err(bad(id, "only instrument tracks can host ZoneSampler"));
    }
    Ok(t)
}

fn ensure_zone_sampler<'a>(e: &'a mut Engine, id: &str, t: TrackId) -> Result<&'a mut Insert> {
    let info = soundcraft_dsp::plugin_info(ZONE_SAMPLER).ok_or_else(|| bad(id, "ZoneSampler is not available"))?;
    let tr = e.session_mut().track_mut(t).ok_or_else(|| bad(id, "no track"))?;
    let keep = tr.instrument.as_ref().is_some_and(|i| i.plugin == ZONE_SAMPLER);
    if !keep {
        let mut ins = Insert::new(ZONE_SAMPLER);
        for pi in info.params {
            ins.params.insert(pi.id.to_string(), pi.default);
        }
        tr.instrument = Some(ins);
    }
    tr.instrument.as_mut().ok_or_else(|| bad(id, "missing instrument"))
}

fn read_spec(ins: &Insert) -> ZoneInstrumentSpec {
    ins.state_bytes().as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default()
}

fn write_spec(ins: &mut Insert, spec: &ZoneInstrumentSpec) -> Result<()> {
    let bytes = serde_json::to_vec(spec).map_err(|err| EngineError::Io(format!("encode instrument: {err}")))?;
    ins.set_state_bytes(&bytes);
    Ok(())
}

fn decode_bytes_into_pool(e: &mut Engine, bytes: &[u8], name: &str, disk_path: Option<&str>) -> Result<(u64, String)> {
    let ext = Path::new(name).extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase);
    let (file, buf) = craft_audio::decode(bytes, ext.as_deref()).map_err(|err| EngineError::Io(format!("{name}: {err}")))?;
    if buf.frames() == 0 || buf.num_channels() == 0 {
        return Err(EngineError::Io(format!("{name}: no audio")));
    }
    let buf = crate::io::at_rate(buf, e.session().sample_rate.hz(), MAX_SAMPLE_VALUES)
        .map_err(|r| EngineError::Io(format!("{name}: {}", r.message("sample is too long"))))?;
    let src = crate::io::add_source(e.session_mut(), name, buf, disk_path, FileFormat::of(&file));
    Ok((src.0, name.to_string()))
}

fn decode_into_pool(e: &mut Engine, path: &str) -> Result<(u64, String)> {
    let bytes = crate::io::read_file(path)?;
    let name = Path::new(path).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("Sample");
    decode_bytes_into_pool(e, &bytes, name, Some(path))
}

fn set_spec(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_set_spec";
    let t = instrument_track(e, id, p)?;
    let spec_val = p.get("spec").ok_or_else(|| bad(id, "`spec` required"))?;
    let spec: ZoneInstrumentSpec = serde_json::from_value(spec_val.clone()).map_err(|err| bad(id, format!("invalid spec: {err}")))?;
    let ins = ensure_zone_sampler(e, id, t)?;
    write_spec(ins, &spec)?;
    Ok(json!({"track": t, "zones": spec.zones.len(), "groups": spec.groups.len()}))
}

fn load_samples(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_load_samples";
    let t = instrument_track(e, id, p)?;
    let paths: Vec<String> = p
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(|| bad(id, "`paths` array required"))?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if paths.is_empty() {
        return Err(bad(id, "`paths` must not be empty"));
    }
    let group = p.get("group").and_then(Value::as_u64).map(|g| g as usize);
    let root_override = p.get("root_start").and_then(Value::as_u64).map(|r| r.min(127) as u8);
    let stack_velocity = p.get("stack_velocity").and_then(Value::as_bool).unwrap_or(false);
    let key_lo_opt = p.get("key_lo").and_then(Value::as_u64).map(|k| k.min(127) as u8);
    let key_hi_opt = p.get("key_hi").and_then(Value::as_u64).map(|k| k.min(127) as u8);

    // Decode all files first so an error leaves the session untouched.
    let mut decoded = Vec::with_capacity(paths.len());
    for path in &paths {
        let (src_id, name) = decode_into_pool(e, path)?;
        decoded.push((src_id, name, path.clone()));
    }

    let ins = ensure_zone_sampler(e, id, t)?;
    let mut spec = read_spec(ins);
    let target_group = group.filter(|&g| g < spec.groups.len());
    let group_zones_before: Vec<&ZoneSpec> = spec.zones.iter().filter(|z| z.group == target_group).collect();
    let group_was_empty = group_zones_before.is_empty();

    // If loading into an empty Round Robin group, mirror the key/velocity layout of the first
    // sibling group in the same RR chain so GroupRR2 lands on the exact same keys as GroupRR1.
    let rr_template: Vec<(u8, u8, u8, u8, u8, bool)> = if group_was_empty
        && let Some(gi) = target_group
        && let Some(chain) = spec.groups.get(gi).map(|g| g.rr_chain).filter(|&c| c > 0)
        && let Some(sib_gi) =
            spec.groups.iter().enumerate().position(|(i, g)| i != gi && g.rr_chain == chain && spec.zones.iter().any(|z| z.group == Some(i)))
    {
        spec.zones.iter().filter(|z| z.group == Some(sib_gi)).map(|z| (z.root_key, z.key_lo, z.key_hi, z.vel_lo, z.vel_hi, z.one_shot)).collect()
    } else {
        Vec::new()
    };

    let mut next_key = root_override.unwrap_or_else(|| {
        if group_was_empty { 60 } else { group_zones_before.iter().map(|z| z.key_hi).max().unwrap_or(59).saturating_add(1).min(127) }
    });

    let multi = decoded.len() > 1 || !group_was_empty;
    let stack_root = root_override.unwrap_or(48); // C2 default when stacking velocity layers
    let stack_lo = key_lo_opt.unwrap_or(stack_root);
    let stack_hi = key_hi_opt.unwrap_or(stack_root).max(stack_lo);

    for (idx, (src_id, name, path)) in decoded.into_iter().enumerate() {
        let zone_num = spec.zones.len() + 1;
        let (root_key, key_lo, key_hi, vel_lo, vel_hi, one_shot) = if stack_velocity {
            (stack_root, stack_lo, stack_hi, 0, 127, false)
        } else if let Some(&tmpl) = rr_template.get(idx) {
            tmpl
        } else if multi {
            let k = next_key;
            next_key = next_key.saturating_add(1).min(127);
            (k, k, k, 0, 127, true)
        } else {
            (60, 48, 72, 0, 127, false)
        };
        spec.zones.push(ZoneSpec {
            name: format!("Zone #{zone_num}"),
            audio_file: name,
            source_id: Some(src_id),
            file_path: Some(path),
            root_key,
            coarse: 0,
            fine: 0,
            vol_db: 0.0,
            pan: 0,
            scale: 0,
            group: target_group,
            key_lo,
            key_hi,
            vel_lo,
            vel_hi,
            pitch_track: true,
            one_shot,
            reverse: false,
            ..ZoneSpec::default()
        });
    }

    if stack_velocity {
        // Evenly split 0..=127 velocity across zones in the SAME group sharing (stack_lo, stack_hi),
        // so Round Robin groups (GroupRR1 vs GroupRR2) keep identical velocity ranges and alternate.
        let indices: Vec<usize> = spec
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.group == target_group && z.key_lo == stack_lo && z.key_hi == stack_hi)
            .map(|(i, _)| i)
            .collect();
        let n = indices.len().max(1);
        for (layer, zi) in indices.into_iter().enumerate() {
            let lo = if layer == 0 { 0 } else { ((layer * 128) / n).min(127) as u8 };
            let hi = if layer + 1 == n { 127 } else { (((layer + 1) * 128) / n).saturating_sub(1).min(127) as u8 };
            spec.zones[zi].vel_lo = lo;
            spec.zones[zi].vel_hi = hi.max(lo);
        }
    }
    write_spec(ins, &spec)?;
    Ok(json!({"track": t, "zones": spec.zones.len()}))
}

fn set_zone_sample(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_set_zone_sample";
    let t = instrument_track(e, id, p)?;
    let zone_index = p.get("zone_index").and_then(Value::as_u64).ok_or_else(|| bad(id, "`zone_index` required"))? as usize;
    let path = str_param(p, "path").ok_or_else(|| bad(id, "`path` required"))?.to_string();
    let (src_id, name) = decode_into_pool(e, &path)?;
    let ins = ensure_zone_sampler(e, id, t)?;
    let mut spec = read_spec(ins);
    let z = spec.zones.get_mut(zone_index).ok_or_else(|| bad(id, "zone index out of range"))?;
    z.source_id = Some(src_id);
    z.audio_file = name;
    z.file_path = Some(path);
    write_spec(ins, &spec)?;
    Ok(json!({"track": t, "zone_index": zone_index}))
}

fn sanitize_entry_stem(name: &str) -> String {
    let stem = Path::new(name).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("sample");
    let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if clean.is_empty() { "sample".to_string() } else { clean }
}

fn save_instrument(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_save_instrument";
    let t = instrument_track(e, id, p)?;
    let path = str_param(p, "path").ok_or_else(|| bad(id, "`path` required"))?.to_string();
    let bundle_samples = p.get("bundle_samples").and_then(Value::as_bool).unwrap_or(true);
    let ins = e
        .session()
        .track(t)
        .and_then(|tr| tr.instrument.as_ref())
        .filter(|i| i.plugin == ZONE_SAMPLER)
        .ok_or_else(|| bad(id, "track does not have ZoneSampler loaded"))?;
    let mut spec = read_spec(ins);
    if let Some(stem) = Path::new(&path).file_stem().and_then(std::ffi::OsStr::to_str)
        && !stem.is_empty()
    {
        spec.name = stem.to_string();
    }

    if !bundle_samples {
        let bytes = serde_json::to_vec_pretty(&spec).map_err(|err| EngineError::Io(format!("encode instrument: {err}")))?;
        crate::io::write_file(&path, &bytes)?;
        return Ok(json!({"path": path, "name": spec.name, "bundled": false}));
    }

    // Write a self-contained compressed ZIP package containing `instrument.json` + lossless FLAC samples.
    let mut buf = Cursor::new(Vec::new());
    let mut zw = zip::ZipWriter::new(&mut buf);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut bundled_by_source: HashMap<u64, String> = HashMap::new();
    let mut bundled_count = 0usize;

    for (zi, z) in spec.zones.iter_mut().enumerate() {
        if let Some(sid) = z.source_id {
            if let Some(existing) = bundled_by_source.get(&sid) {
                z.file_path = Some(existing.clone());
                z.source_id = None;
                continue;
            }
            if let Some(src) = e.session().pool.get(SourceId(sid)) {
                let stem = sanitize_entry_stem(if z.audio_file.is_empty() { &z.name } else { &z.audio_file });
                // Lossless 24-bit FLAC compresses studio samples ~55-65% with zero quality loss.
                let flac_opts = EncodeOptions::new(EncodeFormat::Flac).with_bit_depth(BitDepth::Int24);
                let (entry_path, data, opts) = match craft_audio::encode(&src.buffer, &flac_opts) {
                    Ok(bytes) => (format!("samples/{zi:03}_{stem}.flac"), bytes, stored),
                    Err(_) => {
                        let wav_opts = EncodeOptions::new(EncodeFormat::Wav).with_bit_depth(BitDepth::Float32);
                        let bytes =
                            craft_audio::encode(&src.buffer, &wav_opts).map_err(|err| EngineError::Io(format!("encode sample {}: {err}", z.name)))?;
                        (format!("samples/{zi:03}_{stem}.wav"), bytes, deflated)
                    }
                };
                zw.start_file(&entry_path, opts).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
                zw.write_all(&data).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
                bundled_by_source.insert(sid, entry_path.clone());
                z.file_path = Some(entry_path);
                z.source_id = None;
                bundled_count += 1;
                continue;
            }
        }
        // Fallback: if not decoded in pool, bundle raw disk file bytes if present.
        if let Some(fp) = z.file_path.clone()
            && let Ok(raw) = crate::io::read_file(&fp)
        {
            let fname = Path::new(&fp).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("sample.wav");
            let ext = Path::new(fname).extension().and_then(std::ffi::OsStr::to_str).unwrap_or("wav");
            let stem = sanitize_entry_stem(fname);
            let entry_path = format!("samples/{zi:03}_{stem}.{ext}");
            zw.start_file(&entry_path, deflated).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
            zw.write_all(&raw).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
            z.file_path = Some(entry_path);
            z.source_id = None;
            bundled_count += 1;
        }
    }

    // Bundle custom performance wallpaper if present on disk.
    if let Some(wp) = spec.wallpaper_path.clone()
        && let Ok(img_bytes) = crate::io::read_file(&wp)
    {
        let ext = Path::new(&wp).extension().and_then(std::ffi::OsStr::to_str).unwrap_or("png").to_ascii_lowercase();
        let entry_path = format!("wallpaper.{ext}");
        zw.start_file(&entry_path, stored).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
        zw.write_all(&img_bytes).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
        spec.wallpaper_path = Some(entry_path);
    }

    let manifest = serde_json::to_vec_pretty(&spec).map_err(|err| EngineError::Io(format!("encode instrument: {err}")))?;
    zw.start_file("instrument.json", deflated).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
    zw.write_all(&manifest).map_err(|err| EngineError::Io(format!("zip write: {err}")))?;
    zw.finish().map_err(|err| EngineError::Io(format!("zip finish: {err}")))?;

    crate::io::write_file(&path, buf.get_ref())?;
    Ok(json!({"path": path, "name": spec.name, "bundled": true, "samples": bundled_count}))
}

fn open_instrument(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_open_instrument";
    let t = instrument_track(e, id, p)?;
    let path = str_param(p, "path").ok_or_else(|| bad(id, "`path` required"))?.to_string();
    let bytes = crate::io::read_file(&path)?;

    let mut spec: ZoneInstrumentSpec = if bytes.starts_with(b"PK\x03\x04") {
        // Self-contained compressed ZIP package (`instrument.json` + `samples/...`).
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).map_err(|err| EngineError::Io(format!("open package: {err}")))?;
        let mut manifest_bytes = Vec::new();
        {
            let mut mf = archive.by_name("instrument.json").map_err(|err| EngineError::Io(format!("missing instrument.json: {err}")))?;
            mf.read_to_end(&mut manifest_bytes).map_err(|err| EngineError::Io(format!("read instrument.json: {err}")))?;
        }
        let mut parsed: ZoneInstrumentSpec =
            serde_json::from_slice(&manifest_bytes).map_err(|err| EngineError::Io(format!("read instrument: {err}")))?;

        let mut decoded_entries: HashMap<String, (u64, String)> = HashMap::new();
        for z in &mut parsed.zones {
            let Some(entry_path) = z.file_path.clone() else { continue };
            if let Some((src_id, name)) = decoded_entries.get(&entry_path) {
                z.source_id = Some(*src_id);
                z.audio_file = name.clone();
                continue;
            }
            if let Ok(mut entry) = archive.by_name(&entry_path) {
                let mut sample_bytes = Vec::new();
                if entry.read_to_end(&mut sample_bytes).is_ok() {
                    let fname = Path::new(&entry_path).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("sample.flac");
                    if let Ok((src_id, name)) = decode_bytes_into_pool(e, &sample_bytes, fname, None) {
                        decoded_entries.insert(entry_path, (src_id, name.clone()));
                        z.source_id = Some(src_id);
                        z.audio_file = name;
                    }
                }
            } else if let Ok((src_id, name)) = decode_into_pool(e, &entry_path) {
                z.source_id = Some(src_id);
                z.audio_file = name;
            }
        }
        // Extract bundled wallpaper into a lightweight temp cache file so the UI can load it.
        if let Some(wp_entry) = parsed.wallpaper_path.clone()
            && let Ok(mut entry) = archive.by_name(&wp_entry)
        {
            let mut img_bytes = Vec::new();
            if entry.read_to_end(&mut img_bytes).is_ok() && !img_bytes.is_empty() {
                let cache_dir = std::env::temp_dir().join("soundstages-wallpapers");
                let _ = std::fs::create_dir_all(&cache_dir);
                let ext = Path::new(&wp_entry).extension().and_then(std::ffi::OsStr::to_str).unwrap_or("png");
                let stem = sanitize_entry_stem(&parsed.name);
                let out_wp = cache_dir.join(format!("{stem}_{}.{ext}", img_bytes.len()));
                if std::fs::write(&out_wp, &img_bytes).is_ok() {
                    parsed.wallpaper_path = Some(out_wp.to_string_lossy().to_string());
                }
            }
        }
        parsed
    } else {
        // Legacy plain-JSON `.scinst` referencing audio files on disk.
        let mut parsed: ZoneInstrumentSpec = serde_json::from_slice(&bytes).map_err(|err| EngineError::Io(format!("read instrument: {err}")))?;
        for z in &mut parsed.zones {
            if let Some(fp) = z.file_path.clone()
                && let Ok((src_id, name)) = decode_into_pool(e, &fp)
            {
                z.source_id = Some(src_id);
                z.audio_file = name;
            }
        }
        parsed
    };

    if spec.name.is_empty()
        && let Some(stem) = Path::new(&path).file_stem().and_then(std::ffi::OsStr::to_str)
    {
        spec.name = stem.to_string();
    }
    let ins = ensure_zone_sampler(e, id, t)?;
    write_spec(ins, &spec)?;
    Ok(json!({"track": t, "name": spec.name, "zones": spec.zones.len(), "groups": spec.groups.len()}))
}

fn import_nki(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_import_nki";
    let t = instrument_track(e, id, p)?;
    let path = str_param(p, "path").ok_or_else(|| bad(id, "`path` required"))?.to_string();
    let bytes = crate::io::read_file(&path)?;
    let mut imported = super::nki_import::parse_nki(&bytes, Path::new(&path)).map_err(|err| EngineError::Io(format!("import nki: {err}")))?;

    // Deduplicate sample decoding by disk path so large multi-group NKIs decode each WAV once.
    let mut decoded_by_path: HashMap<String, (u64, String)> = HashMap::new();
    for z in &mut imported.spec.zones {
        let Some(fp) = z.file_path.clone() else { continue };
        if let Some((src_id, name)) = decoded_by_path.get(&fp) {
            z.source_id = Some(*src_id);
            z.audio_file = name.clone();
            continue;
        }
        if let Ok((src_id, name)) = decode_into_pool(e, &fp) {
            decoded_by_path.insert(fp, (src_id, name.clone()));
            z.source_id = Some(src_id);
            z.audio_file = name;
        }
    }

    let ins = ensure_zone_sampler(e, id, t)?;
    write_spec(ins, &imported.spec)?;
    Ok(json!({
        "track": t,
        "name": imported.spec.name,
        "groups": imported.spec.groups.len(),
        "zones": imported.spec.zones.len(),
        "total_raw_zones": imported.total_raw_zones,
        "resolved_files": imported.resolved_files,
        "unique_samples": decoded_by_path.len(),
        "missing_samples": imported.missing_files,
    }))
}

fn synth_demo_sample(e: &mut Engine, name: &str, frames: usize, f: impl Fn(usize, f32) -> (f32, f32)) -> u64 {
    let sr = e.session().sample_rate.hz();
    let sr_f = sr as f32;
    let mut l = Vec::with_capacity(frames);
    let mut r = Vec::with_capacity(frames);
    for i in 0..frames {
        let (sl, sr_v) = f(i, sr_f);
        l.push(sl);
        r.push(sr_v);
    }
    let buf = AudioBuffer { sample_rate: sr, channels: vec![l, r] };
    crate::io::add_source(e.session_mut(), name, buf, None, FileFormat::Wav).0
}

fn load_demo_kit(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = "mix.zone_sampler_load_demo_kit";
    let t = instrument_track(e, id, p)?;
    let sr = e.session().sample_rate.hz() as usize;

    // 1. Punchy Kick (C1 = 36)
    let kick_id = synth_demo_sample(e, "Kick.wav", (sr as f32 * 0.45) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let freq = 48.0 + 130.0 * (-t * 28.0).exp();
        let env = (-t * 8.5).exp();
        let s = (std::f32::consts::TAU * freq * t).sin() * env * 0.9;
        (s, s)
    });
    // 2. Crisp Snare (D1 = 38)
    let snare_id = synth_demo_sample(e, "Snare.wav", (sr as f32 * 0.35) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let body = (std::f32::consts::TAU * 185.0 * t).sin() * (-t * 18.0).exp() * 0.55;
        let h = ((i as u32).wrapping_mul(1664525).wrapping_add(1013904223) as f32 / u32::MAX as f32) * 2.0 - 1.0;
        let noise = h * (-t * 14.0).exp() * 0.5;
        let s = (body + noise).clamp(-1.0, 1.0);
        (s, s)
    });
    // 3. Hand Clap (D#1 = 39)
    let clap_id = synth_demo_sample(e, "Clap.wav", (sr as f32 * 0.30) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let h = ((i as u32).wrapping_mul(2246822519).wrapping_add(3266489917) as f32 / u32::MAX as f32) * 2.0 - 1.0;
        let burst = if t < 0.035 { ((t * 100.0).fract() < 0.45) as i32 as f32 } else { 1.0 };
        let env = (-t * 15.0).exp() * burst;
        let s = h * env * 0.65;
        (s, s * 0.96)
    });
    // 4. Closed Hi-Hat (F#1 = 42)
    let ch_id = synth_demo_sample(e, "ClosedHat.wav", (sr as f32 * 0.12) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let h = ((i as u32).wrapping_mul(747796405).wrapping_add(2891336453) as f32 / u32::MAX as f32) * 2.0 - 1.0;
        let metal = (std::f32::consts::TAU * 6200.0 * t).sin() * 0.2 + (std::f32::consts::TAU * 8450.0 * t).sin() * 0.2;
        let s = (h * 0.55 + metal) * (-t * 42.0).exp() * 0.7;
        (s, s)
    });
    // 5. Open Hi-Hat (A#1 = 46)
    let oh_id = synth_demo_sample(e, "OpenHat.wav", (sr as f32 * 0.65) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let h = ((i as u32).wrapping_mul(747796405).wrapping_add(2891336453) as f32 / u32::MAX as f32) * 2.0 - 1.0;
        let metal = (std::f32::consts::TAU * 5900.0 * t).sin() * 0.2 + (std::f32::consts::TAU * 8100.0 * t).sin() * 0.2;
        let s = (h * 0.55 + metal) * (-t * 5.2).exp() * 0.65;
        (s, s)
    });
    // 6. Warm Electric Piano C3 (mapped C2..C6 = 48..96)
    let ep_id = synth_demo_sample(e, "ElectricPiano_C3.wav", (sr as f32 * 2.2) as usize, |i, sr_f| {
        let t = i as f32 / sr_f;
        let f0 = 261.6256;
        let attack = (t / 0.004).min(1.0);
        let fund = (std::f32::consts::TAU * f0 * t).sin() * (-t * 1.4).exp();
        let tine = (std::f32::consts::TAU * f0 * 3.0 * t).sin() * (-t * 8.5).exp() * 0.28;
        let body = (std::f32::consts::TAU * f0 * 2.0 * t).sin() * (-t * 3.2).exp() * 0.22;
        let s = (fund + tine + body) * attack * 0.55;
        (s, s)
    });

    let spec = ZoneInstrumentSpec {
        name: "Studio Kit & Keys".into(),
        groups: vec![
            GroupSpec { name: "Drums".into(), key_lo: 36, key_hi: 47, ..GroupSpec::default() },
            GroupSpec { name: "Hi-Hats".into(), key_lo: 42, key_hi: 46, exclusive: 1, ..GroupSpec::default() },
            GroupSpec { name: "Keys".into(), key_lo: 48, key_hi: 96, trigger: GroupTrigger::KeyDown, ..GroupSpec::default() },
        ],
        zones: vec![
            ZoneSpec {
                name: "Kick".into(),
                audio_file: "Kick.wav".into(),
                source_id: Some(kick_id),
                root_key: 36,
                key_lo: 36,
                key_hi: 36,
                group: Some(0),
                pitch_track: false,
                one_shot: true,
                ..ZoneSpec::default()
            },
            ZoneSpec {
                name: "Snare".into(),
                audio_file: "Snare.wav".into(),
                source_id: Some(snare_id),
                root_key: 38,
                key_lo: 38,
                key_hi: 38,
                group: Some(0),
                pitch_track: false,
                one_shot: true,
                ..ZoneSpec::default()
            },
            ZoneSpec {
                name: "Clap".into(),
                audio_file: "Clap.wav".into(),
                source_id: Some(clap_id),
                root_key: 39,
                key_lo: 39,
                key_hi: 39,
                group: Some(0),
                pitch_track: false,
                one_shot: true,
                ..ZoneSpec::default()
            },
            ZoneSpec {
                name: "Closed Hat".into(),
                audio_file: "ClosedHat.wav".into(),
                source_id: Some(ch_id),
                root_key: 42,
                key_lo: 42,
                key_hi: 42,
                group: Some(1),
                pitch_track: false,
                one_shot: true,
                ..ZoneSpec::default()
            },
            ZoneSpec {
                name: "Open Hat".into(),
                audio_file: "OpenHat.wav".into(),
                source_id: Some(oh_id),
                root_key: 46,
                key_lo: 46,
                key_hi: 46,
                group: Some(1),
                pitch_track: false,
                one_shot: true,
                ..ZoneSpec::default()
            },
            ZoneSpec {
                name: "Electric Piano".into(),
                audio_file: "ElectricPiano_C3.wav".into(),
                source_id: Some(ep_id),
                root_key: 60,
                key_lo: 48,
                key_hi: 96,
                group: Some(2),
                pitch_track: true,
                one_shot: false,
                ..ZoneSpec::default()
            },
        ],
        ..ZoneInstrumentSpec::default()
    };

    let ins = ensure_zone_sampler(e, id, t)?;
    write_spec(ins, &spec)?;
    Ok(json!({"track": t, "name": spec.name, "zones": spec.zones.len(), "groups": spec.groups.len()}))
}

#[cfg(test)]
mod tests {
    use crate::Engine;
    use serde_json::json;
    use soundcraft_midi::{Note, Sequence};
    use soundcraft_model::Clip;
    use soundcraft_time::{Range, TICKS_PER_QUARTER};

    #[test]
    fn demo_kit_renders_audible_stereo_output() {
        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        e.execute("mix.zone_sampler_load_demo_kit", &json!({"track": t.0})).unwrap();

        let mut seq = Sequence::default();
        // Trigger Kick (C1 = 36) and Electric Piano (C3 = 60)
        seq.notes.push(Note { pitch: 36, velocity: 110, release_velocity: 64, channel: 0, start: 0, length: TICKS_PER_QUARTER });
        seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: TICKS_PER_QUARTER, length: TICKS_PER_QUARTER });
        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "notes", 0, 48_000 * 2, seq));

        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 48_000), 512);
        let peak_l = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_r = out[1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak_l > 0.1 && peak_r > 0.1, "expected audible stereo output, got L={peak_l} R={peak_r}");
    }

    #[test]
    fn round_robin_groups_load_onto_same_keys_and_alternate() {
        use craft_audio::{AudioBuffer, BitDepth, EncodeFormat, EncodeOptions};
        use soundcraft_dsp::{GroupSpec, ZoneInstrumentSpec};

        let dir = std::env::temp_dir().join(format!("sc-zs-rr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write_dc = |name: &str, amp: f32| {
            let p = dir.join(name);
            let buf = AudioBuffer { sample_rate: 48_000, channels: vec![vec![amp; 4800]; 2] };
            let opts = EncodeOptions::new(EncodeFormat::Wav).with_bit_depth(BitDepth::Int16);
            std::fs::write(&p, craft_audio::encode(&buf, &opts).unwrap()).unwrap();
            p.to_string_lossy().to_string()
        };
        let p1 = write_dc("rr1.wav", 0.25);
        let p2 = write_dc("rr2.wav", 0.85);

        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        let spec = ZoneInstrumentSpec {
            name: "RR Test".into(),
            groups: vec![
                GroupSpec { name: "GroupRR1".into(), rr_chain: 1, ..GroupSpec::default() },
                GroupSpec { name: "GroupRR2".into(), rr_chain: 1, ..GroupSpec::default() },
            ],
            zones: Vec::new(),
            ..ZoneInstrumentSpec::default()
        };
        e.execute("mix.zone_sampler_set_spec", &json!({"track": t.0, "spec": spec})).unwrap();
        e.execute("mix.zone_sampler_load_samples", &json!({"track": t.0, "paths": [p1], "group": 0})).unwrap();
        e.execute("mix.zone_sampler_load_samples", &json!({"track": t.0, "paths": [p2], "group": 1})).unwrap();
        e.execute("mix.instrument_param", &json!({"track": t.0, "param": "vel_sens", "value": 0.0})).unwrap();

        let ins = e.session().track(t).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.zones.len(), 2);
        assert_eq!(loaded.zones[0].key_lo, loaded.zones[1].key_lo);
        assert_eq!(loaded.zones[0].key_hi, loaded.zones[1].key_hi);
        assert_eq!(loaded.zones[0].vel_lo, loaded.zones[1].vel_lo);
        assert_eq!(loaded.zones[0].vel_hi, loaded.zones[1].vel_hi);

        // Two C3 notes: beat 0 (t=0s) and beat 1 (t=0.5s at 120bpm).
        let mut seq = Sequence::default();
        seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: TICKS_PER_QUARTER / 4 });
        seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: TICKS_PER_QUARTER, length: TICKS_PER_QUARTER / 4 });
        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "rr", 0, 48_000 * 2, seq));

        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 48_000), 512);
        let peak_hit1 = out[0][0..12_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_hit2 = out[0][24_000..36_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak_hit2 > peak_hit1 * 2.0, "expected Hit 2 (GroupRR2) to be much louder than Hit 1 (GroupRR1): hit1={peak_hit1}, hit2={peak_hit2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mics_piano_scinst_loads_and_plays_all_88_keys() {
        use soundcraft_dsp::ZoneInstrumentSpec;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Mics Piano.scinst");
        if !path.exists() {
            return;
        }
        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        e.execute("mix.zone_sampler_open_instrument", &json!({"track": t.0, "path": path.to_string_lossy()})).unwrap();

        let ins = e.session().track(t).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.zones.len(), 31);
        assert_eq!(loaded.groups.len(), 3);
        for z in &loaded.zones {
            assert!(z.source_id.is_some(), "zone {} failed to decode audio", z.name);
        }

        // Verify all 88 piano keys (21..=108) map to a valid zone & group and render audio.
        for key in 21u8..=108 {
            let matched = loaded.zones.iter().any(|z| {
                let g_ok = z.group.and_then(|gi| loaded.groups.get(gi)).is_none_or(|g| key >= g.key_lo && key <= g.key_hi);
                g_ok && key >= z.key_lo && key <= z.key_hi
            });
            assert!(matched, "dead key MIDI {key} has no covering zone/group");
        }

        // Render a rich C-major chord across Bass, Midrange, and Treble groups.
        let mut seq = Sequence::default();
        for pitch in [36u8, 48, 52, 55, 60, 64, 67, 72] {
            seq.notes.push(Note { pitch, velocity: 96, release_velocity: 64, channel: 0, start: 0, length: TICKS_PER_QUARTER });
        }
        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "chord", 0, 48_000, seq));
        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 24_000), 512);
        let peak_l = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_r = out[1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(out[0].iter().all(|v| v.is_finite()) && out[1].iter().all(|v| v.is_finite()));
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected audible stereo piano chord: L={peak_l}, R={peak_r}");
    }

    #[test]
    fn save_and_reopen_compressed_package_bundles_samples() {
        use soundcraft_dsp::ZoneInstrumentSpec;
        let dir = std::env::temp_dir().join(format!("sc-zs-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pkg_path = dir.join("DemoBundle.scinst");

        // 1. Create Demo Kit (in-memory samples with no disk files) and save as compressed package.
        let mut e1 = Engine::new(soundcraft_model::Session::default());
        e1.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t1 = e1.session().tracks.last().unwrap().id;
        e1.execute("mix.zone_sampler_load_demo_kit", &json!({"track": t1.0})).unwrap();
        e1.execute("mix.zone_sampler_save_instrument", &json!({"track": t1.0, "path": pkg_path.to_string_lossy()})).unwrap();

        let saved_bytes = std::fs::read(&pkg_path).unwrap();
        assert!(saved_bytes.starts_with(b"PK\x03\x04"), "expected compressed ZIP package");

        // 2. Open the package in a brand-new Engine and verify all zones decode and render audio.
        let mut e2 = Engine::new(soundcraft_model::Session::default());
        e2.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t2 = e2.session().tracks.last().unwrap().id;
        e2.execute("mix.zone_sampler_open_instrument", &json!({"track": t2.0, "path": pkg_path.to_string_lossy()})).unwrap();

        let ins = e2.session().track(t2).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.zones.len(), 6);
        assert!(loaded.zones.iter().all(|z| z.source_id.is_some()));

        let mut seq = Sequence::default();
        seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: TICKS_PER_QUARTER });
        let s = e2.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t2, Clip::midi(cid, "note", 0, 48_000, seq));
        let out = soundcraft_mix::render_range(e2.session(), Range::new(0, 24_000), 512);
        let peak = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "expected audible output from reopened package, got {peak}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn acoustic_guitar_rr_builds_compressed_package_and_plays() {
        use soundcraft_dsp::ZoneInstrumentSpec;
        let samples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let pkg_path = samples_dir.join("Acoustic Guitar.scinst");
        let manifest_path = std::path::Path::new("/tmp/acoustic_guitar_manifest.scinst");

        // If staging manifest exists, build the compressed self-contained package first.
        if manifest_path.exists() {
            let mut e_build = Engine::new(soundcraft_model::Session::default());
            e_build.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
            let tb = e_build.session().tracks.last().unwrap().id;
            e_build.execute("mix.zone_sampler_open_instrument", &json!({"track": tb.0, "path": manifest_path.to_string_lossy()})).unwrap();
            e_build.execute("mix.zone_sampler_save_instrument", &json!({"track": tb.0, "path": pkg_path.to_string_lossy()})).unwrap();
        }
        if !pkg_path.exists() {
            return;
        }

        let pkg_bytes = std::fs::read(&pkg_path).unwrap();
        assert!(pkg_bytes.starts_with(b"PK\x03\x04"), "expected compressed ZIP .scinst package");

        // Reopen the compressed package in a brand-new Engine and test full fretboard + chord strum.
        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        e.execute("mix.zone_sampler_open_instrument", &json!({"track": t.0, "path": pkg_path.to_string_lossy()})).unwrap();

        let ins = e.session().track(t).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.groups.len(), 2);
        assert_eq!(loaded.groups[0].rr_chain, 1);
        assert_eq!(loaded.groups[1].rr_chain, 1);
        assert_eq!(loaded.zones.len(), 44);
        assert!(loaded.zones.iter().all(|z| z.source_id.is_some()));

        // Verify every key 36..=88 has both RR1 and RR2 coverage.
        for key in 36u8..=88 {
            for gi in 0..2 {
                let covered = loaded.zones.iter().any(|z| z.group == Some(gi) && key >= z.key_lo && key <= z.key_hi);
                assert!(covered, "key {key} missing RR group {gi}");
            }
        }

        // Render a strummed open E-major guitar chord (E2, B2, E3, G#3, B3, E4) + repeated A3 RR hits.
        let mut seq = Sequence::default();
        for (idx, pitch) in [40u8, 47, 52, 56, 59, 64].iter().enumerate() {
            seq.notes.push(Note {
                pitch: *pitch,
                velocity: 92,
                release_velocity: 64,
                channel: 0,
                start: (idx as i64) * 30,
                length: TICKS_PER_QUARTER,
            });
        }
        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "strum", 0, 48_000, seq));
        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 24_000), 512);
        let peak_l = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_r = out[1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(out[0].iter().all(|v| v.is_finite()) && out[1].iter().all(|v| v.is_finite()));
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected audible stereo guitar strum: L={peak_l}, R={peak_r}");
    }

    #[test]
    fn flutes_3_keyswitches_and_velocity_stacking_package_test() {
        use soundcraft_dsp::{GroupTrigger, ZoneInstrumentSpec};
        let samples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let pkg_path = samples_dir.join("Flutes 3.scinst");
        let manifest_path = std::path::Path::new("/tmp/flutes3_manifest.scinst");

        if manifest_path.exists() {
            let mut e_build = Engine::new(soundcraft_model::Session::default());
            e_build.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
            let tb = e_build.session().tracks.last().unwrap().id;
            e_build.execute("mix.zone_sampler_open_instrument", &json!({"track": tb.0, "path": manifest_path.to_string_lossy()})).unwrap();
            e_build.execute("mix.zone_sampler_save_instrument", &json!({"track": tb.0, "path": pkg_path.to_string_lossy()})).unwrap();
        }
        if !pkg_path.exists() {
            return;
        }

        let pkg_bytes = std::fs::read(&pkg_path).unwrap();
        assert!(pkg_bytes.starts_with(b"PK\x03\x04"), "expected compressed ZIP .scinst package");

        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        e.execute("mix.zone_sampler_open_instrument", &json!({"track": t.0, "path": pkg_path.to_string_lossy()})).unwrap();

        let ins = e.session().track(t).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.groups.len(), 12);
        assert_eq!(loaded.zones.len(), 372);
        assert!(loaded.zones.iter().all(|z| z.source_id.is_some()), "every flute sample must decode from compressed package");

        // Verify all 7 keyswitches (24..=30) cover every concert flute key B3 (59) .. C7 (96) across all velocities.
        for ks in 24u8..=30 {
            for key in 59u8..=96 {
                for vel in [20u8, 64, 110] {
                    let covered = loaded.zones.iter().any(|z| {
                        z.group.and_then(|gi| loaded.groups.get(gi)).is_some_and(|g| {
                            g.keyswitch == Some(ks)
                                && g.trigger == GroupTrigger::KeyDown
                                && key >= g.key_lo
                                && key <= g.key_hi
                                && vel >= g.vel_lo
                                && vel <= g.vel_hi
                        }) && key >= z.key_lo
                            && key <= z.key_hi
                            && vel >= z.vel_lo
                            && vel <= z.vel_hi
                    });
                    assert!(covered, "KS {ks} key {key} vel {vel} has no covering zone");
                }
            }
        }

        // Play stacked Sustain p -> mf -> f, then keyswitch to Staccato (D1=26) and Trill m2 (F1=29).
        let mut seq = Sequence::default();
        let q = TICKS_PER_QUARTER;
        seq.notes.push(Note { pitch: 24, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: q / 8 });
        seq.notes.push(Note { pitch: 72, velocity: 30, release_velocity: 64, channel: 0, start: q / 8, length: q / 2 });
        seq.notes.push(Note { pitch: 76, velocity: 64, release_velocity: 64, channel: 0, start: q, length: q / 2 });
        seq.notes.push(Note { pitch: 79, velocity: 115, release_velocity: 64, channel: 0, start: q * 2, length: q / 2 });
        seq.notes.push(Note { pitch: 26, velocity: 100, release_velocity: 64, channel: 0, start: q * 3, length: q / 8 });
        seq.notes.push(Note { pitch: 84, velocity: 100, release_velocity: 64, channel: 0, start: q * 3 + q / 8, length: q / 2 });
        seq.notes.push(Note { pitch: 29, velocity: 100, release_velocity: 64, channel: 0, start: q * 4, length: q / 8 });
        seq.notes.push(Note { pitch: 81, velocity: 96, release_velocity: 64, channel: 0, start: q * 4 + q / 8, length: q / 2 });

        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "flutes", 0, 48_000 * 3, seq));
        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 48_000 * 3), 512);
        let peak_l = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_r = out[1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(out[0].iter().all(|v| v.is_finite()) && out[1].iter().all(|v| v.is_finite()));
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected audible stereo flutes: L={peak_l}, R={peak_r}");
    }

    #[test]
    fn solo_violin_15_keyswitches_rr_and_layers_package_test() {
        use soundcraft_dsp::{GroupTrigger, ZoneInstrumentSpec};
        let samples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let pkg_path = samples_dir.join("Solo Violin.scinst");
        let manifest_path = std::path::Path::new("/tmp/violin_manifest.scinst");

        if manifest_path.exists() {
            let mut e_build = Engine::new(soundcraft_model::Session::default());
            e_build.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
            let tb = e_build.session().tracks.last().unwrap().id;
            e_build.execute("mix.zone_sampler_open_instrument", &json!({"track": tb.0, "path": manifest_path.to_string_lossy()})).unwrap();
            e_build.execute("mix.zone_sampler_save_instrument", &json!({"track": tb.0, "path": pkg_path.to_string_lossy()})).unwrap();
        }
        if !pkg_path.exists() {
            return;
        }

        let pkg_bytes = std::fs::read(&pkg_path).unwrap();
        assert!(pkg_bytes.starts_with(b"PK\x03\x04"), "expected compressed ZIP .scinst package");

        let mut e = Engine::new(soundcraft_model::Session::default());
        e.execute("track.new", &json!({"kind": "instrument", "format": "stereo"})).unwrap();
        let t = e.session().tracks.last().unwrap().id;
        e.execute("mix.zone_sampler_open_instrument", &json!({"track": t.0, "path": pkg_path.to_string_lossy()})).unwrap();

        let ins = e.session().track(t).unwrap().instrument.as_ref().unwrap();
        let loaded: ZoneInstrumentSpec = serde_json::from_slice(&ins.state_bytes().unwrap()).unwrap();
        assert_eq!(loaded.groups.len(), 27);
        assert_eq!(loaded.zones.len(), 964);
        assert_eq!(loaded.ui_controls.len(), 5);
        assert!(loaded.zones.iter().all(|z| z.source_id.is_some()), "every violin sample must decode cleanly");

        // Verify all 15 keyswitches (C-1=12 .. D0=26) cover every violin key G3 (55) .. C7 (96) across soft/mid/loud velocities.
        for ks in 12u8..=26 {
            for key in 55u8..=96 {
                for vel in [20u8, 64, 110] {
                    let covered = loaded.zones.iter().any(|z| {
                        z.group.and_then(|gi| loaded.groups.get(gi)).is_some_and(|g| {
                            g.keyswitch == Some(ks)
                                && g.trigger == GroupTrigger::KeyDown
                                && key >= g.key_lo
                                && key <= g.key_hi
                                && vel >= g.vel_lo
                                && vel <= g.vel_hi
                        }) && key >= z.key_lo
                            && key <= z.key_hi
                            && vel >= z.vel_lo
                            && vel <= z.vel_hi
                    });
                    assert!(covered, "KS {ks} key {key} vel {vel} has no covering zone");
                }
            }
        }

        // Play Sustain Vib (KS 12, p->f->ff), Staccato RR (KS 19, two rapid A4s), Pizzicato (KS 20), and Ensemble Combo (KS 26).
        let mut seq = Sequence::default();
        let q = TICKS_PER_QUARTER;
        seq.notes.push(Note { pitch: 12, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: q / 8 });
        seq.notes.push(Note { pitch: 69, velocity: 30, release_velocity: 64, channel: 0, start: q / 8, length: q / 2 });
        seq.notes.push(Note { pitch: 72, velocity: 115, release_velocity: 64, channel: 0, start: q, length: q / 2 });
        seq.notes.push(Note { pitch: 19, velocity: 100, release_velocity: 64, channel: 0, start: q * 2, length: q / 8 });
        seq.notes.push(Note { pitch: 69, velocity: 96, release_velocity: 64, channel: 0, start: q * 2 + q / 8, length: q / 4 });
        seq.notes.push(Note { pitch: 69, velocity: 96, release_velocity: 64, channel: 0, start: q * 2 + q / 2, length: q / 4 });
        seq.notes.push(Note { pitch: 20, velocity: 100, release_velocity: 64, channel: 0, start: q * 3, length: q / 8 });
        seq.notes.push(Note { pitch: 64, velocity: 100, release_velocity: 64, channel: 0, start: q * 3 + q / 8, length: q / 2 });
        seq.notes.push(Note { pitch: 26, velocity: 100, release_velocity: 64, channel: 0, start: q * 4, length: q / 8 });
        seq.notes.push(Note { pitch: 76, velocity: 100, release_velocity: 64, channel: 0, start: q * 4 + q / 8, length: q / 2 });

        let s = e.session_mut();
        let cid = s.new_clip_id();
        crate::edit::place_clip(s, t, Clip::midi(cid, "violin", 0, 48_000 * 3, seq));
        let out = soundcraft_mix::render_range(e.session(), Range::new(0, 48_000 * 3), 512);
        let peak_l = out[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peak_r = out[1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(out[0].iter().all(|v| v.is_finite()) && out[1].iter().all(|v| v.is_finite()));
        assert!(peak_l > 0.05 && peak_r > 0.05, "expected audible stereo violin: L={peak_l}, R={peak_r}");
    }

    #[test]
    fn import_real_violin_nki_parses_groups_and_zones_cleanly() {
        let nki_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Violin.nki");
        if !nki_path.exists() {
            return;
        }
        let bytes = std::fs::read(&nki_path).unwrap();
        let imported = super::super::nki_import::parse_nki(&bytes, &nki_path).unwrap();
        assert_eq!(imported.spec.name, "Violin");
        assert!(imported.total_raw_zones >= 4000, "expected full NKI zone table, got {}", imported.total_raw_zones);
        assert!(imported.resolved_files >= 4000, "expected WAV files resolved, got {}", imported.resolved_files);
        assert!(imported.spec.groups.len() >= 15, "expected >= 15 groups, got {}", imported.spec.groups.len());
    }
}
