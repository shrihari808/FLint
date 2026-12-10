use crate::FlpError;
use flint_core::{
    ArrangementInfo, ChannelInfo, FlintInstance, MixerInsertInfo, PatternInfo, ProjectManifest,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

// FLP Event IDs (verified against FL Studio 24.2.2 and PyFLP specification)
const BYTE_TIME_SIG_NUM: u8 = 17;
const BYTE_TIME_SIG_DEN: u8 = 18;

const WORD_NEW_CHAN: u8 = 64;
const WORD_NEW_PAT: u8 = 65;
const WORD_COARSE_TEMPO: u8 = 66;
const WORD_SLOT_INDEX: u8 = 98;
/// `ArrangementID.New` (WORD + 35) in PyFLP - starts a new playlist arrangement (FL 12.9+).
const WORD_NEW_ARRANGEMENT: u8 = 99;

const DWORD_FINE_TEMPO: u8 = 156;

const TEXT_PAT_NAME: u8 = 193;
const TEXT_TITLE: u8 = 194;
const TEXT_SAMPLE_PATH: u8 = 196;
const TEXT_VERSION: u8 = 199;
const TEXT_PLUGIN_NAME: u8 = 201;
const TEXT_DATA_PATH: u8 = 202;
const TEXT_DISPLAY_NAME: u8 = 203;
const TEXT_INSERT_NAME: u8 = 204;

/// FL Studio's settings for a plugin's window and wrapper (position, detached, minimized,
/// ...), saved just before the plugin's own state.
const DATA_PLUGIN_WRAPPER: u8 = 212;
const DATA_PLUGIN_STATE: u8 = 213;
const DATA_PATTERN_NOTES: u8 = 224;
/// Every mixer insert's parameters (fader, pan, EQ, routing, slot mix), 12-byte records.
const DATA_MIXER_PARAMS: u8 = 225;
/// `ArrangementID.Playlist` (DATA + 25) in PyFLP - packed playlist clip records.
const DATA_PLAYLIST_ITEMS: u8 = 233;
/// An automation clip channel's points and tension.
const DATA_AUTOMATION: u8 = 234;
const DATA_INSERT_PARAMS: u8 = 236;
/// `ArrangementID.Name` (TEXT + 49) in PyFLP.
const TEXT_ARRANGEMENT_NAME: u8 = 241;

/// Audio file extensions we look for when scanning native plugin state for embedded sample paths.
const AUDIO_EXTENSIONS: &[&str] = &[
    ".wav", ".mp3", ".flac", ".ogg", ".aif", ".aiff", ".wv", ".rex", ".rx2", ".sf2",
];

/// Size of a single note record in `DATA_PATTERN_NOTES` (FL Studio 20+).
const NOTE_RECORD_BYTES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseContext {
    Project,
    Channel(u16),
    MixerInsert(u16),
}

#[derive(Debug, Default)]
struct ChannelBuilder {
    index: u16,
    name: String,
    plugin_name: Option<String>,
    wrapped_plugin_name: Option<String>,
    sample_path: Option<String>,
    plugin_state_hash: Option<String>,
    automation_hash: Option<String>,
}

#[derive(Debug, Default)]
struct ArrangementBuilder {
    index: u16,
    name: String,
    playlist_bytes: usize,
    playlist_hash: String,
}

#[derive(Debug, Default)]
struct PatternBuilder {
    index: u16,
    name: String,
    note_count: usize,
    notes_hash: String,
}

#[derive(Debug, Default)]
struct MixerInsertBuilder {
    index: u16,
    name: String,
    fx_plugins: Vec<String>,
    fx_state_hashes: Vec<String>,
}

/// One insert's settings from the mixer parameters event.
#[derive(Debug, Default)]
struct MixerLevels {
    volume: Option<i32>,
    pan: Option<i32>,
    /// The other parameters (EQ, effect slot on/off and mix, stereo separation), as
    /// (id, slot, value) bytes in file order.
    other: Vec<u8>,
}

/// Mixer parameter ids (the record's 5th byte) FLint reports by name.
const MIXER_PARAM_VOLUME: u8 = 192;
const MIXER_PARAM_PAN: u8 = 193;

/// Read the mixer parameters event: records of 4 unknown bytes, a parameter id, 1 unknown
/// byte, a u16 holding the insert (bits 6..13) and the effect slot (bits 0..5), and an i32
/// value.
fn parse_mixer_params(payload: &[u8], out: &mut BTreeMap<u16, MixerLevels>) {
    for rec in payload.as_chunks::<12>().0 {
        let id = rec[4];
        let channel_data = u16::from_le_bytes([rec[6], rec[7]]);
        let insert = (channel_data >> 6) & 0x7F;
        let slot = (channel_data & 0x3F) as u8;
        let value = i32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]);
        let levels = out.entry(insert).or_default();
        match id {
            MIXER_PARAM_VOLUME => levels.volume = Some(value),
            MIXER_PARAM_PAN => levels.pan = Some(value),
            // Routing levels (64..=191) are left out: one per possible target, rarely changed
            // on purpose, and not worth a line in every diff.
            64..=191 => {}
            _ => {
                levels.other.push(id);
                levels.other.push(slot);
                levels.other.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
}

#[derive(Debug, Default)]
struct PendingSlot {
    plugin_name: Option<String>,
    display_name: Option<String>,
    wrapped_plugin_name: Option<String>,
    state_hash: Option<String>,
}

impl PendingSlot {
    fn is_present(&self) -> bool {
        self.plugin_name.as_deref().is_some_and(|s| !s.is_empty())
            || self
                .wrapped_plugin_name
                .as_deref()
                .is_some_and(|s| !s.is_empty())
    }

    fn resolved_name(&self) -> Option<String> {
        if let Some(wrapped) = self
            .wrapped_plugin_name
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            return Some(wrapped.to_string());
        }
        if let Some(plugin) = self.plugin_name.as_deref().filter(|s| !s.is_empty()) {
            if plugin.eq_ignore_ascii_case("Fruity Wrapper") {
                if let Some(display) = self.display_name.as_deref().filter(|s| !s.is_empty()) {
                    return Some(display.to_string());
                }
            }
            return Some(plugin.to_string());
        }
        None
    }
}

/// Parse an FL Studio `.flp` file directly, or extract and parse the `.flp` inside a Zipped Loop `.zip`.
pub fn parse_flp_path(path: impl AsRef<Path>) -> Result<ProjectManifest, FlpError> {
    let path = path.as_ref();
    let is_zip = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));

    if is_zip {
        let file = File::open(path)?;
        let mut archive = zip::ZipArchive::new(BufReader::new(file))?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry
                .name()
                .rsplit('/')
                .next()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".flp"))
            {
                let mut bytes = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut bytes)?;
                return parse_flp_bytes(&bytes);
            }
        }
        return Err(FlpError::NoFlpInZip);
    }

    let bytes = std::fs::read(path)?;
    parse_flp_bytes(&bytes)
}

