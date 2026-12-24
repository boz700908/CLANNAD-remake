//! Component tests for the decoder.
//!
//! Fixtures are synthesised in-memory so the suite never depends on an original
//! installation. An optional read-only smoke test runs against `.legacy-ref/`
//! when the developer has a copy (`CLANNAD_LEGACY_REF`).

use clannad_legacy::{cg, global, locate, lzss, read_flags, slot, steam, tables, Snapshot};

/// Compress `data` with the Siglus LZSS variant, emitting only literals.
fn store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(8) {
        out.push(0xFF);
        out.extend_from_slice(chunk);
    }
    out.push(0);
    out
}

/// Mask a payload with a 256-byte table.
fn mask(payload: &[u8], table: &[u8; 256]) -> Vec<u8> {
    payload
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ table[i % 256])
        .collect()
}

/// Build a masked container: 8-byte header, then the LZSS stream.
fn container(data: &[u8], table: &[u8; 256], prefix: &[u8]) -> Vec<u8> {
    let stream = store(data);
    let mut header = Vec::with_capacity(8 + stream.len());
    header.extend_from_slice(&((stream.len() + 8) as u32).to_le_bytes());
    header.extend_from_slice(&(data.len() as u32).to_le_bytes());
    header.extend_from_slice(&stream);
    let mut file = prefix.to_vec();
    file.extend(mask(&header, table));
    file
}

fn table() -> [u8; 256] {
    let mut table = [0u8; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        *slot = (i as u8).wrapping_mul(37).wrapping_add(11);
    }
    table
}

