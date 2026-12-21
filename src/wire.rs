//! The ADR-0051 browser shell's wire format: display-protocol messages and
//! delivered events cross the WASM boundary as JSON strings, then the
//! MessagePort as structured clone (ADR-0051 decision 4's pinned wire —
//! this module is that pin, native-tested so the worker and window shells
//! cannot drift from the types).
//!
//! The representation is serde's default for the scene types (externally
//! tagged enums, struct fields named as declared): `{"UpsertSection":{…}}`,
//! `{"PointerDown":[x,y]}`. Ids stay opaque numbers; image pixels ride as a
//! byte array (the demo image is tiny; a binary encoding is a measured-need
//! refinement). Nothing else in the crate commits to an encoding — the
//! derives on `render::scene` are serialization-only.

use crate::render::scene::{Event, Message};
use serde::{Deserialize, Serialize};

/// One driver batch crossing the worker→window boundary: the reconciler's
/// delta messages plus the machine's emitted log lines (the log channel's
/// ride-along, so diagnostics surface in the page console).
#[derive(Serialize, Deserialize, Debug, Default, PartialEq)]
pub struct Batch {
    #[serde(default)]
    pub msgs: Vec<Message>,
    #[serde(default)]
    pub logs: Vec<String>,
}

impl Batch {
    pub fn new(msgs: Vec<Message>, logs: Vec<String>) -> Self {
        Batch { msgs, logs }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("batch serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("batch JSON: {e}"))
    }
}

/// `Vec<Message>` ↔ JSON (the catch-up replay and the delta batches).
pub fn messages_json(msgs: &[Message]) -> String {
    serde_json::to_string(msgs).expect("messages serialize")
}

pub fn messages_from_json(s: &str) -> Result<Vec<Message>, String> {
    serde_json::from_str(s).map_err(|e| format!("messages JSON: {e}"))
}

/// `Vec<Event>` ↔ JSON (the window compositor's routed events, bound for
/// the worker's driver).
pub fn events_json(evs: &[Event]) -> String {
    serde_json::to_string(evs).expect("events serialize")
}

pub fn events_from_json(s: &str) -> Result<Vec<Event>, String> {
    serde_json::from_str(s).map_err(|e| format!("events JSON: {e}"))
}

// ---------------------------------------------------------------------------
// the out-of-band audio fan-out (ADR-0174)

/// One play request: the sound's format, its payload, and the play-time
/// gain. The payload rides the message rather than a reconciler-style
/// resource cache: a play is fire-and-forget and rare, a blip is a few
/// kilobytes, and shipping bytes here keeps a joining window (and an
/// ownership handoff) correct with no request round trip. What the window
/// caches is the *decoded* buffer, keyed by `key` — so the expensive work
/// (base64 → samples → AudioBuffer) happens once per content, and `data` is
/// omitted when the worker knows the owner already holds it (the payload
/// memo, ADR-0174 decision 5).
///
/// The scheduled form (ADR-0183) adds two optional fields: `voice`, the
/// machine-minted id the owner's node registry keys by, and `at`, the
/// absolute owner-clock frame the node starts at (the browser divides by the
/// transport rate). An untracked `sound.play` leaves both absent and starts
/// at arrival.
#[derive(Serialize, Deserialize, Debug, Default, PartialEq, Clone)]
pub struct AudioPlay {
    /// Content key: stable over (encoding, rate, channels, data) — the
    /// window's decoded-buffer cache key.
    pub key: String,
    /// The encoded sample rate in Hz; the device resamples.
    pub rate: u32,
    /// Channel count; the payload interleaves frame-major, channel-minor.
    pub channels: u32,
    /// The encoding case's short name: `pcm8u` or `pcm16le`.
    pub encoding: String,
    /// The play-time gain multiplier.
    pub gain: f64,
    /// The machine-minted voice (a UUID in canonical string form); absent for
    /// an untracked play.
    #[serde(default)]
    pub voice: Option<String>,
    /// The absolute owner-clock frame the voice starts at; absent = now.
    #[serde(default)]
    pub at: Option<i64>,
    /// Base64 of the headerless interleaved sample payload; absent when the
    /// owner is known to have that content key already.
    #[serde(default)]
    pub data: Option<String>,
}

/// The transport basis (ADR-0183): the stored intent the owner needs to plan
/// windows — the song's rate and length, the stored start frame, whether it
/// loops, and whether it is playing. It carries no position: the owner
/// derives that from its own audio clock and the start. The transport's stored
/// gain is not here — the boundary applies it where it builds plays.
#[derive(Serialize, Deserialize, Debug, Default, PartialEq, Clone)]
pub struct AudioTransport {
    /// `ui.screen.song_playing` present.
    #[serde(default)]
    pub playing: bool,
    /// `song.rate` — frames per second, the timeline's clock.
    #[serde(default)]
    pub rate: i64,
    /// `song.frames` — the length, and the loop length.
    #[serde(default)]
    pub frames: i64,
    /// `ui.screen.song_start` (absent = 0).
    #[serde(default)]
    pub start: i64,
    /// `ui.screen.song_loop` present.
    #[serde(default)]
    pub looping: bool,
    /// `ui.screen.song_run`, absent = 0 — the restart nonce. Every
    /// `song.play` bumps it, so a play that changes nothing else is still a
    /// basis change the owner re-epochs on.
    #[serde(default)]
    pub run: i64,
}

/// One audio fan-out message: the plays to perform under the screen's
/// current playback state, resolved at send time (muting silences
/// everything without rewriting any entity).
#[derive(Serialize, Deserialize, Debug, Default, PartialEq, Clone)]
pub struct AudioBatch {
    #[serde(default)]
    pub plays: Vec<AudioPlay>,
    /// The voices to stop (ADR-0183): `sound.stop`, and the owner's own
    /// cancel-the-future rule when a transport stops. The owner stops those
    /// nodes — a scheduled voice that has not started never sounds.
    #[serde(default)]
    pub stops: Vec<String>,
    /// The transport basis, present whenever a transport is stored (ADR-0183).
    /// Absent = no transport; the owner silences and stops refilling.
    #[serde(default)]
    pub transport: Option<AudioTransport>,
    /// `ui.screen.volume`, absent = 1.0.
    #[serde(default = "default_volume")]
    pub volume: f64,
    /// `ui.screen.muted`, absent = false.
    #[serde(default)]
    pub muted: bool,
}

fn default_volume() -> f64 {
    1.0
}

impl AudioBatch {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("audio batch serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("audio batch JSON: {e}"))
    }
}

/// The content key for one sound payload (FNV-1a over the format and the
/// bytes). Content, not identity: two entities carrying identical samples
/// share one decoded buffer.
pub fn audio_key(encoding: &str, rate: u32, channels: u32, data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, b: u8| {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x1000_0000_01b3);
    };
    for b in encoding.bytes() {
        mix(&mut h, b);
    }
    for b in rate
        .to_le_bytes()
        .iter()
        .chain(channels.to_le_bytes().iter())
    {
        mix(&mut h, *b);
    }
    for b in data {
        mix(&mut h, *b);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene::{
        Color, DrawOp, EventKind, Id, LineStyle, Message, Pattern, Point, RectStyle, Rgba, Section,
        Size, Style, TextStyle, Theme,
    };

    /// The audio fan-out's wire pin (ADR-0174): the batch round-trips, the
    /// volume defaults to 1.0 for an absent field, and a play with no
    /// payload (the owner already has that content) decodes.
    #[test]
    fn audio_batch_round_trips() {
        let batch = AudioBatch {
            plays: vec![AudioPlay {
                key: audio_key("pcm8u", 8000, 1, &[0x80, 0x00]),
                rate: 8000,
                channels: 1,
                encoding: "pcm8u".to_string(),
                gain: 0.5,
                voice: Some("01a27219-b65b-700f-8865-15e83dd59e1e".to_string()),
                at: Some(120),
                data: Some("gAA=".to_string()),
            }],
            stops: vec!["01a27219-b65b-700f-8865-15e83dd59e1e".to_string()],
            transport: Some(AudioTransport {
                playing: true,
                rate: 1000,
                frames: 100,
                start: 0,
                looping: true,
                run: 3,
            }),
            volume: 1.0,
            muted: false,
        };
        let back = AudioBatch::from_json(&batch.to_json()).expect("round trip");
        assert_eq!(back, batch);
        // the key is content-derived: one byte of change is a different key
        assert_eq!(
            batch.plays[0].key,
            audio_key("pcm8u", 8000, 1, &[0x80, 0x00])
        );
        assert_ne!(
            batch.plays[0].key,
            audio_key("pcm8u", 8000, 1, &[0x80, 0x01])
        );
        // absent volume/mute defaults; a payload-less play is legal, and a
        // bare batch carries no stops and no transport
        let bare: AudioBatch = serde_json::from_str(
            r#"{"plays":[{"key":"k","rate":8000,"channels":1,"encoding":"pcm8u","gain":1.0}]}"#,
        )
        .expect("minimal batch");
        assert_eq!(bare.volume, 1.0);
        assert!(!bare.muted);
        assert_eq!(bare.plays[0].data, None);
        assert_eq!(bare.plays[0].voice, None);
        assert_eq!(bare.plays[0].at, None);
        assert!(bare.stops.is_empty());
        assert!(bare.transport.is_none());
    }

    /// A representative log: every message category (ADR-0010 decision 1's
    /// resource upload / structure / render, plus focus) and every event
    /// kind (ADR-0052/0053's table).
    fn sample_messages() -> (Vec<Message>, Id) {
        let style_id: Id = 7;
        let child: Id = 12;
        let msgs = vec![
            Message::UploadStyle(
                style_id,
                Style::Rect(RectStyle {
                    stroke_color: Some(Color::Tone),
                    stroke_width: Some(2.0),
                    stroke_pattern: None,
                    fill_color: Some(Color::Background),
                    fill_pattern: Some(3),
                    corner_radius: Some((6.0, 6.0)),
                }),
            ),
            Message::UploadStyle(
                8,
                Style::Text(TextStyle {
                    font_face: 900, // the uploaded face resource's protocol id
                    font_size: 8.0,
                    font_style: vec!["bold".to_string()],
                    text_color: Color::Foreground,
                }),
            ),
            Message::UploadStyle(
                9,
                Style::Line(LineStyle {
                    stroke_color: Some(Color::Foreground),
                    stroke_width: Some(1.0),
                    stroke_pattern: None,
                }),
            ),
            Message::UploadPattern(3, Pattern::from_bits(2, &[true, false, false, true])),
            // the face resource (ADR-0078's paint half): summary + codepoint
            // table, glyph inks referenced as bitmap resources
            Message::UploadFace(
                900,
                crate::render::scene::FaceRes {
                    ascent: 12,
                    descent: 3,
                    line_gap: 1,
                    blank_advance: 5,
                    glyphs: vec![crate::render::scene::FaceGlyph {
                        codepoint: 33,
                        advance: 4,
                        offset: (1, 9),
                        bitmap: 901,
                    }],
                },
            ),
            Message::UploadBitmap(
                901,
                crate::render::scene::Bitmap {
                    width: 2,
                    height: 9,
                    encoding: crate::render::scene::BitmapEncoding::Mono1,
                    data: vec![0b1100_0000; 9 * 1],
                },
            ),
            Message::SetTheme(Theme {
                background: Rgba::new(255, 255, 255, 1.0),
                tint: Rgba::new(255, 255, 0, 1.0),
                tone: Rgba::new(75, 75, 130, 1.0),
                foreground: Rgba::new(0, 0, 0, 1.0),
            }),
            Message::UpsertSection(Section {
                id: 1,
                position: Point::new(0.0, 0.0),
                size: Size::new(280.0, 140.0),
                capture: vec!["ui.event.pointer.down".to_string()],
                children: vec![child],
                caret: None,
                playhead: None,
                step: Some(crate::render::scene::Step {
                    nonce: 7,
                    steps: 3,
                    duration_ms: 120,
                    wrap: Some(0),
                }),
                cycle: Some(crate::render::scene::Cycle {
                    period_ms: 200,
                    origin: 0,
                    run: 4,
                }),
                tag: None,
                pressed: None,
                drag: false,
                drag_size: None,
                slider: None,
                scroll: None,
                scroll_thumb: None,
            }),
            Message::UpsertSection(Section {
                id: child,
                position: Point::new(24.0, 24.0),
                size: Size::new(248.0, 16.0),
                capture: vec![
                    "ui.event.pointer.down".to_string(),
                    "ui.event.pointer.move".to_string(),
                    "ui.event.key".to_string(),
                ],
                children: Vec::new(),
                caret: Some(crate::render::scene::Caret {
                    position: Point::new(2.0, 3.0),
                    height: 8.0,
                }),
                tag: Some("home".to_string()),
                pressed: Some(crate::render::scene::PressedChrome { card: 8, label: 9 }),
                drag: false,
                drag_size: None,
                slider: None,
                scroll: None,
                scroll_thumb: None,
                playhead: None,
                step: None,
                cycle: None,
            }),
            Message::ReorderChildren {
                parent: 1,
                order: vec![child],
            },
            Message::Draw {
                section: child,
                ops: vec![
                    DrawOp::Text {
                        position: Point::new(4.0, 4.0),
                        style: 8,
                        text: "morphs!".to_string(),
                    },
                    DrawOp::Line {
                        from: Point::new(0.0, 0.0),
                        to: Point::new(10.0, 0.0),
                        style: 9,
                    },
                    DrawOp::Rect {
                        position: Point::new(0.0, 0.0),
                        size: Size::new(10.0, 4.0),
                        style: 7,
                    },
                ],
            },
            Message::DeleteSection(child),
            Message::SetFocus(Some(1)),
            Message::SetFocus(None),
        ];
        (msgs, style_id)
    }

    fn sample_events() -> Vec<Event> {
        vec![
            Event {
                section: 1,
                kind: EventKind::PointerDown(Point::new(3.5, 4.25)),
            },
            Event {
                section: 1,
                kind: EventKind::PointerMove(Point::new(8.0, 4.0)),
            },
            Event {
                section: 1,
                kind: EventKind::PointerUp(Point::new(12.0, 4.0)),
            },
            Event {
                section: 1,
                kind: EventKind::Click {
                    at: Point::new(12.0, 4.0),
                    tag: Some("home".to_string()),
                },
            },
            Event {
                section: 1,
                kind: EventKind::Key {
                    text: "a".to_string(),
                    mods: vec!["ui.event.mod.shift".to_string()],
                },
            },
            Event {
                section: 1,
                kind: EventKind::Text("pasted\ntext".to_string()),
            },
            Event {
                section: 1,
                kind: EventKind::FocusGained,
            },
            Event {
                section: 1,
                kind: EventKind::FocusLost,
            },
            Event {
                section: 2,
                kind: EventKind::Scrolled(Point::new(156.0, 100.0)),
            },
            Event {
                section: 2,
                kind: EventKind::Moved(Point::new(360.0, 20.0)),
            },
        ]
    }

    #[test]
    fn messages_roundtrip() {
        let (msgs, _) = sample_messages();
        let json = messages_json(&msgs);
        let back = messages_from_json(&json).expect("roundtrip parses");
        assert_eq!(back, msgs);
        // ADR-0225 wire compatibility: a section recorded before the step
        // prop replays stepless (serde default).
        let old = r#"{"UpsertSection":{"id":1,"position":{"x":0.0,"y":0.0},"size":{"w":8.0,"h":8.0},"capture":[],"children":[],"caret":null,"tag":null,"pressed":null,"drag":false,"slider":null,"playhead":null}}"#;
        let parsed = messages_from_json(&format!("[{old}]")).expect("old section parses");
        match &parsed[0] {
            Message::UpsertSection(section) => {
                assert_eq!(section.step, None);
                assert_eq!(section.cycle, None, "ADR-0234 default: uncycled");
            }
            other => panic!("expected an upsert, got {other:?}"),
        }
        // ADR-0233 wire compatibility: a step declaration recorded before
        // wrap mode replays as clamp (serde default).
        let old_step = r#"{"UpsertSection":{"id":1,"position":{"x":0.0,"y":0.0},"size":{"w":8.0,"h":8.0},"capture":[],"children":[],"caret":null,"tag":null,"pressed":null,"drag":false,"slider":null,"playhead":null,"step":{"nonce":7,"steps":2,"duration_ms":100}}}"#;
        let parsed_step = messages_from_json(&format!("[{old_step}]")).expect("old step parses");
        match &parsed_step[0] {
            Message::UpsertSection(section) => {
                assert_eq!(
                    section.step,
                    Some(crate::render::scene::Step {
                        nonce: 7,
                        steps: 2,
                        duration_ms: 100,
                        wrap: None,
                    })
                );
                assert_eq!(section.cycle, None);
            }
            other => panic!("expected an upsert, got {other:?}"),
        }
    }

    #[test]
    fn events_roundtrip() {
        let evs = sample_events();
        let json = events_json(&evs);
        let back = events_from_json(&json).expect("roundtrip parses");
        assert_eq!(back, evs);
    }

    #[test]
    fn batch_roundtrip_and_defaults() {
        let (msgs, _) = sample_messages();
        let batch = Batch::new(msgs, vec!["view runtime: ok\n".to_string()]);
        let back = Batch::from_json(&batch.to_json()).expect("roundtrip parses");
        assert_eq!(back, batch);
        // A log-only batch (nothing changed visually) roundtrips: msgs ride
        // the serde(default) empty when absent.
        let empty = Batch::from_json("{\"msgs\":[],\"logs\":[\"tick\"]}").expect("parses");
        assert!(empty.msgs.is_empty() && empty.logs.len() == 1);
        let no_logs = Batch::from_json("{\"msgs\":[]}").expect("parses");
        assert!(no_logs.logs.is_empty(), "logs default to empty");
    }

    #[test]
    fn theme2_bitmap_encoding_round_trips() {
        // ADR-0226: the theme2 wire case is a plain enum variant.
        let bm = crate::render::scene::Bitmap {
            width: 5,
            height: 1,
            encoding: crate::render::scene::BitmapEncoding::Theme2,
            data: vec![0xAA, 0x80],
        };
        let json = serde_json::to_string(&bm).expect("bitmap serializes");
        assert!(json.contains("\"Theme2\""), "wire names the case: {json}");
        let back: crate::render::scene::Bitmap =
            serde_json::from_str(&json).expect("bitmap parses");
        assert_eq!(back, bm);
    }

    #[test]
    fn ordered_paint_child_op_round_trips() {
        // ADR-0310: DrawOp::Child { index } is additive in the pinned wire;
        // old Draw lists (no Child op) keep the legacy implicit order.
        let msg = Message::Draw {
            section: 1,
            ops: vec![
                crate::render::scene::DrawOp::Child { index: 0 },
                DrawOp::Rect {
                    position: Point::new(0.0, 0.0),
                    size: Size::new(4.0, 4.0),
                    style: 7,
                },
            ],
        };
        let json = messages_json(&[msg.clone()]);
        let back = messages_from_json(&json).expect("ordered draw parses");
        assert_eq!(back, vec![msg]);
        let legacy = messages_from_json(
            r#"[{"Draw":{"section":1,"ops":[{"Rect":{"position":{"x":0.0,"y":0.0},"size":{"w":1.0,"h":1.0},"style":2}}]}}]"#,
        )
        .expect("legacy draw parses");
        assert!(matches!(legacy[0], Message::Draw { .. }));
    }

    #[test]
    fn json_rejects_garbage_loudly() {
        assert!(messages_from_json("{\"nope\":true}").is_err());
        assert!(events_from_json("[{\"section\":1,\"kind\":{\"Nope\":[]}}]").is_err());
    }
}