/// Parse an `.flp` binary buffer into a normalized `ProjectManifest`.
pub fn parse_flp_bytes(bytes: &[u8]) -> Result<ProjectManifest, FlpError> {
    if bytes.len() < 22 {
        return Err(FlpError::UnexpectedEof(bytes.len()));
    }
    if &bytes[0..4] != b"FLhd" {
        return Err(FlpError::InvalidHeader);
    }
    let header_len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let data_chunk_offset = 8 + header_len;
    if bytes.len() < data_chunk_offset + 8 {
        return Err(FlpError::UnexpectedEof(bytes.len()));
    }

    let _format = i16::from_le_bytes(bytes[8..10].try_into().unwrap());
    let _header_channels = u16::from_le_bytes(bytes[10..12].try_into().unwrap());
    let ppq = u16::from_le_bytes(bytes[12..14].try_into().unwrap());

    if &bytes[data_chunk_offset..data_chunk_offset + 4] != b"FLdt" {
        return Err(FlpError::InvalidDataChunk);
    }
    let data_len = u32::from_le_bytes(
        bytes[data_chunk_offset + 4..data_chunk_offset + 8]
            .try_into()
            .unwrap(),
    ) as usize;

    let mut pos = data_chunk_offset + 8;
    let end = (pos + data_len).min(bytes.len());

    let mut manifest = ProjectManifest {
        ppq,
        ..ProjectManifest::default()
    };

    let mut is_unicode = true; // Updated once TEXT_VERSION (199) is parsed
    let mut seen_fine_tempo = false;
    let mut ctx = ParseContext::Project;
    let mut current_pattern: Option<u16> = None;
    let mut next_mixer_insert: u16 = 0;

    let mut channels: BTreeMap<u16, ChannelBuilder> = BTreeMap::new();
    let mut patterns: BTreeMap<u16, PatternBuilder> = BTreeMap::new();
    let mut mixer_inserts: BTreeMap<u16, MixerInsertBuilder> = BTreeMap::new();
    let mut mixer_levels: BTreeMap<u16, MixerLevels> = BTreeMap::new();
    let mut sample_set: BTreeSet<String> = BTreeSet::new();
    let mut pending_slot = PendingSlot::default();
    let mut arrangements: BTreeMap<u16, ArrangementBuilder> = BTreeMap::new();
    let mut flint_instances: Vec<FlintInstance> = Vec::new();
    // Projects older than FL 12.9 have a single implicit arrangement with no "new arrangement" event.
    let mut current_arrangement: u16 = 0;

    while pos < end {
        let id = bytes[pos];
        pos += 1;

        match id {
            0..=63 => {
                if pos + 1 > end {
                    return Err(FlpError::UnexpectedEof(pos));
                }
                let val = bytes[pos];
                pos += 1;
                match id {
                    BYTE_TIME_SIG_NUM if val > 0 => manifest.time_sig_num = val,
                    BYTE_TIME_SIG_DEN if val > 0 => manifest.time_sig_den = val,
                    _ => {}
                }
            }
            64..=127 => {
                if pos + 2 > end {
                    return Err(FlpError::UnexpectedEof(pos));
                }
                let val = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap());
                pos += 2;
                match id {
                    WORD_NEW_CHAN => {
                        ctx = ParseContext::Channel(val);
                        channels.entry(val).or_insert_with(|| ChannelBuilder {
                            index: val,
                            ..Default::default()
                        });
                    }
                    WORD_NEW_PAT => {
                        current_pattern = Some(val);
                        patterns.entry(val).or_insert_with(|| PatternBuilder {
                            index: val,
                            ..Default::default()
                        });
                    }
                    WORD_COARSE_TEMPO if !seen_fine_tempo => {
                        manifest.bpm = f64::from(val);
                    }
                    WORD_SLOT_INDEX => {
                        if let ParseContext::MixerInsert(ins_idx) = ctx {
                            if pending_slot.is_present() {
                                if let Some(name) = pending_slot.resolved_name() {
                                    let insert =
                                        mixer_inserts.entry(ins_idx).or_insert_with(|| {
                                            MixerInsertBuilder {
                                                index: ins_idx,
                                                ..Default::default()
                                            }
                                        });
                                    insert.fx_plugins.push(name);
                                    insert
                                        .fx_state_hashes
                                        .push(pending_slot.state_hash.take().unwrap_or_default());
                                }
                            }
                            pending_slot = PendingSlot::default();
                        }
                    }
                    WORD_NEW_ARRANGEMENT => {
                        current_arrangement = val;
                        arrangements
                            .entry(val)
                            .or_insert_with(|| ArrangementBuilder {
                                index: val,
                                ..Default::default()
                            });
                    }
                    _ => {}
                }
            }
            128..=191 => {
                if pos + 4 > end {
                    return Err(FlpError::UnexpectedEof(pos));
                }
                let val = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
                pos += 4;
                if id == DWORD_FINE_TEMPO && val > 0 {
                    manifest.bpm = f64::from(val) / 1000.0;
                    seen_fine_tempo = true;
                }
            }
            192..=255 => {
                let len = read_varint(bytes, &mut pos, end)?;
                if pos + len > end {
                    return Err(FlpError::UnexpectedEof(pos));
                }
                let payload = &bytes[pos..pos + len];
                pos += len;

                match id {
                    TEXT_VERSION => {
                        let ver = decode_ascii(payload);
                        is_unicode = fl_version_uses_utf16(&ver);
                        manifest.fl_version = ver;
                    }
                    TEXT_TITLE => {
                        manifest.title = decode_flp_string(payload, is_unicode);
                    }
                    TEXT_DATA_PATH => {
                        let s = decode_flp_string(payload, is_unicode);
                        if !s.is_empty() {
                            manifest.data_path = Some(s);
                        }
                    }
                    TEXT_PAT_NAME => {
                        if let Some(pat_idx) = current_pattern {
                            let s = decode_flp_string(payload, is_unicode);
                            patterns
                                .entry(pat_idx)
                                .or_insert_with(|| PatternBuilder {
                                    index: pat_idx,
                                    ..Default::default()
                                })
                                .name = s;
                        }
                    }
                    DATA_MIXER_PARAMS => parse_mixer_params(payload, &mut mixer_levels),
                    DATA_AUTOMATION => {
                        if let ParseContext::Channel(ch_idx) = ctx {
                            if let Some(ch) = channels.get_mut(&ch_idx) {
                                ch.automation_hash = Some(short_hash(payload));
                            }
                        }
                    }
                    DATA_PATTERN_NOTES => {
                        if let Some(pat_idx) = current_pattern {
                            let entry = patterns.entry(pat_idx).or_insert_with(|| PatternBuilder {
                                index: pat_idx,
                                ..Default::default()
                            });
                            entry.note_count = payload.len() / NOTE_RECORD_BYTES;
                            entry.notes_hash = blake3::hash(payload).to_hex()[..16].to_string();
                        }
                    }
                    TEXT_SAMPLE_PATH => {
                        let s = decode_flp_string(payload, is_unicode);
                        if !s.is_empty() {
                            sample_set.insert(s.clone());
                            if let ParseContext::Channel(ch_idx) = ctx {
                                if let Some(ch) = channels.get_mut(&ch_idx) {
                                    ch.sample_path = Some(s);
                                }
                            }
                        }
                    }
                    TEXT_PLUGIN_NAME => {
                        let s = decode_flp_string(payload, is_unicode);
                        match ctx {
                            ParseContext::Channel(ch_idx) => {
                                if let Some(ch) = channels.get_mut(&ch_idx) {
                                    if !s.is_empty() {
                                        ch.plugin_name = Some(s);
                                    }
                                }
                            }
                            ParseContext::MixerInsert(_) => {
                                pending_slot = PendingSlot {
                                    plugin_name: (!s.is_empty()).then_some(s),
                                    ..Default::default()
                                };
                            }
                            ParseContext::Project => {}
                        }
                    }
                    TEXT_DISPLAY_NAME => {
                        let s = decode_flp_string(payload, is_unicode);
                        match ctx {
                            ParseContext::Channel(ch_idx) => {
                                if let Some(ch) = channels.get_mut(&ch_idx) {
                                    if !s.is_empty() {
                                        ch.name = s;
                                    }
                                }
                            }
                            ParseContext::MixerInsert(_) => {
                                if !s.is_empty() {
                                    pending_slot.display_name = Some(s);
                                }
                            }
                            ParseContext::Project => {}
                        }
                    }
                    DATA_PLUGIN_STATE => {
                        // FLint's own state (binding id, role) is not music: never report it
                        // as "settings changed" (an empty hash is ignored by the diff).
                        collect_flint_states(payload, &mut flint_instances);
                        let state_hash = if find_bytes(payload, b"<FLintState").is_some() {
                            String::new()
                        } else {
                            short_hash(payload)
                        };
                        match ctx {
                            ParseContext::Channel(ch_idx) => {
                                if let Some(ch) = channels.get_mut(&ch_idx) {
                                    ch.plugin_state_hash =
                                        Some(state_hash).filter(|h| !h.is_empty());
                                    let is_wrapper = ch
                                        .plugin_name
                                        .as_deref()
                                        .is_some_and(|p| p.eq_ignore_ascii_case("Fruity Wrapper"));
                                    if is_wrapper {
                                        if let Some(vst_name) = parse_fruity_wrapper_name(payload) {
                                            ch.wrapped_plugin_name = Some(vst_name);
                                        }
                                    } else {
                                        // Native sample-based plugins (Slicex, DirectWave, FPC, ...) keep
                                        // their sample paths inside the plugin state, not in event 196.
                                        // Third-party VSTs are skipped on purpose: their state can reference
                                        // huge sample libraries (Kontakt, etc.) that we must not sync.
                                        for path in extract_embedded_audio_paths(payload) {
                                            sample_set.insert(path);
                                        }
                                    }
                                }
                            }
                            ParseContext::MixerInsert(_) => {
                                pending_slot.state_hash = Some(state_hash);
                                let is_wrapper = pending_slot
                                    .plugin_name
                                    .as_deref()
                                    .is_some_and(|p| p.eq_ignore_ascii_case("Fruity Wrapper"));
                                if is_wrapper {
                                    if let Some(vst_name) = parse_fruity_wrapper_name(payload) {
                                        pending_slot.wrapped_plugin_name = Some(vst_name);
                                    }
                                }
                            }
                            ParseContext::Project => {}
                        }
                    }
                    DATA_PLAYLIST_ITEMS => {
                        let arr = arrangements.entry(current_arrangement).or_insert_with(|| {
                            ArrangementBuilder {
                                index: current_arrangement,
                                ..Default::default()
                            }
                        });
                        arr.playlist_bytes = payload.len();
                        arr.playlist_hash = if payload.is_empty() {
                            String::new()
                        } else {
                            short_hash(payload)
                        };
                    }
                    TEXT_ARRANGEMENT_NAME => {
                        let s = decode_flp_string(payload, is_unicode);
                        if !s.is_empty() {
                            arrangements
                                .entry(current_arrangement)
                                .or_insert_with(|| ArrangementBuilder {
                                    index: current_arrangement,
                                    ..Default::default()
                                })
                                .name = s;
                        }
                    }
                    DATA_INSERT_PARAMS => {
                        let ins_idx = next_mixer_insert;
                        next_mixer_insert = next_mixer_insert.saturating_add(1);
                        ctx = ParseContext::MixerInsert(ins_idx);
                        pending_slot = PendingSlot::default();
                        mixer_inserts
                            .entry(ins_idx)
                            .or_insert_with(|| MixerInsertBuilder {
                                index: ins_idx,
                                ..Default::default()
                            });
                    }
                    TEXT_INSERT_NAME => {
                        if let ParseContext::MixerInsert(ins_idx) = ctx {
                            let s = decode_flp_string(payload, is_unicode);
                            if !s.is_empty() {
                                mixer_inserts
                                    .entry(ins_idx)
                                    .or_insert_with(|| MixerInsertBuilder {
                                        index: ins_idx,
                                        ..Default::default()
                                    })
                                    .name = s;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    manifest.channels = channels
        .into_values()
        .map(|mut c| {
            // If Fruity Wrapper didn't yield an explicit subchunk name, fall back to display name.
            if c.wrapped_plugin_name.is_none()
                && c.plugin_name
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case("Fruity Wrapper"))
                && !c.name.is_empty()
            {
                c.wrapped_plugin_name = Some(c.name.clone());
            }
            if c.name.is_empty() {
                c.name = c
                    .wrapped_plugin_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or_else(|| c.plugin_name.as_deref().filter(|s| !s.is_empty()))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Channel {}", c.index + 1));
            }
            ChannelInfo {
                index: c.index,
                name: c.name,
                plugin_name: c.plugin_name,
                wrapped_plugin_name: c.wrapped_plugin_name,
                sample_path: c.sample_path,
                plugin_state_hash: c.plugin_state_hash,
                automation_hash: c.automation_hash,
            }
        })
        .collect();

    manifest.arrangements = arrangements
        .into_values()
        .map(|a| ArrangementInfo {
            index: a.index,
            name: if a.name.is_empty() {
                format!("Arrangement {}", a.index + 1)
            } else {
                a.name
            },
            playlist_bytes: a.playlist_bytes,
            playlist_hash: a.playlist_hash,
        })
        .collect();

    manifest.mixer_inserts = mixer_inserts
        .into_values()
        // Master is always listed: its fader is the project's output level.
        .filter(|m| !m.fx_plugins.is_empty() || !m.name.is_empty() || m.index == 0)
        .map(|m| {
            let name = if m.name.is_empty() {
                if m.index == 0 {
                    "Master".to_string()
                } else {
                    format!("Insert {}", m.index)
                }
            } else {
                m.name
            };
            let levels = mixer_levels.remove(&m.index).unwrap_or_default();
            let has_levels = levels.volume.is_some() || levels.pan.is_some();
            MixerInsertInfo {
                index: m.index,
                name,
                fx_plugins: m.fx_plugins,
                fx_state_hashes: m.fx_state_hashes,
                volume: levels.volume,
                pan: levels.pan,
                mixer_params_hash: has_levels.then(|| short_hash(&levels.other)),
            }
        })
        .collect();

    manifest.patterns = patterns
        .into_values()
        .map(|p| PatternInfo {
            index: p.index,
            name: if p.name.is_empty() {
                format!("Pattern {}", p.index)
            } else {
                p.name
            },
            note_count: p.note_count,
            notes_hash: p.notes_hash,
        })
        .collect();

    manifest.samples = sample_set.into_iter().collect();
    manifest.flint_instances = Some(flint_instances);

    Ok(manifest)
}

/// Rewrite every channel sample path (event 196) in an `.flp` buffer.
///
/// `map` receives the path exactly as stored in the project and returns `Some(new_path)` to
/// replace it or `None` to keep it. Returns the new buffer and how many paths were rewritten.
/// Everything else in the file is copied byte-for-byte; only the rewritten events and the
/// `FLdt` chunk length change.
///
/// Sample paths stored *inside* plugin state (Slicex, DirectWave, ...) are not rewritten.
pub fn rewrite_sample_paths(
    bytes: &[u8],
    mut map: impl FnMut(&str) -> Option<String>,
) -> Result<(Vec<u8>, usize), FlpError> {
    if bytes.len() < 22 {
        return Err(FlpError::UnexpectedEof(bytes.len()));
    }
    if &bytes[0..4] != b"FLhd" {
        return Err(FlpError::InvalidHeader);
    }
    let header_len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let data_chunk_offset = 8 + header_len;
    if bytes.len() < data_chunk_offset + 8 {
        return Err(FlpError::UnexpectedEof(bytes.len()));
    }
    if &bytes[data_chunk_offset..data_chunk_offset + 4] != b"FLdt" {
        return Err(FlpError::InvalidDataChunk);
    }
    let data_len = u32::from_le_bytes(
        bytes[data_chunk_offset + 4..data_chunk_offset + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    let start = data_chunk_offset + 8;
    let end = (start + data_len).min(bytes.len());

    let mut out_events: Vec<u8> = Vec::with_capacity(data_len + 256);
    let mut is_unicode = true;
    let mut rewritten = 0usize;
    let mut pos = start;

    while pos < end {
        let event_start = pos;
        let id = bytes[pos];
        pos += 1;
        match id {
            0..=63 => pos += 1,
            64..=127 => pos += 2,
            128..=191 => pos += 4,
            192..=255 => {
                let len = read_varint(bytes, &mut pos, end)?;
                if pos + len > end {
                    return Err(FlpError::UnexpectedEof(pos));
                }
                let payload = &bytes[pos..pos + len];
                pos += len;
                if id == TEXT_VERSION {
                    is_unicode = fl_version_uses_utf16(&decode_ascii(payload));
                } else if id == TEXT_SAMPLE_PATH {
                    let old = decode_flp_string(payload, is_unicode);
                    if let Some(new_path) = map(&old).filter(|p| *p != old) {
                        let encoded = encode_flp_string(&new_path, is_unicode);
                        out_events.push(id);
                        write_varint(&mut out_events, encoded.len());
                        out_events.extend_from_slice(&encoded);
                        rewritten += 1;
                        continue;
                    }
                }
            }
        }
        if pos > end {
            return Err(FlpError::UnexpectedEof(pos));
        }
        out_events.extend_from_slice(&bytes[event_start..pos]);
    }

    let mut out = Vec::with_capacity(bytes.len() + 256);
    out.extend_from_slice(&bytes[..data_chunk_offset + 4]);
    out.extend_from_slice(&(out_events.len() as u32).to_le_bytes());
    out.extend_from_slice(&out_events);
    // Preserve anything FL Studio may have written after the data chunk.
    out.extend_from_slice(&bytes[end..]);
    Ok((out, rewritten))
}

/// FLint plugin instances saved in an `.flp` buffer (see [`FlintInstance`]).
pub fn flint_instances(bytes: &[u8]) -> Result<Vec<FlintInstance>, FlpError> {
    Ok(parse_flp_bytes(bytes)?.flint_instances.unwrap_or_default())
}

/// Find the FLint plugin's saved state in one plugin-state payload and add each instance to
/// `out` (once per binding id). JUCE's `copyXmlToBinary` stores the state as plain XML text,
/// so a byte search works whatever wrapper FL Studio puts around it.
fn collect_flint_states(payload: &[u8], out: &mut Vec<FlintInstance>) {
    const TAG: &[u8] = b"<FLintState";
    let mut from = 0usize;
    while let Some(rel) = find_bytes(&payload[from..], TAG) {
        let start = from + rel;
        from = start + TAG.len();
        // The element is short; never read far past it.
        let limit = (from + 1024).min(payload.len());
        let Some(close) = payload[from..limit].iter().position(|&b| b == b'>') else {
            continue;
        };
        let attrs = String::from_utf8_lossy(&payload[from..from + close]);
        let binding_id = xml_attribute(&attrs, "bindingId").unwrap_or_default();
        if !flint_core::is_valid_binding_id(&binding_id)
            || out.iter().any(|i| i.binding_id == binding_id)
        {
            continue;
        }
        let role = match xml_attribute(&attrs, "role").as_deref() {
            Some("track") => "track",
            _ => "master",
        };
        out.push(FlintInstance {
            binding_id,
            role: role.to_string(),
        });
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Value of `name="..."` in an XML start tag's attribute text (values with entities or other
/// quoting are not needed for FLint's own state).
fn xml_attribute(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(i) = rest.find(name) {
        let before_ok = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        let after = rest[i + name.len()..].trim_start();
        if before_ok {
            if let Some(v) = after.strip_prefix('=') {
                let v = v.trim_start();
                if let Some(v) = v.strip_prefix('"') {
                    return v.find('"').map(|end| v[..end].to_string());
                }
            }
        }
        rest = &rest[i + name.len()..];
    }
    None
}

/// First 16 hex chars of the BLAKE3 hash - enough to detect changes, short enough to store.
fn short_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..16].to_string()
}

/// One event's position in an `.flp` buffer.
struct EventSpan {
    start: usize,
    id: u8,
    payload: std::ops::Range<usize>,
}

/// The data chunk's offset, its end, and every event in it.
fn scan_events(bytes: &[u8]) -> Result<(usize, usize, Vec<EventSpan>), FlpError> {
    if bytes.len() < 22 || &bytes[0..4] != b"FLhd" {
        return Err(FlpError::InvalidHeader);
    }
    let header_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let data = 8usize.saturating_add(header_len);
    if bytes.len() < data.saturating_add(8) || &bytes[data..data + 4] != b"FLdt" {
        return Err(FlpError::InvalidDataChunk);
    }
    let data_len = u32::from_le_bytes([
        bytes[data + 4],
        bytes[data + 5],
        bytes[data + 6],
        bytes[data + 7],
    ]) as usize;
    let mut pos = data + 8;
    let end = pos.saturating_add(data_len).min(bytes.len());
    let mut events = Vec::new();
    while pos < end {
        let start = pos;
        let id = bytes[pos];
        pos += 1;
        let len = match id {
            0..=63 => 1,
            64..=127 => 2,
            128..=191 => 4,
            _ => read_varint(bytes, &mut pos, end)?,
        };
        if pos.saturating_add(len) > end {
            return Err(FlpError::UnexpectedEof(pos));
        }
        events.push(EventSpan {
            start,
            id,
            payload: pos..pos + len,
        });
        pos += len;
    }
    Ok((data, end, events))
}

/// For each FLint saved in `bytes`: its binding id and the index (in `events`) of the wrapper
/// event saved for that plugin.
fn flint_wrapper_events(bytes: &[u8], events: &[EventSpan]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut wrapper: Option<usize> = None;
    for (i, e) in events.iter().enumerate() {
        match e.id {
            // A new channel, mixer insert or effect slot: another plugin's events follow.
            WORD_NEW_CHAN | DATA_INSERT_PARAMS | WORD_SLOT_INDEX => wrapper = None,
            DATA_PLUGIN_WRAPPER => wrapper = Some(i),
            DATA_PLUGIN_STATE => {
                let mut found = Vec::new();
                collect_flint_states(&bytes[e.payload.clone()], &mut found);
                if let (Some(w), Some(first)) = (wrapper, found.first()) {
                    out.push((first.binding_id.clone(), w));
                }
                wrapper = None;
            }
            _ => {}
        }
    }
    out
}

/// One plugin saved in a project, with FL Studio's wrapper settings for its window. Used by
/// the `flint-daemon slots` diagnostic (beta.4 #5: which window FLint was saved with, and
/// whether its slot is still there after a pull).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSlotInfo {
    /// `Channel 3`, `Mixer Master, slot 1` or `Mixer Insert 2, slot 4` (slots from 1).
    pub location: String,
    /// The plugin event's name (`Fruity Wrapper` for third-party plugins).
    pub plugin_name: String,
    /// The name shown on the slot, if saved.
    pub display_name: Option<String>,
    pub wrapper: Option<WrapperInfo>,
    /// Size of the plugin's saved state.
    pub state_len: usize,
    /// The FLint binding saved in the state, when this plugin is FLint.
    pub flint_binding_id: Option<String>,
}

/// FL Studio's wrapper event for a plugin. The fields follow PyFLP's `WrapperEvent` layout
/// (flags at byte 16, width and height at 44 and 48); `None` when the event is shorter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapperInfo {
    pub len: usize,
    pub hash: String,
    pub flags: Option<u16>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl WrapperInfo {
    fn read(payload: &[u8]) -> Self {
        let u16_at = |at: usize| {
            payload
                .get(at..at + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let u32_at = |at: usize| {
            payload
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        Self {
            len: payload.len(),
            hash: short_hash(payload),
            flags: u16_at(16),
            width: u32_at(44),
            height: u32_at(48),
        }
    }

    /// The window flags PyFLP names, in words.
    pub fn flag_names(&self) -> Vec<&'static str> {
        const NAMES: [(u16, &str); 4] = [
            (1, "visible"),
            (2, "disabled"),
            (4, "detached"),
            (256, "minimized"),
        ];
        let flags = self.flags.unwrap_or(0);
        NAMES
            .iter()
            .filter(|(bit, _)| flags & bit != 0)
            .map(|(_, name)| *name)
            .collect()
    }
}

/// Every plugin saved in `bytes` (channel generators and mixer effects), in file order.
pub fn plugin_slots(bytes: &[u8]) -> Result<Vec<PluginSlotInfo>, FlpError> {
    #[derive(Default)]
    struct Pending {
        plugin_name: Option<String>,
        display_name: Option<String>,
        wrapper: Option<WrapperInfo>,
        state_len: Option<usize>,
        flint_binding_id: Option<String>,
    }
    impl Pending {
        fn finish(self, location: String) -> Option<PluginSlotInfo> {
            let state_len = self.state_len?;
            Some(PluginSlotInfo {
                location,
                plugin_name: self.plugin_name.unwrap_or_default(),
                display_name: self.display_name,
                wrapper: self.wrapper,
                state_len,
                flint_binding_id: self.flint_binding_id,
            })
        }
    }

    let (_, _, events) = scan_events(bytes)?;
    let mut out = Vec::new();
    let mut is_unicode = true;
    let mut ctx = ParseContext::Project;
    let mut next_insert: u16 = 0;
    let mut pending = Pending::default();
    for e in &events {
        let payload = &bytes[e.payload.clone()];
        let word = || u16::from_le_bytes([payload[0], payload[1]]);
        match e.id {
            TEXT_VERSION => is_unicode = fl_version_uses_utf16(&decode_ascii(payload)),
            WORD_NEW_CHAN => {
                ctx = ParseContext::Channel(word());
                pending = Pending::default();
            }
            DATA_INSERT_PARAMS => {
                ctx = ParseContext::MixerInsert(next_insert);
                next_insert = next_insert.saturating_add(1);
                pending = Pending::default();
            }
            TEXT_PLUGIN_NAME => {
                pending.plugin_name = Some(decode_flp_string(payload, is_unicode));
            }
            TEXT_DISPLAY_NAME => {
                let name = decode_flp_string(payload, is_unicode);
                pending.display_name = (!name.is_empty()).then_some(name);
            }
            DATA_PLUGIN_WRAPPER => pending.wrapper = Some(WrapperInfo::read(payload)),
            DATA_PLUGIN_STATE => {
                let mut found = Vec::new();
                collect_flint_states(payload, &mut found);
                pending.state_len = Some(payload.len());
                pending.flint_binding_id = found.into_iter().next().map(|f| f.binding_id);
                // A channel has one plugin; a mixer slot is numbered by the event after it.
                if let ParseContext::Channel(ch) = ctx {
                    let done = std::mem::take(&mut pending);
                    out.extend(done.finish(format!("Channel {}", ch + 1)));
                }
            }
            WORD_SLOT_INDEX => {
                if let ParseContext::MixerInsert(ins) = ctx {
                    let done = std::mem::take(&mut pending);
                    let insert = if ins == 0 {
                        "Master".to_string()
                    } else {
                        format!("Insert {ins}")
                    };
                    out.extend(done.finish(format!("Mixer {insert}, slot {}", word() + 1)));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// A pulled project carries FL Studio's window settings for FLint (position, detached,
/// minimized) from the computer that pushed it, so FLint could reopen minimized or off screen
/// (testing log #9). Put back the settings each FLint had in `local`, the project this
/// computer had open. Returns the new bytes and how many FLint windows were kept.
pub fn keep_flint_window_state(pulled: &[u8], local: &[u8]) -> Result<(Vec<u8>, usize), FlpError> {
    let (_, _, local_events) = scan_events(local)?;
    let local_wrappers: BTreeMap<String, &[u8]> = flint_wrapper_events(local, &local_events)
        .into_iter()
        .map(|(id, i)| (id, &local[local_events[i].payload.clone()]))
        .collect();
    let (data, end, events) = scan_events(pulled)?;
    let mut replace: BTreeMap<usize, &[u8]> = BTreeMap::new();
    for (id, i) in flint_wrapper_events(pulled, &events) {
        if let Some(mine) = local_wrappers.get(&id) {
            if *mine != &pulled[events[i].payload.clone()] {
                replace.insert(i, mine);
            }
        }
    }
    if replace.is_empty() {
        return Ok((pulled.to_vec(), 0));
    }
    let mut out_events: Vec<u8> = Vec::with_capacity(end - data);
    for (i, e) in events.iter().enumerate() {
        match replace.get(&i) {
            Some(mine) => {
                out_events.push(e.id);
                write_varint(&mut out_events, mine.len());
                out_events.extend_from_slice(mine);
            }
            None => out_events.extend_from_slice(&pulled[e.start..e.payload.end]),
        }
    }
    let mut out = Vec::with_capacity(pulled.len() + 64);
    out.extend_from_slice(&pulled[..data + 4]);
    out.extend_from_slice(&(out_events.len() as u32).to_le_bytes());
    out.extend_from_slice(&out_events);
    out.extend_from_slice(&pulled[end..]);
    Ok((out, replace.len()))
}

fn write_varint(out: &mut Vec<u8>, mut len: usize) {
    loop {
        let mut b = (len & 0x7F) as u8;
        len >>= 7;
        if len > 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
}

fn encode_flp_string(s: &str, is_unicode: bool) -> Vec<u8> {
    let mut raw = Vec::new();
    if is_unicode {
        for u in s.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
    } else {
        raw.extend_from_slice(s.as_bytes());
        raw.push(0);
    }
    raw
}

/// Best-effort scan of a native plugin's state chunk for embedded audio file paths
/// (ASCII or UTF-16LE). Only strings that look like a path (contain a separator) and end in a
/// known audio extension are returned.
fn extract_embedded_audio_paths(data: &[u8]) -> Vec<String> {
    let mut runs: Vec<String> = Vec::new();

    // ASCII runs
    let mut cur = String::new();
    for &b in data {
        if (0x20..=0x7E).contains(&b) {
            cur.push(b as char);
        } else if !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        runs.push(std::mem::take(&mut cur));
    }

    // UTF-16LE runs (try both byte alignments)
    for offset in 0..2 {
        let mut cur = String::new();
        for pair in data.get(offset..).unwrap_or(&[]).as_chunks::<2>().0 {
            let u = u16::from_le_bytes([pair[0], pair[1]]);
            match char::from_u32(u32::from(u)) {
                Some(c) if u >= 0x20 && !c.is_control() => cur.push(c),
                _ => {
                    if !cur.is_empty() {
                        runs.push(std::mem::take(&mut cur));
                    }
                }
            }
        }
        if !cur.is_empty() {
            runs.push(cur);
        }
    }

    let mut found = BTreeSet::new();
    for run in runs {
        if let Some(path) = path_candidate(&run) {
            found.insert(path);
        }
    }
    found.into_iter().collect()
}

fn path_candidate(run: &str) -> Option<String> {
    let lower = run.to_ascii_lowercase();
    // Find the furthest audio extension ending in this run.
    let ext_end = AUDIO_EXTENSIONS
        .iter()
        .filter_map(|ext| lower.rfind(ext).map(|i| i + ext.len()))
        .max()?;
    let candidate = &run[..ext_end];
    // Trim leading junk: prefer a drive letter (C:\), then an FL path variable (%...%),
    // then a UNC/POSIX root.
    let start = if let Some(i) = candidate.rfind(":\\").or_else(|| candidate.rfind(":/")) {
        i.saturating_sub(1)
    } else if let Some(i) = candidate.find('%') {
        i
    } else if let Some(i) = candidate.find("\\\\") {
        i
    } else {
        candidate.find('/')?
    };
    let path = candidate.get(start..)?.trim();
    if path.len() < 5 || !(path.contains('\\') || path.contains('/')) {
        return None;
    }
    Some(path.to_string())
}

/// One event of an `.flp`, for comparing two saves event by event (`flint-daemon events`):
/// finding which event FL Studio changes for an edit the diff does not report yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlpEvent {
    pub id: u8,
    /// Channel (WORD 64) the event follows, if any.
    pub channel: Option<u16>,
    /// Size of the event's value or payload.
    pub len: usize,
    /// Short hash of the value or payload.
    pub hash: String,
}

/// Every event of an `.flp` buffer, in file order.
pub fn list_events(bytes: &[u8]) -> Result<Vec<FlpEvent>, FlpError> {
    if bytes.len() < 22 || &bytes[0..4] != b"FLhd" {
        return Err(FlpError::InvalidHeader);
    }
    let header_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let data = 8usize.saturating_add(header_len);
    if bytes.len() < data.saturating_add(8) || &bytes[data..data + 4] != b"FLdt" {
        return Err(FlpError::InvalidDataChunk);
    }
    let data_len = u32::from_le_bytes([
        bytes[data + 4],
        bytes[data + 5],
        bytes[data + 6],
        bytes[data + 7],
    ]) as usize;
    let mut pos = data + 8;
    let end = pos.saturating_add(data_len).min(bytes.len());
    let mut channel = None;
    let mut out = Vec::new();
    while pos < end {
        let id = bytes[pos];
        pos += 1;
        let len = match id {
            0..=63 => 1,
            64..=127 => 2,
            128..=191 => 4,
            _ => read_varint(bytes, &mut pos, end)?,
        };
        if pos.saturating_add(len) > end {
            return Err(FlpError::UnexpectedEof(pos));
        }
        let value = &bytes[pos..pos + len];
        pos += len;
        if id == WORD_NEW_CHAN {
            channel = Some(u16::from_le_bytes([value[0], value[1]]));
        }
        out.push(FlpEvent {
            id,
            channel,
            len,
            hash: short_hash(value),
        });
    }
    Ok(out)
}

fn read_varint(bytes: &[u8], pos: &mut usize, end: usize) -> Result<usize, FlpError> {
    let start = *pos;
    let mut len: usize = 0;
    let mut shift: u32 = 0;
    loop {
        if *pos >= end {
            return Err(FlpError::UnexpectedEof(*pos));
        }
        let b = bytes[*pos];
        *pos += 1;
        let part = usize::from(b & 0x7F)
            .checked_shl(shift)
            .ok_or(FlpError::InvalidVarint(start))?;
        len |= part;
        if (b & 0x80) == 0 {
            return Ok(len);
        }
        shift += 7;
        if shift > 28 {
            return Err(FlpError::InvalidVarint(start));
        }
    }
}

fn decode_ascii(bytes: &[u8]) -> String {
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(idx) => &bytes[..idx],
        None => bytes,
    };
    String::from_utf8_lossy(trimmed).trim().to_string()
}

fn decode_flp_string(bytes: &[u8], is_unicode: bool) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if is_unicode && bytes.len().is_multiple_of(2) {
        let mut units = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.as_chunks::<2>().0 {
            let u = u16::from_le_bytes([pair[0], pair[1]]);
            if u == 0 {
                break;
            }
            units.push(u);
        }
        String::from_utf16_lossy(&units).trim().to_string()
    } else {
        decode_ascii(bytes)
    }
}

fn fl_version_uses_utf16(version: &str) -> bool {
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(20);
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    major > 11 || (major == 11 && minor >= 5)
}

/// Best-effort extractor for third-party VST2/VST3 plugin name inside Fruity Wrapper `DATA_PLUGIN_STATE`.
///
/// Fruity Wrapper chunks begin with a 4-byte plugin type/version header followed by TLV sub-events
/// (`id: u32`, `length: u64`, `payload: [u8; length]`). Known name/path sub-event IDs:
/// - `30`: VST2/VST3 plugin display name (UTF-8/ASCII)
/// - `32`: VST plugin filename or path
/// - `54`: VST3/wrapper plugin name
/// - `56`: VST3/wrapper plugin path
fn parse_fruity_wrapper_name(data: &[u8]) -> Option<String> {
    if data.len() < 16 {
        return None;
    }

    // Standard wrapper state starts with 4-byte format tag (typically 8 for VST2, 10 for VST3, or version int).
    let mut pos = 4;
    let mut name_candidate: Option<String> = None;
    let mut path_candidate: Option<String> = None;

    while pos + 12 <= data.len() {
        let sub_id = u32::from_le_bytes(data[pos..pos + 4].try_into().ok()?);
        let sub_len = u64::from_le_bytes(data[pos + 4..pos + 12].try_into().ok()?) as usize;
        pos += 12;

        if sub_len > data.len().saturating_sub(pos) {
            break;
        }
        let payload = &data[pos..pos + sub_len];
        pos += sub_len;

        match sub_id {
            30 | 54 => {
                let s = decode_wrapper_text(payload);
                if !s.is_empty() {
                    name_candidate = Some(s);
                }
            }
            32 | 56 => {
                let s = decode_wrapper_text(payload);
                if !s.is_empty() {
                    path_candidate = Some(s);
                }
            }
            _ => {}
        }
    }

    name_candidate.or_else(|| {
        path_candidate.and_then(|p| {
            Path::new(&p)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
    })
}

fn decode_wrapper_text(bytes: &[u8]) -> String {
    // Handle both UTF-8/ASCII and occasional UTF-16LE payloads cleanly.
    if bytes.len() >= 4
        && bytes.len().is_multiple_of(2)
        && bytes[1] == 0
        && bytes[0].is_ascii_graphic()
    {
        return decode_flp_string(bytes, true);
    }
    decode_ascii(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(out: &mut Vec<u8>, mut len: usize) {
        loop {
            let mut byte = (len & 0x7F) as u8;
            len >>= 7;
            if len > 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if len == 0 {
                break;
            }
        }
    }

    fn push_utf16_event(out: &mut Vec<u8>, id: u8, s: &str) {
        let mut raw = Vec::new();
        for u in s.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
        out.push(id);
        push_varint(out, raw.len());
        out.extend_from_slice(&raw);
    }

    fn build_synthetic_flp(bpm_milli: u32, extra_fx: Option<&str>) -> Vec<u8> {
        let mut dt = Vec::new();

        // FL version (ASCII)
        dt.push(TEXT_VERSION);
        let ver = b"24.2.2.4597\0";
        push_varint(&mut dt, ver.len());
        dt.extend_from_slice(ver);

        // Fine tempo
        dt.push(DWORD_FINE_TEMPO);
        dt.extend_from_slice(&bpm_milli.to_le_bytes());

        // Time sig 4/4
        dt.extend_from_slice(&[BYTE_TIME_SIG_NUM, 4, BYTE_TIME_SIG_DEN, 4]);

        // Pattern 1 with 2 notes (48 bytes)
        dt.push(WORD_NEW_PAT);
        dt.extend_from_slice(&1u16.to_le_bytes());
        dt.push(DATA_PATTERN_NOTES);
        push_varint(&mut dt, 48);
        dt.extend_from_slice(&[1u8; 48]);
        push_utf16_event(&mut dt, TEXT_PAT_NAME, "Bassline");

        // Channel 0: Fruity Wrapper hosting Serum 2
        dt.push(WORD_NEW_CHAN);
        dt.extend_from_slice(&0u16.to_le_bytes());
        push_utf16_event(&mut dt, TEXT_PLUGIN_NAME, "Fruity Wrapper");
        push_utf16_event(&mut dt, TEXT_DISPLAY_NAME, "Lead Synth");

        let mut wrapper_payload = Vec::new();
        wrapper_payload.extend_from_slice(&10u32.to_le_bytes()); // VST3 tag
        wrapper_payload.extend_from_slice(&30u32.to_le_bytes()); // Name sub-id
        let vst_name = b"Serum 2\0";
        wrapper_payload.extend_from_slice(&(vst_name.len() as u64).to_le_bytes());
        wrapper_payload.extend_from_slice(vst_name);
        dt.push(DATA_PLUGIN_STATE);
        push_varint(&mut dt, wrapper_payload.len());
        dt.extend_from_slice(&wrapper_payload);

        // Channel 1: Sampler with WAV
        dt.push(WORD_NEW_CHAN);
        dt.extend_from_slice(&1u16.to_le_bytes());
        push_utf16_event(&mut dt, TEXT_DISPLAY_NAME, "Kick");
        push_utf16_event(&mut dt, TEXT_SAMPLE_PATH, "Samples\\Kick.wav");

        // Mixer Insert 0 (Master) with optional FX
        dt.push(DATA_INSERT_PARAMS);
        push_varint(&mut dt, 12);
        dt.extend_from_slice(&[0u8; 12]);
        if let Some(fx) = extra_fx {
            push_utf16_event(&mut dt, TEXT_PLUGIN_NAME, fx);
        }
        dt.push(WORD_SLOT_INDEX);
        dt.extend_from_slice(&0u16.to_le_bytes());

        let mut out = Vec::new();
        out.extend_from_slice(b"FLhd");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&96u16.to_le_bytes());
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
        out.extend_from_slice(&dt);
        out
    }

    #[test]
    fn parses_synthetic_flp_with_vst_wrapper_and_mixer() {
        let bytes = build_synthetic_flp(128_000, Some("Fruity Limiter"));
        let manifest = parse_flp_bytes(&bytes).expect("should parse synthetic flp");

        assert_eq!(manifest.fl_version, "24.2.2.4597");
        assert!((manifest.bpm - 128.0).abs() < 0.001);
        assert_eq!(manifest.ppq, 96);
        assert_eq!(manifest.time_sig_num, 4);
        assert_eq!(manifest.time_sig_den, 4);

        assert_eq!(manifest.channels.len(), 2);
        assert_eq!(manifest.channels[0].name, "Lead Synth");
        assert_eq!(
            manifest.channels[0].effective_plugin_name(),
            Some("Serum 2")
        );
        assert_eq!(
            manifest.channels[1].sample_path.as_deref(),
            Some("Samples\\Kick.wav")
        );

        assert_eq!(manifest.patterns.len(), 1);
        assert_eq!(manifest.patterns[0].name, "Bassline");
        assert_eq!(manifest.patterns[0].note_count, 2);

        assert_eq!(manifest.mixer_inserts.len(), 1);
        assert_eq!(manifest.mixer_inserts[0].name, "Master");
        assert_eq!(manifest.mixer_inserts[0].fx_plugins, vec!["Fruity Limiter"]);
    }

    #[test]
    fn hashes_plugin_state_so_settings_changes_are_visible() {
        let a = parse_flp_bytes(&build_synthetic_flp(128_000, None)).unwrap();
        assert!(a.channels[0].plugin_state_hash.is_some());
        // The sampler channel has no plugin state chunk.
        assert!(a.channels[1].plugin_state_hash.is_none());
    }

    #[test]
    fn rewrites_sample_paths_and_keeps_everything_else() {
        let original = build_synthetic_flp(128_000, Some("Fruity Limiter"));
        let (rewritten, count) = rewrite_sample_paths(&original, |old| {
            (old == "Samples\\Kick.wav").then(|| r"D:\Pulled\01ABC\Samples\Kick.wav".to_string())
        })
        .expect("rewrite");
        assert_eq!(count, 1);

        let before = parse_flp_bytes(&original).unwrap();
        let after = parse_flp_bytes(&rewritten).unwrap();
        assert_eq!(
            after.channels[1].sample_path.as_deref(),
            Some(r"D:\Pulled\01ABC\Samples\Kick.wav")
        );
        // Nothing else changed.
        assert_eq!(before.bpm, after.bpm);
        assert_eq!(before.patterns, after.patterns);
        assert_eq!(before.mixer_inserts, after.mixer_inserts);
        assert_eq!(before.channels[0], after.channels[0]);

        // A no-op mapping must reproduce the file byte-for-byte.
        let (same, n) = rewrite_sample_paths(&original, |_| None).unwrap();
        assert_eq!(n, 0);
        assert_eq!(same, original);
    }

    #[test]
    fn parses_named_arrangements_and_playlist_hashes() {
        let mut dt = Vec::new();
        dt.push(TEXT_VERSION);
        let ver = b"24.2.2.4597\0";
        push_varint(&mut dt, ver.len());
        dt.extend_from_slice(ver);
        dt.push(WORD_NEW_ARRANGEMENT);
        dt.extend_from_slice(&0u16.to_le_bytes());
        push_utf16_event(&mut dt, TEXT_ARRANGEMENT_NAME, "Main");
        dt.push(DATA_PLAYLIST_ITEMS);
        push_varint(&mut dt, 32);
        dt.extend_from_slice(&[7u8; 32]);
        dt.push(WORD_NEW_ARRANGEMENT);
        dt.extend_from_slice(&1u16.to_le_bytes());
        dt.push(DATA_PLAYLIST_ITEMS);
        push_varint(&mut dt, 0);

        let mut out = Vec::new();
        out.extend_from_slice(b"FLhd");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&96u16.to_le_bytes());
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
        out.extend_from_slice(&dt);

        let m = parse_flp_bytes(&out).unwrap();
        assert_eq!(m.arrangements.len(), 2);
        assert_eq!(m.arrangements[0].name, "Main");
        assert_eq!(m.arrangements[0].playlist_bytes, 32);
        assert!(!m.arrangements[0].playlist_hash.is_empty());
        assert_eq!(m.arrangements[1].name, "Arrangement 2");
        assert!(m.arrangements[1].playlist_hash.is_empty());
    }

    #[test]
    fn finds_sample_paths_embedded_in_native_plugin_state() {
        let mut state = vec![0u8, 1, 2, 3];
        state.extend_from_slice(b"\x05junkC:\\Users\\me\\Loops\\break.wav\0more");
        for u in "%FLStudioFactoryData%\\Data\\Patches\\Packs\\Drums\\snare.WAV".encode_utf16() {
            state.extend_from_slice(&u.to_le_bytes());
        }
        state.extend_from_slice(&[0, 0, 9, 9]);
        state.extend_from_slice(b"not a path.wav");

        let paths = extract_embedded_audio_paths(&state);
        assert!(
            paths.contains(&r"C:\Users\me\Loops\break.wav".to_string()),
            "{paths:?}"
        );
        assert!(
            paths
                .contains(&r"%FLStudioFactoryData%\Data\Patches\Packs\Drums\snare.WAV".to_string()),
            "{paths:?}"
        );
        assert!(!paths.iter().any(|p| p.contains("not a path")), "{paths:?}");
    }

    #[test]
    fn rejects_invalid_magic() {
        let err = parse_flp_bytes(b"NOT_AN_FLP_FILE_00000000").unwrap_err();
        assert!(matches!(err, FlpError::InvalidHeader));
    }

    #[test]
    fn parses_flp_inside_zipped_loop_package() {
        use std::io::Write;
        let flp_bytes = build_synthetic_flp(132_500, Some("Fruity Delay 3"));
        let zip_path = std::env::temp_dir().join("flint_test_zipped_loop.zip");
        {
            let file = File::create(&zip_path).expect("create temp zip");
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("track.flp", options).expect("start entry");
            zip.write_all(&flp_bytes).expect("write flp bytes");
            zip.finish().expect("finish zip");
        }

        let manifest = parse_flp_path(&zip_path).expect("parse flp from zip");
        let _ = std::fs::remove_file(&zip_path);

        assert!((manifest.bpm - 132.5).abs() < 0.001);
        assert_eq!(manifest.mixer_inserts[0].fx_plugins, vec!["Fruity Delay 3"]);
    }

    /// A project with one mixer slot per entry, each hosting a plugin whose state is `xml`
    /// wrapped the way JUCE's `copyXmlToBinary` writes it (`VC2!`, length, text, NUL).
    fn build_flp_with_plugin_states(states: &[&str]) -> Vec<u8> {
        let mut dt = Vec::new();
        dt.push(TEXT_VERSION);
        let ver = b"24.2.2.4597\0";
        push_varint(&mut dt, ver.len());
        dt.extend_from_slice(ver);
        dt.push(DATA_INSERT_PARAMS);
        push_varint(&mut dt, 12);
        dt.extend_from_slice(&[0u8; 12]);
        for (slot, xml) in states.iter().enumerate() {
            push_utf16_event(&mut dt, TEXT_PLUGIN_NAME, "Fruity Wrapper");
            let mut state = Vec::new();
            state.extend_from_slice(b"VC2!");
            state.extend_from_slice(&((xml.len() + 1) as u32).to_le_bytes());
            state.extend_from_slice(xml.as_bytes());
            state.push(0);
            let mut payload = Vec::new();
            payload.extend_from_slice(&10u32.to_le_bytes()); // wrapper header
            payload.extend_from_slice(&3u32.to_le_bytes()); // some state sub-chunk
            payload.extend_from_slice(&(state.len() as u64).to_le_bytes());
            payload.extend_from_slice(&state);
            dt.push(DATA_PLUGIN_STATE);
            push_varint(&mut dt, payload.len());
            dt.extend_from_slice(&payload);
            dt.push(WORD_SLOT_INDEX);
            dt.extend_from_slice(&(slot as u16).to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"FLhd");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&96u16.to_le_bytes());
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
        out.extend_from_slice(&dt);
        out
    }

    fn flint_xml(id: &str, role: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<FLintState version=\"1\" bindingId=\"{id}\" role=\"{role}\"/>\n"
        )
    }

    #[test]
    fn finds_flint_instances_saved_in_the_project() {
        let master = flint_xml("0123456789abcdef0123456789abcdef", "master");
        let track = flint_xml("fedcba9876543210fedcba9876543210", "track");
        // The same instance saved twice (e.g. component and controller state) counts once.
        let bytes = build_flp_with_plugin_states(&[&master, &track, &master]);
        let found = flint_instances(&bytes).unwrap();
        assert_eq!(
            found,
            vec![
                FlintInstance {
                    binding_id: "0123456789abcdef0123456789abcdef".into(),
                    role: "master".into()
                },
                FlintInstance {
                    binding_id: "fedcba9876543210fedcba9876543210".into(),
                    role: "track".into()
                },
            ]
        );
        assert_eq!(parse_flp_bytes(&bytes).unwrap().flint_saved(), Some(true));
    }

    /// A project whose only mixer insert (Master) has these mixer parameters.
    fn flp_with_master_params(volume: i32, pan: i32, eq_low: i32, route: i32) -> Vec<u8> {
        let mut dt = Vec::new();
        dt.push(TEXT_VERSION);
        let ver = b"24.2.2.4597\0";
        push_varint(&mut dt, ver.len());
        dt.extend_from_slice(ver);
        dt.push(DATA_INSERT_PARAMS);
        push_varint(&mut dt, 12);
        dt.extend_from_slice(&[0u8; 12]);
        let mut params = Vec::new();
        for (id, value) in [
            (MIXER_PARAM_VOLUME, volume),
            (MIXER_PARAM_PAN, pan),
            (208, eq_low),
            (64, route),
        ] {
            params.extend_from_slice(&[0u8; 4]);
            params.push(id);
            params.push(0);
            params.extend_from_slice(&(0u16 << 6).to_le_bytes()); // insert 0, slot 0
            params.extend_from_slice(&value.to_le_bytes());
        }
        dt.push(DATA_MIXER_PARAMS);
        push_varint(&mut dt, params.len());
        dt.extend_from_slice(&params);
        let mut out = Vec::new();
        out.extend_from_slice(b"FLhd");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&96u16.to_le_bytes());
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
        out.extend_from_slice(&dt);
        out
    }

    #[test]
    fn master_fader_pan_and_eq_changes_are_reported() {
        let parse =
            |v, p, eq, route| parse_flp_bytes(&flp_with_master_params(v, p, eq, route)).unwrap();
        let base = parse(10_000, 0, 0, 12_800);
        assert_eq!(
            base.mixer_inserts.len(),
            1,
            "Master is listed even without effects"
        );
        assert_eq!(base.mixer_inserts[0].volume, Some(10_000));
        assert_eq!(base.mixer_inserts[0].pan, Some(0));

        let lines = |new: &ProjectManifest| crate::diff_manifests(&base, new).summary_lines;
        assert_eq!(
            lines(&parse(8_000, 0, 0, 12_800)),
            vec!["Mixer Master: volume changed"]
        );
        assert_eq!(
            lines(&parse(10_000, -20, 0, 12_800)),
            vec!["Mixer Master: pan changed"]
        );
        assert_eq!(
            lines(&parse(10_000, 0, 300, 12_800)),
            vec!["Mixer Master: EQ, effect on/off or mix changed"]
        );
        // Routing levels are not compared, and nothing changed means no lines.
        assert!(lines(&parse(10_000, 0, 0, 0)).is_empty());
        assert!(lines(&parse(10_000, 0, 0, 12_800)).is_empty());

        // Versions pushed by older daemons recorded no levels: never a change.
        let mut old = base.clone();
        old.mixer_inserts[0].volume = None;
        old.mixer_inserts[0].pan = None;
        old.mixer_inserts[0].mixer_params_hash = None;
        assert!(crate::diff_manifests(&old, &parse(8_000, 30, 300, 0))
            .summary_lines
            .is_empty());
    }

    #[test]
    fn automation_clip_edits_are_reported_and_events_listed() {
        let clip = |points: &[u8]| {
            let mut dt = Vec::new();
            dt.push(TEXT_VERSION);
            let ver = b"24.2.2.4597\0";
            push_varint(&mut dt, ver.len());
            dt.extend_from_slice(ver);
            dt.push(WORD_NEW_CHAN);
            dt.extend_from_slice(&0u16.to_le_bytes());
            push_utf16_event(&mut dt, TEXT_DISPLAY_NAME, "Filter sweep");
            dt.push(DATA_AUTOMATION);
            push_varint(&mut dt, points.len());
            dt.extend_from_slice(points);
            let mut out = Vec::new();
            out.extend_from_slice(b"FLhd");
            out.extend_from_slice(&6u32.to_le_bytes());
            out.extend_from_slice(&0i16.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&96u16.to_le_bytes());
            out.extend_from_slice(b"FLdt");
            out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
            out.extend_from_slice(&dt);
            out
        };
        let (a, b) = (clip(&[1, 2, 3, 4]), clip(&[1, 2, 9, 4]));
        let diff =
            crate::diff_manifests(&parse_flp_bytes(&a).unwrap(), &parse_flp_bytes(&b).unwrap());
        assert_eq!(
            diff.summary_lines,
            vec!["Automation clip 'Filter sweep': points edited"]
        );

        let events = list_events(&b).unwrap();
        let auto = events.iter().find(|e| e.id == DATA_AUTOMATION).unwrap();
        assert_eq!((auto.channel, auto.len), (Some(0), 4));
        let before = list_events(&a).unwrap();
        assert_eq!(before.len(), events.len());
        assert_ne!(before.last().unwrap().hash, auto.hash);
    }

    /// Mixer slots, each with a wrapper event (window settings) and a plugin state.
    fn flp_with_wrapped_slots(slots: &[(&[u8], &str)]) -> Vec<u8> {
        let mut dt = Vec::new();
        dt.push(TEXT_VERSION);
        let ver = b"24.2.2.4597\0";
        push_varint(&mut dt, ver.len());
        dt.extend_from_slice(ver);
        dt.push(DATA_INSERT_PARAMS);
        push_varint(&mut dt, 12);
        dt.extend_from_slice(&[0u8; 12]);
        for (slot, (wrapper, state)) in slots.iter().enumerate() {
            push_utf16_event(&mut dt, TEXT_PLUGIN_NAME, "Fruity Wrapper");
            dt.push(DATA_PLUGIN_WRAPPER);
            push_varint(&mut dt, wrapper.len());
            dt.extend_from_slice(wrapper);
            dt.push(DATA_PLUGIN_STATE);
            push_varint(&mut dt, state.len());
            dt.extend_from_slice(state.as_bytes());
            dt.push(WORD_SLOT_INDEX);
            dt.extend_from_slice(&(slot as u16).to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"FLhd");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&96u16.to_le_bytes());
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
        out.extend_from_slice(&dt);
        out
    }

    #[test]
    fn a_pull_keeps_this_computers_flint_window() {
        let flint = flint_xml("0123456789abcdef0123456789abcdef", "master");
        let other = "OTHER PLUGIN STATE";
        // Pushed from the other computer: FLint minimized there, another effect after it.
        let pulled = flp_with_wrapped_slots(&[(b"theirs-minimized", &flint), (b"their-fx", other)]);
        // What this computer had open: FLint's window docked and visible.
        let local = flp_with_wrapped_slots(&[(b"mine-docked", &flint), (b"my-fx-window", other)]);

        let (kept, n) = keep_flint_window_state(&pulled, &local).unwrap();
        assert_eq!(n, 1);
        let wrappers: Vec<Vec<u8>> = {
            let (_, _, events) = scan_events(&kept).unwrap();
            events
                .iter()
                .filter(|e| e.id == DATA_PLUGIN_WRAPPER)
                .map(|e| kept[e.payload.clone()].to_vec())
                .collect()
        };
        // FLint's window is this computer's; the other effect's is untouched.
        assert_eq!(
            wrappers,
            vec![b"mine-docked".to_vec(), b"their-fx".to_vec()]
        );
        // Nothing musical changed, and the file still parses the same.
        let a = parse_flp_bytes(&pulled).unwrap();
        let b = parse_flp_bytes(&kept).unwrap();
        assert!(crate::diff_manifests(&a, &b).summary_lines.is_empty());
        assert_eq!(a.flint_instances, b.flint_instances);

        // No FLint of the same binding in the local project: nothing to keep.
        let elsewhere = flp_with_wrapped_slots(&[(
            b"x",
            &flint_xml("fedcba9876543210fedcba9876543210", "master"),
        )]);
        let (same, n) = keep_flint_window_state(&pulled, &elsewhere).unwrap();
        assert_eq!((same, n), (pulled.clone(), 0));
    }

    #[test]
    fn slots_show_each_plugins_window_and_flint_binding() {
        // A 52-byte wrapper event: flags at 16, width and height at 44 and 48.
        let wrapper = |flags: u16, w: u32, h: u32| {
            let mut b = vec![0u8; 52];
            b[16..18].copy_from_slice(&flags.to_le_bytes());
            b[44..48].copy_from_slice(&w.to_le_bytes());
            b[48..52].copy_from_slice(&h.to_le_bytes());
            b
        };
        let id = "0123456789abcdef0123456789abcdef";
        let flint = flint_xml(id, "master");
        let minimized = wrapper(1 | 256, 160, 25);
        let docked = wrapper(1, 540, 680);
        let flp = flp_with_wrapped_slots(&[(&minimized, &flint), (&docked, "SHAPERBOX")]);

        let slots = plugin_slots(&flp).unwrap();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0].location, "Mixer Master, slot 1");
        assert_eq!(slots[0].plugin_name, "Fruity Wrapper");
        assert_eq!(slots[0].flint_binding_id.as_deref(), Some(id));
        let w = slots[0].wrapper.as_ref().unwrap();
        assert_eq!((w.width, w.height), (Some(160), Some(25)));
        assert_eq!(w.flag_names(), vec!["visible", "minimized"]);
        assert_eq!(slots[1].location, "Mixer Master, slot 2");
        assert_eq!(slots[1].flint_binding_id, None);
        assert_eq!(slots[1].state_len, "SHAPERBOX".len());
        let w = slots[1].wrapper.as_ref().unwrap();
        assert_eq!(
            (w.width, w.height, w.flag_names()),
            (Some(540), Some(680), vec!["visible"])
        );

        // A short wrapper event: sizes unknown, nothing read past its end.
        let short = flp_with_wrapped_slots(&[(b"tiny", &flint)]);
        let w = plugin_slots(&short).unwrap()[0].wrapper.clone().unwrap();
        assert_eq!((w.len, w.flags, w.width), (4, None, None));
    }

    #[test]
    fn flint_own_state_is_never_a_settings_change() {
        // Same project, FLint's state differs (another instance id, another role).
        let a = parse_flp_bytes(&build_flp_with_plugin_states(&[&flint_xml(
            "0123456789abcdef0123456789abcdef",
            "master",
        )]))
        .unwrap();
        let b = parse_flp_bytes(&build_flp_with_plugin_states(&[&flint_xml(
            "fedcba9876543210fedcba9876543210",
            "track",
        )]))
        .unwrap();
        let diff = crate::diff_manifests(&a, &b);
        assert!(diff.summary_lines.is_empty(), "{:?}", diff.summary_lines);
        assert!(diff.changed_plugin_settings.is_empty());
    }

    #[test]
    fn project_without_flint_reports_none_saved() {
        let bytes = build_synthetic_flp(120_000, Some("Fruity Limiter"));
        let manifest = parse_flp_bytes(&bytes).unwrap();
        assert_eq!(manifest.flint_instances, Some(Vec::new()));
        assert_eq!(manifest.flint_saved(), Some(false));
        // Manifests stored by older daemons have no field: unknown, not "missing".
        let mut old = serde_json::to_value(&manifest).unwrap();
        old.as_object_mut().unwrap().remove("flint_instances");
        let old: ProjectManifest = serde_json::from_value(old).unwrap();
        assert_eq!(old.flint_saved(), None);
    }

    #[test]
    fn invalid_flint_binding_ids_are_ignored() {
        let bad = [
            flint_xml("short", "master"),
            flint_xml("../../etc/passwd/xxxxxxxx", "master"),
            "<FLintState version=\"1\" role=\"master\"/>".to_string(),
            "<FLintState bindingId=\"0123456789abcdef".to_string(), // no closing '>'
        ];
        let refs: Vec<&str> = bad.iter().map(String::as_str).collect();
        let bytes = build_flp_with_plugin_states(&refs);
        assert_eq!(flint_instances(&bytes).unwrap(), Vec::new());
        // An unknown role falls back to master; the attribute name must match exactly.
        let odd = "<FLintState xbindingId=\"aaaaaaaaaaaaaaaa\" bindingId=\"bbbbbbbbbbbbbbbb\" role=\"weird\"/>";
        let bytes = build_flp_with_plugin_states(&[odd]);
        let found = flint_instances(&bytes).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].binding_id, "bbbbbbbbbbbbbbbb");
        assert_eq!(found[0].role, "master");
    }
}
