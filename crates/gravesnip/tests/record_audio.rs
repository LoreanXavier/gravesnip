//! Records with the mic source on through `--test-record` in its headless
//! audio mode (`SNIP_TEST_AUDIO=1`: black frames, no window, no screen
//! capture), then reads the report the exe writes after decoding the MP4's
//! audio track. The MP4 is deleted by the exe; only the JSON stays, in a
//! temp folder this test removes.
//!
//! `mic_sine_*` replace the device with a sine (GRAVESNIP_TEST_MIC_SINE)
//! and run everywhere. The `real_mic_*` tests capture a few seconds from a
//! real device and are ignored by default; run them with
//! `GRAVESNIP_TEST_REAL_MIC_ID=<endpoint id>` and
//! `GRAVESNIP_TEST_REAL_MIC_NAME=<friendly name>` set.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    dir: PathBuf,
}

impl Run {
    fn new(name: &str) -> Run {
        let dir =
            std::env::temp_dir().join(format!("gravesnip-audio-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        Run { dir }
    }

    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    /// `None` only on a CI runner whose Windows image cannot start a
    /// recording at all (GitHub's Windows Server runners fail here with
    /// E_NOINTERFACE: no media encoder there). Everywhere else a failed
    /// start fails the test.
    fn record(&self, seconds: &str, env: &[(&str, &str)]) -> Option<serde_json::Value> {
        let out = self.dir.join("rec.mp4");
        let mut c = Command::new(env!("CARGO_BIN_EXE_gravesnip"));
        c.args(["--test-record", seconds])
            .arg(&out)
            .env("SNIP_TEST_AUDIO", "1")
            .env("GRAVESNIP_DATA_DIR", self.data())
            .env(
                "GRAVESNIP_INSTANCE",
                format!("audio-it-{}", std::process::id()),
            )
            .env("GRAVESNIP_REG_ROOT", "Software\\gravesnip-test\\audio-it")
            .env_remove("SNIP_TEST_MIC")
            .env_remove("SNIP_TEST_KEEP")
            .env_remove("SNIP_TEST_SWITCH_MIC")
            .env_remove("GRAVESNIP_TEST_MIC_SINE");
        for (k, v) in env {
            c.env(k, v);
        }
        let code = c.status().expect("run gravesnip").code();
        assert!(!out.exists(), "the recording must not be left behind");
        let json = read_json(&out);
        let start_failed = json["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("start:"));
        if code != Some(0) && start_failed && std::env::var_os("GITHUB_ACTIONS").is_some() {
            eprintln!("skipped: this runner cannot start a recording: {json}");
            return None;
        }
        assert_eq!(code, Some(0), "{json}");
        Some(json)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn read_json(out: &Path) -> serde_json::Value {
    let mut p = out.as_os_str().to_owned();
    p.push(".json");
    let s = std::fs::read_to_string(PathBuf::from(p)).expect("report written");
    serde_json::from_str(&s).unwrap()
}

fn f(v: &serde_json::Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn mic_source(j: &serde_json::Value) -> &serde_json::Value {
    j["sources"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["source"] == "mic"))
        .unwrap_or_else(|| panic!("no mic source: {j}"))
}

/// A 0.5 amplitude 440 Hz sine in the given device format must reach the
/// file at that level, on both channels and at its pitch.
fn check_sine(format: &str) {
    let run = Run::new(&format.replace('x', "-"));
    let Some(j) = run.record(
        "2.5",
        &[("GRAVESNIP_TEST_MIC_SINE", &format!("440,{format}"))],
    ) else {
        return;
    };
    let m = mic_source(&j);
    assert_eq!(m["started"], true, "{format}: {j}");
    assert!(f(&m["frames"]) > 48000.0 * 2.0, "{format}: {j}");
    assert!(f(&m["mixed_frames"]) > 48000.0 * 2.0, "{format}: {j}");
    for c in 0..2 {
        // Settled: the sine starts as a step a few ms into the file (at
        // its packet's time), and AAC rings at the step.
        let peak = f(&j["peak_settled"][c]);
        let rms = f(&j["rms_settled"][c]);
        assert!(
            (0.47..0.53).contains(&peak),
            "{format} ch{c} peak {peak}: {j}"
        );
        // 0.5 / sqrt(2)
        assert!(
            (0.33..0.375).contains(&rms),
            "{format} ch{c} rms {rms}: {j}"
        );
    }
    let hz = f(&j["hz"]);
    assert!((431.0..449.0).contains(&hz), "{format} hz {hz}: {j}");
    // Every written frame but the first packet's latency carries the mic,
    // up to the end: only the AAC padding (about 15 ms) may be quiet.
    let written = f(&j["audio_frames_written"]);
    assert!(f(&m["mixed_frames"]) > written - 1500.0, "{format}: {j}");
    let tail = f(&j["tail_silence_ms"]);
    assert!(tail < 30.0, "{format} tail {tail} ms: {j}");
    let gap = f(&j["longest_quiet_ms"]);
    assert!(gap < 5.0, "{format} gap {gap} ms: {j}");
}

#[test]
fn mic_sine_mono_44k_16bit() {
    check_sine("1x44100x16");
}

#[test]
fn mic_sine_mono_48k_24bit() {
    check_sine("1x48000x24");
}

#[test]
fn mic_sine_stereo_44k_float() {
    check_sine("2x44100x32f");
}

#[test]
fn mic_sine_stereo_16k_16bit() {
    check_sine("2x16000x16");
}

/// Switching mic during a recording (the bar's mic menu) closes the old
/// device and records the new one from then on, with no gap in the track.
#[test]
fn mic_switch_mid_recording() {
    let run = Run::new("switch");
    let Some(j) = run.record(
        "3",
        &[
            ("GRAVESNIP_TEST_MIC_SINE", "440,1x44100x16"),
            ("SNIP_TEST_SWITCH_MIC", "{0.0.1.00000000}.{test-second-mic}"),
        ],
    ) else {
        return;
    };
    let mics: Vec<&serde_json::Value> = j["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["source"] == "mic")
        .collect();
    assert_eq!(mics.len(), 2, "old and new mic both reported: {j}");
    for m in &mics {
        assert_eq!(m["started"], true, "{j}");
        // Each ran for about half of the 3 s.
        assert!(f(&m["mixed_frames"]) > 48000.0, "{j}");
    }
    // The old device's audio up to the switch is all in the file: the
    // mixer runs LAG_HNS behind, so dropping its timeline at the switch
    // would lose the last 150 ms it captured.
    let old = mics[0];
    assert!(
        f(&old["mixed_frames"]) > f(&old["frames"]) - 960.0,
        "old mic fully mixed: {j}"
    );
    // mixed_frames counts captured frames only, not gap padding.
    let written = f(&j["audio_frames_written"]);
    let mixed: f64 = mics.iter().map(|m| f(&m["mixed_frames"])).sum();
    assert!(mixed > written - 1500.0 - 1440.0, "{j}");
    // No hole where the devices meet (the sine has no quiet stretch).
    let gap = f(&j["longest_quiet_ms"]);
    assert!(gap < 30.0, "gap {gap} ms at the switch: {j}");
    // The new device's sine starts at another phase; AAC rings a little
    // at that step, so the peak may overshoot 0.5 slightly. No overlap:
    // two sines summed would reach about 1.0.
    for c in 0..2 {
        let peak = f(&j["peak"][c]);
        let rms = f(&j["rms_settled"][c]);
        assert!((0.47..0.6).contains(&peak), "ch{c} peak {peak}: {j}");
        assert!((0.33..0.375).contains(&rms), "ch{c} rms {rms}: {j}");
    }
}

/// Picking the device that failed again retries it (the bar's menu, or a
/// device that came back): a second source is started for the same id.
#[test]
fn mic_retry_same_device() {
    let run = Run::new("retry");
    let dead = "{0.0.1.00000000}.{00000000-0000-0000-0000-00000000dead}";
    let Some(j) = run.record(
        "2",
        &[("SNIP_TEST_MIC", dead), ("SNIP_TEST_SWITCH_MIC", dead)],
    ) else {
        return;
    };
    let mics: Vec<&serde_json::Value> = j["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["source"] == "mic")
        .collect();
    assert_eq!(mics.len(), 2, "failed, then retried: {j}");
    for m in mics {
        assert_eq!(m["started"], false, "{j}");
    }
}

/// A mic that cannot be opened ends its own source only: the recording
/// goes on with video and the other audio, and the failure is logged.
#[test]
fn mic_failure_keeps_recording() {
    let run = Run::new("fail");
    let Some(j) = run.record(
        "2",
        &[(
            "SNIP_TEST_MIC",
            "{0.0.1.00000000}.{00000000-0000-0000-0000-00000000dead}",
        )],
    ) else {
        return;
    };
    let m = mic_source(&j);
    assert_eq!(m["started"], false, "{j}");
    assert!(
        m["hresult"].as_str().is_some_and(|h| h.starts_with("0x8")),
        "{j}"
    );
    assert!(f(&j["video_frames"]) >= 50.0, "{j}");
    assert!(f(&j["decoded_frames"]) > 48000.0, "{j}");
    let log = std::fs::read_to_string(run.data().join("metrics.jsonl")).unwrap();
    let ev: Vec<serde_json::Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .filter(|e: &serde_json::Value| e["event"] == "recording_audio_source")
        .collect();
    assert!(
        ev.iter()
            .any(|e| e["source"] == "mic" && e["state"] == "fail" && e["hresult"] == m["hresult"]),
        "{log}"
    );
}

fn real_mic() -> (String, String) {
    (
        std::env::var("GRAVESNIP_TEST_REAL_MIC_ID").expect("GRAVESNIP_TEST_REAL_MIC_ID"),
        std::env::var("GRAVESNIP_TEST_REAL_MIC_NAME").expect("GRAVESNIP_TEST_REAL_MIC_NAME"),
    )
}

/// The device chosen in settings (`recording.mic_device`) is the one that
/// records, and it delivers signal: a live mic is never digital zero.
#[test]
#[ignore = "captures from a real microphone"]
fn real_mic_records_chosen_device() {
    let (id, name) = real_mic();
    let run = Run::new("real");
    let settings = serde_json::json!({ "recording": { "mic_device": id } });
    std::fs::write(run.data().join("settings.json"), settings.to_string()).unwrap();
    let Some(j) = run.record("3", &[]) else {
        return;
    };
    let m = mic_source(&j);
    assert_eq!(m["device"], name.as_str(), "{j}");
    assert_eq!(m["started"], true, "{j}");
    assert!(f(&m["peak"]) > 0.0, "{j}");
    assert!(f(&j["peak"][0]) > 0.0 && f(&j["peak"][1]) > 0.0, "{j}");
}

/// A device that rejects the 48 kHz float request records in its mix
/// format instead.
#[test]
#[ignore = "captures from a real microphone"]
fn real_mic_mix_format_fallback() {
    let (id, _) = real_mic();
    let run = Run::new("fallback");
    let Some(j) = run.record(
        "2",
        &[
            ("SNIP_TEST_MIC", &id),
            ("GRAVESNIP_TEST_NO_AUTOCONVERT", "1"),
        ],
    ) else {
        return;
    };
    let m = mic_source(&j);
    assert_eq!(m["started"], true, "{j}");
    assert!(m["format"].as_str().unwrap().contains("mix format"), "{j}");
    assert!(f(&m["frames"]) > 48000.0, "{j}");
}
