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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene::{
        Color, DrawOp, EventKind, Id, LineStyle, Message, Pattern, Point, RectStyle, Rgba, Section,
        Size, Style, TextStyle, Theme,
    };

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
                tag: None,
                pressed: None,
                drag: false,
                slider: None,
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
                slider: None,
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
    fn json_rejects_garbage_loudly() {
        assert!(messages_from_json("{\"nope\":true}").is_err());
        assert!(events_from_json("[{\"section\":1,\"kind\":{\"Nope\":[]}}]").is_err());
    }
}