// Make the pointers independently from the reader. Real profiles have both
// variable-length names and an optional extra field after the third bank.
fn global_fixture(name: &str, extra: usize) -> Vec<u8> {
    fn append(out: &mut Vec<u8>, count: u32, data: &[u8]) {
        let end = (out.len() + 8 + data.len()) as u32;
        out.extend(end.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(data);
    }
    let mut out = vec![0; 8];
    append(&mut out, 2000, &[0; 8000]);
    append(&mut out, 2000, &[0; 8000]);
    append(&mut out, 2000, &vec![0; 8000 + extra]);
    let mut names = (name.encode_utf16().count() as u32).to_le_bytes().to_vec();
    for unit in name.encode_utf16() {
        names.extend(unit.to_le_bytes());
    }
    names.extend([0; 701 * 4]);
    append(&mut out, 702, &names);
    out.extend([0; 4]);
    append(&mut out, 1000, &[0; 4000]);
    append(&mut out, 51, &[0; 204]);
    out
}

fn slot_fixture(arrays: usize, month: i32, day: i32) -> Vec<u8> {
    let mut decoded = 8u32.to_le_bytes().to_vec();
    for unit in "seen3415".encode_utf16() {
        decoded.extend_from_slice(&unit.to_le_bytes());
    }
    decoded.extend_from_slice(&130u32.to_le_bytes());
    decoded.resize(24 + arrays * 8008, 0);
    for index in 0..arrays {
        let cursor = 24 + index * 8008;
        decoded[cursor..cursor + 4].copy_from_slice(&2000u32.to_le_bytes());
        if index == 5 {
            let base = cursor + 4;
            for (at, value) in [(1109, month), (1110, day), (1111, 2)] {
                decoded[base + at * 4..base + (at + 1) * 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    decoded
}

#[test]
fn legacy07_lzss_round_trips_literals_and_back_references() {
    let text = b"CLANNAD CLANNAD CLANNAD".to_vec();
    let stream = store(&text);
    assert_eq!(lzss::decompress(&stream, text.len()).unwrap(), text);

    // A back reference: three literals, then copy six bytes from distance three.
    let mut packed = vec![0b0000_0111u8];
    packed.extend_from_slice(b"abc");
    packed.extend_from_slice(&((3u16 << 4) | 4).to_le_bytes());
    packed.push(8);
    assert_eq!(lzss::decompress(&packed, 9).unwrap(), b"abcabcabc".to_vec());
}

#[test]
fn legacy08_lzss_rejects_impossible_back_references() {
    let mut packed = vec![0b0000_0000u8];
    packed.extend_from_slice(&((100u16 << 4) | 4).to_le_bytes());
    assert!(lzss::decompress(&packed, 16).is_err());
}

#[test]
fn legacy09_container_reports_a_masked_size_mismatch() {
    let table = table();
    let payload = b"hello world".to_vec();
    let file = container(&payload, &table, b"title");
    assert_eq!(
        lzss::container(&file, 5, &table, "test.sav").unwrap(),
        payload
    );

    // Corrupt the declared original size so the decoder must refuse it.
    let mut broken = file.clone();
    let mut masked = lzss::unmask(&file[5..], &table);
    masked[4..8].copy_from_slice(&999u32.to_le_bytes());
    let remasked = mask(&masked, &table);
    broken.truncate(5);
    broken.extend_from_slice(&remasked);
    assert!(lzss::container(&broken, 5, &table, "test.sav").is_err());
}

#[test]
fn legacy10_mask_discovery_accepts_the_right_table_only() {
    let table = table();
    let mut decoded = global_fixture("", 0);
    decoded[0x10..0x14].copy_from_slice(&7i32.to_le_bytes());
    let real = container(&decoded, &table, &[0u8; 12]);

    assert!(locate::validates(&table, &real));
    let wrong = {
        let mut wrong = table;
        wrong[0] ^= 0xFF;
        wrong
    };
    assert!(!locate::validates(&wrong, &real));
    assert!(!locate::validates(&table, b"not a save"));
}

#[test]
fn legacy11_global_parses_flags_cg_and_bgm_tables() {
    let table = table();
    let mut decoded = global_fixture("测试名字", 0);
    decoded[0x10..0x14].copy_from_slice(&8i32.to_le_bytes()); // g[0] = 8
    decoded[0x10 + 4..0x10 + 8].copy_from_slice(&1i32.to_le_bytes()); // g[1] = 1
    decoded[0x68f4..0x68f8].copy_from_slice(&1i32.to_le_bytes()); // cg[0]
    decoded[0x789c..0x78a0].copy_from_slice(&1i32.to_le_bytes()); // bgm[0]

    let file = container(&decoded, &table, &[0u8; 12]);
    let dir = tempdir();
    let path = dir.join("global.sav");
    std::fs::write(&path, &file).unwrap();

    let parsed = global::Global::read(&path, &table).unwrap();
    assert_eq!(parsed.g[0], 8);
    assert_eq!(parsed.g[1], 1);
    assert_eq!(parsed.cg[0], 1);
    assert_eq!(parsed.bgm[0], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn global_uses_recorded_boundaries_and_skips_headers() {
    for (name, extra) in [("", 0), ("测试名字", 0), ("测试名字", 6)] {
        let mut data = global_fixture(name, extra);
        let end = data.len();
        data[end - 204 - 8 - 4..end - 204 - 8].copy_from_slice(&1i32.to_le_bytes());
        data[end - 4..].copy_from_slice(&1i32.to_le_bytes());
        let parsed = global::Global::parse(&data).unwrap();
        assert_eq!(parsed.names.first().map(String::as_str).unwrap_or(""), name);
        assert_eq!(parsed.cg[999], 1);
        assert!(parsed.cg[..999].iter().all(|&n| n == 0));
        assert_eq!(parsed.bgm[50], 1);
        assert!(parsed.bgm[..50].iter().all(|&n| n == 0));
    }
}

#[test]
fn global_rejects_corrupt_boundaries_and_counts() {
    let data = global_fixture("测试名字", 0);
    for (at, value) in [(8, 0u32), (0x5de0, u32::MAX), (0x68ec, 10), (0x7898, 52)] {
        let mut broken = data.clone();
        broken[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(global::Global::parse(&broken).is_err());
    }
    assert!(global::Global::parse(&data[..data.len() - 1]).is_err());
}

#[test]
fn legacy12_achievement_bits_read_the_documented_slot_range() {
    let mut parsed = global::Global {
        g: vec![0; 2000],
        ..Default::default()
    };
    // Achievement N lives in g[100 + N]: a real save stores the prologue at
    // g[101] and the last achievement at g[122]. g[100] is not a slot.
    parsed.g[100] = 1; // ignored
    parsed.g[101] = 1; // id 1
    parsed.g[103] = 1; // id 3
    parsed.g[122] = 1; // id 22
    let (ids, count) = global::achievement_bits(&parsed).unwrap();
    assert_eq!(ids, vec![1, 3, 22]);
    assert_eq!(count, 3);
}

#[test]
fn legacy13_slot_reads_bookmark_and_local_flags_for_both_layouts() {
    for arrays in [8usize, 16] {
        let decoded = slot_fixture(arrays, 4, 15);
        let parsed = slot::Slot::parse(&decoded).unwrap();
        assert_eq!(parsed.scene, "seen3415");
        assert_eq!(parsed.line, 130);
        assert_eq!(parsed.day(), Some(415));
        assert_eq!(parsed.review_day(), Some(15));
        assert_eq!(parsed.weekday(), Some(2));
    }
}

#[test]
fn unsupported_and_truncated_array_layouts_are_rejected() {
    for arrays in [0, 1, 2, 6, 7, 9, 15, 17] {
        assert!(
            slot::Slot::parse(&slot_fixture(arrays, 4, 15)).is_err(),
            "accepted unsupported array count {arrays}"
        );
    }
    let decoded = slot_fixture(8, 4, 15);
    for end in [24, 24 + 6 * 8008, 24 + 7 * 8008 + 3, decoded.len() - 5] {
        assert!(slot::Slot::parse(&decoded[..end]).is_err());
    }
}

#[test]
fn mixed_array_layouts_are_rejected_instead_of_selecting_a_longer_copy() {
    let mut decoded = slot_fixture(8, 4, 15);
    decoded.extend([0; 64]);
    decoded.extend_from_slice(&slot_fixture(16, 5, 5)[24..]);
    let error = slot::Slot::parse(&decoded).unwrap_err();
    assert!(error.to_string().contains("混用"));
}

#[test]
fn later_history_and_variable_copies_do_not_replace_the_current_state() {
    let mut decoded = slot_fixture(8, 4, 15);
    let mut historical = slot_fixture(8, 5, 5);
    historical[20..24].copy_from_slice(&999u32.to_le_bytes());
    decoded.extend([0; 64]);
    decoded.extend_from_slice(&historical);
    let parsed = slot::Slot::parse(&decoded).unwrap();
    assert_eq!(parsed.line, 130);
    assert_eq!(parsed.day(), Some(415));
}

#[test]
fn ambiguous_current_bookmarks_are_rejected() {
    let mut decoded = slot_fixture(8, 4, 15);
    let mut other = slot_fixture(8, 4, 15);
    other[20..24].copy_from_slice(&846u32.to_le_bytes());
    decoded.splice(24..24, other[..24].iter().copied());
    assert!(slot::Slot::parse(&decoded)
        .unwrap_err()
        .to_string()
        .contains("多个不同书签"));
}

#[test]
fn historical_bookmarks_cannot_repair_a_damaged_current_bookmark() {
    let mut decoded = slot_fixture(8, 4, 15);
    decoded[..24].fill(0);
    decoded.extend_from_slice(&slot_fixture(8, 4, 15)[..24]);
    assert!(slot::Slot::parse(&decoded).is_err());

    let mut decoded = slot_fixture(8, 4, 15);
    decoded[1] = 1; // 0x08 is only one byte of an invalid length word.
    assert!(slot::Slot::parse(&decoded).is_err());
}

#[test]
fn values_equal_to_array_counts_are_not_mistaken_for_group_headers() {
    let mut decoded = slot_fixture(16, 4, 15);
    decoded[20..24].copy_from_slice(&2000u32.to_le_bytes());
    for index in 0..16 {
        let at = 24 + index * 8008 + 4 + 10 * 4;
        decoded[at..at + 4].copy_from_slice(&2000i32.to_le_bytes());
    }
    let parsed = slot::Slot::parse(&decoded).unwrap();
    assert_eq!(parsed.line, 2000);
    assert_eq!(parsed.local[10], 2000);
    assert_eq!(parsed.day(), Some(415));
}

#[test]
fn compressed_lengths_must_match_the_complete_payload() {
    let table = table();
    let good = container(b"abc", &table, b"prefix");
    for declared in [0u32, 8, 12, 1012] {
        let mut payload = lzss::unmask(&good[6..], &table);
        payload[..4].copy_from_slice(&declared.to_le_bytes());
        let mut broken = b"prefix".to_vec();
        broken.extend(mask(&payload, &table));
        assert!(lzss::container(&broken, 6, &table, "test.sav").is_err());
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(lzss::container(&trailing, 6, &table, "test.sav").is_err());
}

#[test]
fn decompression_bounds_and_early_end_are_enforced() {
    assert!(lzss::decompress(&[], lzss::MAX_DECODED_BYTES + 1).is_err());
    assert!(lzss::decompress(&[0, 0, 0], 1).is_err());
    assert!(lzss::decompress(&[1, b'a'], 2).is_err());
    // One literal followed by a three-byte reference exceeds the declared size.
    assert!(lzss::decompress(&[1, b'a', 0x11, 0], 2).is_err());
    let mut oversized = container(b"abc", &[0; 256], &[]);
    oversized[4..8].copy_from_slice(&((lzss::MAX_DECODED_BYTES + 1) as u32).to_le_bytes());
    assert!(lzss::container(&oversized, 0, &[0; 256], "oversized").is_err());
}

#[test]
fn mask_validation_requires_a_real_global_layout() {
    assert!(!locate::validates(
        &table(),
        &container(b"not a global save", &table(), &[0; 12])
    ));
}

#[test]
fn mask_discovery_includes_the_last_aligned_candidate() {
    let directory = tempdir();
    let saves = directory.join("savedata_zh");
    std::fs::create_dir_all(&saves).unwrap();
    let global = container(&global_fixture("", 0), &table(), &[0; 12]);
    std::fs::write(saves.join("global.sav"), global).unwrap();
    let mut engine = vec![0; 768];
    engine[512..].copy_from_slice(&table());
    let exe = directory.join("SiglusEngine_Steam.exe");
    std::fs::write(&exe, engine).unwrap();
    assert_eq!(locate::mask(&exe).unwrap(), table());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn mask_validation_uses_the_explicitly_selected_save_folder() {
    let directory = tempdir();
    let first = directory.join("savedata_zh");
    let selected = directory.join("SAVEDATA");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&selected).unwrap();
    std::fs::write(first.join("global.sav"), b"damaged other profile").unwrap();
    std::fs::write(
        selected.join("global.sav"),
        container(&global_fixture("", 0), &table(), &[0; 12]),
    )
    .unwrap();
    let mut engine = vec![0; 768];
    engine[512..].copy_from_slice(&table());
    std::fs::write(directory.join("SiglusEngine_Steam.exe"), engine).unwrap();
    let source = clannad_legacy::Source::open(&selected).unwrap();
    assert_eq!(source.save_dir, selected);
    assert_eq!(source.mask, table());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn legacy14_slot_bookmark_maps_to_a_remake_node() {
    let node = tables::node_id("seen3415", 130).expect("known bookmark");
    assert_eq!(node, "chapter2.ryou.02002430");
    // Nine of the observed slots stop one line before the speaking node.
    assert!(tables::node_id("seen3415", 320).is_none());
    assert!(tables::node_id_on_next_line("seen3415", 320).is_some());
}

#[test]
fn legacy15_cg_entries_parse_and_filter_by_flag_number() {
    let mut decoded = Vec::new();
    for (index, name) in ["FGNG01A", "FGNG01B", "BG029C"].iter().enumerate() {
        let mut record = [0u8; 60];
        record[..name.len()].copy_from_slice(name.as_bytes());
        record[32..36].copy_from_slice(&(index as u32).to_le_bytes());
        decoded.extend_from_slice(&record);
    }
    let entries = cg::parse(&decoded).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].name, "FGNG01A");
    assert_eq!(entries[2].flag, 2);

    let unlocked = cg::unlocked_names(&entries, &[1, 0, 5]);
    assert_eq!(unlocked, vec!["FGNG01A".to_string(), "BG029C".to_string()]);
}

#[test]
fn legacy16_read_sav_flags_map_to_scene_lines() {
    let mut decoded = Vec::new();
    let name = "seen3415";
    decoded.extend_from_slice(&(name.len() as u32).to_le_bytes());
    for unit in name.encode_utf16() {
        decoded.extend_from_slice(&unit.to_le_bytes());
    }
    decoded.extend_from_slice(&1u32.to_le_bytes());
    decoded.push(0b0000_0010); // only line 130 minus 128 is set below
                               // A second scene with a wider bitmap, line 9 set.
    let other = "seen0414";
    decoded.extend_from_slice(&(other.len() as u32).to_le_bytes());
    for unit in other.encode_utf16() {
        decoded.extend_from_slice(&unit.to_le_bytes());
    }
    decoded.extend_from_slice(&2u32.to_le_bytes());
    decoded.extend_from_slice(&[0b0000_0010, 0b0000_0010]);

    let flags = read_flags::ReadFlags::parse(&decoded).unwrap();
    assert_eq!(flags.scene_count(), 2);
    assert_eq!(flags.read_bit_count(), 3);
    assert!(flags.is_read("seen0414", 1));
    assert!(flags.is_read("seen0414", 9));
    assert!(!flags.is_read("seen0414", 0));
    assert!(!flags.is_read("seen9999", 1));
}

#[test]
fn legacy17_steam_vdf_reads_mask_and_second_precision_times() {
    // cache { 1 { data 0b1010 ; AchievementTimes { "1" 1688456154 "3" 1792843999 } } }
    let mut raw = Vec::new();
    raw.push(0x00);
    raw.extend_from_slice(b"cache\0");
    raw.push(0x00);
    raw.extend_from_slice(b"1\0");
    raw.push(0x02);
    raw.extend_from_slice(b"data\0");
    raw.extend_from_slice(&10i32.to_le_bytes());
    raw.push(0x00);
    raw.extend_from_slice(b"AchievementTimes\0");
    for (key, value) in [("1", 1_688_456_154i32), ("3", 1_792_843_999i32)] {
        raw.push(0x02);
        raw.extend_from_slice(key.as_bytes());
        raw.push(0);
        raw.extend_from_slice(&value.to_le_bytes());
    }
    raw.push(0x08);
    raw.push(0x08);
    raw.push(0x08);

    let stats = steam::Stats::parse(&raw).unwrap();
    assert_eq!(stats.masked_ids(), vec![2, 4]);
    assert_eq!(stats.millis(1), Some(1_688_456_154_000));
    assert_eq!(stats.millis(3), Some(1_792_843_999_000));
    assert_eq!(stats.millis(2), None);
}

#[test]
fn legacy18_corrupt_inputs_are_rejected_without_panicking() {
    let table = table();
    assert!(lzss::container(&[], 0, &table, "empty").is_err());
    assert!(lzss::container(b"short", 0, &table, "short").is_err());
    assert!(global::Global::parse(&[0u8; 12]).is_err());
    assert!(slot::Slot::parse(&[0u8; 12]).is_err());
    assert!(read_flags::ReadFlags::parse(&[]).is_err());
    assert!(cg::parse(&[0u8; 59]).is_err());
    assert!(steam::Stats::parse(b"\x00cache\x00\x08").is_err());
}

#[test]
fn legacy19_read_only_install_smoke_test() {
    let Ok(root) = std::env::var("CLANNAD_LEGACY_REF") else {
        return;
    };
    let path = std::path::Path::new(&root);
    if !path.join("original/SiglusEngine_Steam.exe").is_file() {
        return;
    }
    let snapshot = Snapshot::read(path.join("original"), None).expect("decode reference");
    // Every slot file the reference copy ships must decode and map to a node.
    let mut exact = 0usize;
    let mut next_line = 0usize;
    for (index, decoded) in &snapshot.slots {
        if snapshot.node_id(decoded).is_some() {
            exact += 1;
            continue;
        }
        // The original stops one line before the speaking node in some slots.
        assert!(
            tables::node_id_on_next_line(&decoded.scene, decoded.line).is_some(),
            "slot {index:04} ({:?}:{}) did not map to a remake node",
            decoded.scene,
            decoded.line
        );
        next_line += 1;
    }
    assert_eq!(
        exact + next_line,
        41,
        "only {} slots decoded",
        exact + next_line
    );
    assert_eq!((exact, next_line), (32, 9), "exact/line+1 split drifted");
    assert!(!snapshot.global.g.is_empty());
    assert!(snapshot.story_flags().unwrap().len() >= 20);
    assert!(!snapshot.unlocked_cg().is_empty());
    assert!(!snapshot.heard_themes().is_empty());
    assert!(snapshot
        .read_flags
        .as_ref()
        .is_some_and(|r| r.read_bit_count() > 0));
}

fn tempdir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "clannad-legacy-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn export_lookup_matches_verified_zh_positions() {
    for (scene, line, ip) in [
        ("seen0414", 145, 12793),
        ("seen0415", 51, 2871),
        ("seen3415", 130, 15484),
        // NL follows the dialogue in the first two scenes and precedes it in the third.
        ("seen0416", 2143, 266632),
        ("seen0555", 100, 11997),
        ("seen6506", 443, 50629),
        // The first speaker of a parallel message, including alternate starts.
        ("seen1005", 1099, 134069),
        ("seen3419", 178, 19671),
        ("seen1514", 575, 74595),
        ("seen1514", 578, 74716),
    ] {
        let position = tables::bookmark(tables::node_id(scene, line).unwrap()).unwrap();
        assert_eq!(
            (position.scene, position.line, position.ip),
            (scene, line, ip)
        );
    }
    assert!(tables::bookmark("missing").is_none());
}

#[test]
fn export_index_resolves_each_line_without_unexpected_aliases() {
    let mut sites = std::collections::HashMap::new();
    let mut shared = Vec::new();
    let bytes = include_bytes!("../../../assets/legacy/bookmarks.bin");
    assert_eq!(bytes.len() % 8, 0);
    for row in bytes.chunks_exact(8) {
        let scene = format!("seen{:04}", u16::from_le_bytes([row[0], row[1]]));
        let line = u16::from_le_bytes([row[2], row[3]]) as u32;
        let node = tables::node_id(&scene, line).unwrap();
        let book = tables::bookmark(node).unwrap();
        assert_eq!((book.scene, book.line), (scene.as_str(), line));
        assert_ne!(book.ip, 0, "{node}");
        if let Some(previous) = sites.insert((book.scene, book.ip), line) {
            shared.push((book.scene, previous, line));
        }
    }
    assert_eq!(shared, [("seen1518", 1001, 1007)]);
}

#[test]
fn shared_parallel_entry_requires_the_matching_third_speaker() {
    let route = "@渚と付き合っている";
    assert_eq!(tables::local_slot(route), Some(136));
    for (line, dating) in [(1001, 1), (1007, 0)] {
        let node = tables::node_id("seen1518", line).unwrap();
        let book = tables::bookmark(node).unwrap();
        assert_eq!((book.line, book.ip), (line, 143922));
        assert_eq!(
            book.validate_route(&Default::default()).is_ok(),
            dating == 0
        );
        for value in [0, 1, 2] {
            let flags = [(route.to_owned(), value)].into();
            assert_eq!(book.validate_route(&flags).is_ok(), value == dating);
        }
    }
}

#[test]
fn call_sites_distinguish_two_visits_to_the_same_scene() {
    for (cursor, line, ip) in [(1117, 453, 62088), (1431, 932, 121959)] {
        let call = tables::return_sites(&[cursor], "seen4415").unwrap()[0];
        assert_eq!(
            (call.caller.as_str(), call.line, call.ip),
            ("seen0415", line, ip)
        );
    }
    assert!(tables::return_sites(&[1431], "seen0415").is_err());
    assert!(tables::return_sites(&[1117, 1431], "seen4415").is_err());
    assert!(tables::return_sites(&[usize::MAX], "seen4415").is_err());
}

#[test]
fn portraits_must_have_distinct_original_layers() {
    use clannad_legacy::export::Portrait;
    let mut group = vec![
        Portrait::new("CGKY12", 243, 255).unwrap(),
        Portrait::new("cgry12", -243, 255).unwrap(),
    ];
    assert!(Portrait::validate_group(&group).is_ok());
    group.push(Portrait::new("CGKY22", 0, 185).unwrap());
    assert!(Portrait::validate_group(&group).is_err());
    assert!(Portrait::new("CGXX10", 0, 255).is_err());
    assert!(Portrait::new("CGKY12", i32::MIN, 255).is_err());
}
