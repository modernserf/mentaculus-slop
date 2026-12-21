//! The play seam's native half (ADR-0174): the machine's queued plays and the
//! screen's mix, resolved into the batch the host performs.
//!
//! This lives outside [`crate::web`] deliberately — the WASM ABI module is
//! `wasm32`-gated, so anything decided there is untestable on the host. The
//! decisions here are ordinary database reads over a [`Machine`]: what is
//! playable, how a sound becomes a wire request, and when the mix alone
//! warrants a batch. The shell's host call is the thin remainder.

use crate::interp::machine::{AudioSend, Machine};
use crate::value::{Value, ValueData};
use crate::wire::{AudioBatch, AudioPlay, audio_key};

/// The batch boundary's audio decision: a batch is produced when anything is
/// queued, or when the screen's `(volume, muted)` pair moved since the last
/// one.
///
/// The mix ships **alone** because it is a live bus at the host, not a
/// per-play multiplier: a mute must silence what is already sounding, so a
/// command that queues no play still has to reach the window. The pair is
/// deduplicated here so a steady mix costs nothing; a play always carries it,
/// which is what keeps a newly elected audio owner correct after a handoff
/// without a second protocol.
pub(crate) fn take_batch(m: &mut Machine) -> Option<AudioBatch> {
    let sends = std::mem::take(&mut m.audio_sends);
    let stops = std::mem::take(&mut m.audio_stops)
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>();
    let volume = screen_volume(m);
    let muted = screen_muted(m);
    let transport = transport_state(m);
    // The basis ships when it moved (the mix's dedupe sibling, ADR-0183
    // decision 7): a transport command queues no play, so a stop or a seek
    // still has to reach the owner. The outer Option distinguishes "never
    // compared" from "no transport to ship".
    let transport_changed = m.audio_transport_sent.as_ref() != Some(&transport);
    let mix_changed = m.audio_mix_sent != Some((volume, muted));
    if sends.is_empty() && stops.is_empty() && !mix_changed && !transport_changed {
        return None;
    }
    let plays = sends
        .iter()
        .filter_map(|send| play(m, send))
        .collect::<Vec<_>>();
    if plays.is_empty() && stops.is_empty() && !mix_changed && !transport_changed {
        return None;
    }
    m.audio_mix_sent = Some((volume, muted));
    m.audio_transport_sent = Some(transport.clone());
    Some(AudioBatch {
        plays,
        stops,
        transport,
        volume,
        muted,
    })
}

/// The content key of a wire play rides its format, so a rate or channel
/// change re-decodes; the payload is the whole sound (a blip is kilobytes).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Encoding {
    Pcm8u,
    Pcm16le,
}

impl Encoding {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Encoding::Pcm8u => "pcm8u",
            Encoding::Pcm16le => "pcm16le",
        }
    }

    pub(crate) fn bytes_per_sample(self) -> usize {
        match self {
            Encoding::Pcm8u => 1,
            Encoding::Pcm16le => 2,
        }
    }
}

/// One queued play as a wire request, or `None` when the entity does not
/// carry a playable sound (absent attrs, an unknown encoding, a count out of
/// domain, a payload off the invariant, or zero frames). Never a throw:
/// the effect already ran, and the boundary's job is to emit what can be
/// emitted.
fn play(m: &Machine, send: &AudioSend) -> Option<AudioPlay> {
    let snd = send.sound;
    let attr = |name: &str| crate::emit::ident_of(m, name).ok();
    let (frames_id, channels_id, rate_id, enc_id, data_id) = (
        attr("sound.frames")?,
        attr("sound.channels")?,
        attr("sound.sample_rate")?,
        attr("sound.encoding")?,
        attr("sound.data")?,
    );
    let int_at = |id| match &*m.checkout.attr_values(snd, id).into_iter().next()?.0 {
        ValueData::Int(i) => Some(*i),
        _ => None,
    };
    let frames = int_at(frames_id)?;
    let channels = int_at(channels_id)?;
    let rate = int_at(rate_id)?;
    if frames <= 0 || channels < 1 || rate < 1 {
        return None;
    }
    let enc_v = m.checkout.attr_values(snd, enc_id).into_iter().next()?;
    let (enc_head, items) = match &*enc_v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return None,
    };
    if !items.is_empty() {
        return None;
    }
    let (encoding, bps) = if enc_head == attr("sound.encoding.pcm8u")? {
        (Encoding::Pcm8u, Encoding::Pcm8u.bytes_per_sample())
    } else if enc_head == attr("sound.encoding.pcm16le")? {
        (Encoding::Pcm16le, Encoding::Pcm16le.bytes_per_sample())
    } else {
        return None;
    };
    let data = match &*m.checkout.attr_values(snd, data_id).into_iter().next()?.0 {
        ValueData::Bytes(b) => b.clone(),
        _ => return None,
    };
    let expected = frames as usize * channels as usize * bps;
    if data.len() != expected {
        return None;
    }
    let rate = u32::try_from(rate).ok()?;
    let channels = u32::try_from(channels).ok()?;
    Some(AudioPlay {
        key: audio_key(encoding.name(), rate, channels, &data),
        rate,
        channels,
        encoding: encoding.name().to_string(),
        gain: send.gain,
        voice: send.voice.map(|v| v.to_string()),
        at: send.at,
        data: Some(crate::interp::builtins::base64_encode(&data)),
    })
}

/// The screen's stored volume (`ui.screen.volume`, absent = 1.0), clamped
/// to [0, 1]. Resolved at the boundary into the master bus, so it applies to
/// what is already sounding.
pub(crate) fn screen_volume(m: &Machine) -> f64 {
    let Ok(root) = crate::emit::ident_of(m, "ui.screen.root") else {
        return 1.0;
    };
    let Ok(attr) = crate::emit::ident_of(m, "ui.screen.volume") else {
        return 1.0;
    };
    match m.checkout.attr_values(root, attr).into_iter().next() {
        Some(v) => match &*v.0 {
            ValueData::Float(f) => f.clamp(0.0, 1.0),
            ValueData::Int(i) => (*i as f64).clamp(0.0, 1.0),
            _ => 1.0,
        },
        None => 1.0,
    }
}

/// The screen's mute marker (`ui.screen.muted`, present = muted — the
/// `ui.screen.hidden`/`ui.screen.spring` presence convention).
pub(crate) fn screen_muted(m: &Machine) -> bool {
    let Ok(root) = crate::emit::ident_of(m, "ui.screen.root") else {
        return false;
    };
    let Ok(attr) = crate::emit::ident_of(m, "ui.screen.muted") else {
        return false;
    };
    !m.checkout.attr_values(root, attr).is_empty()
}

/// Read one int attr from an entity, or `None` when absent / not an int.
fn int_attr(m: &Machine, entity: uuid::Uuid, name: &str) -> Option<i64> {
    let attr = crate::emit::ident_of(m, name).ok()?;
    match &*m.checkout.attr_values(entity, attr).into_iter().next()?.0 {
        ValueData::Int(i) => Some(*i),
        _ => None,
    }
}

/// Whether a presence-marker attr stands on an entity.
fn present(m: &Machine, entity: uuid::Uuid, name: &str) -> bool {
    let Ok(attr) = crate::emit::ident_of(m, name) else {
        return false;
    };
    !m.checkout.attr_values(entity, attr).is_empty()
}

/// The stored transport, with the song ref the refill needs: the song entity,
/// `None` when the screen stores no song (or the song refuses to read).
fn read_transport(m: &Machine) -> Option<(uuid::Uuid, crate::wire::AudioTransport)> {
    let root = crate::emit::ident_of(m, "ui.screen.root").ok()?;
    let song_attr = crate::emit::ident_of(m, "ui.screen.song").ok()?;
    let song = match &*m
        .checkout
        .attr_values(root, song_attr)
        .into_iter()
        .next()?
        .0
    {
        ValueData::Box { id, items } if items.is_empty() => *id,
        _ => return None,
    };
    let rate = int_attr(m, song, "song.rate")?;
    let frames = int_attr(m, song, "song.frames")?;
    if rate < 1 || frames < 1 {
        return None;
    }
    let start = int_attr(m, root, "ui.screen.song_start").unwrap_or(0);
    Some((
        song,
        crate::wire::AudioTransport {
            playing: present(m, root, "ui.screen.song_playing"),
            rate,
            frames,
            start,
            looping: present(m, root, "ui.screen.song_loop"),
            run: int_attr(m, root, "ui.screen.song_run").unwrap_or(0),
        },
    ))
}

/// The transport basis as the wire carries it (ADR-0183 decision 7).
pub(crate) fn transport_state(m: &Machine) -> Option<crate::wire::AudioTransport> {
    read_transport(m).map(|(_, t)| t)
}

/// The owner-election state (ADR-0183): the basis and the mix with no plays —
/// what a newly elected owner needs to start refilling without waiting for a
/// command to move something.
#[allow(dead_code)] // consumed by the wasm shell only (host tests never call it)
pub(crate) fn state_batch(m: &Machine) -> AudioBatch {
    AudioBatch {
        plays: Vec::new(),
        stops: Vec::new(),
        transport: transport_state(m),
        volume: screen_volume(m),
        muted: screen_muted(m),
    }
}

/// The refill clamp (ADR-0183 decisions 8–9, sharpened by ADR-0184): a window
/// is at most one song length (which bounds the plan's repetition walk to two
/// blocks) and never more than `MAX_WINDOW_SECONDS` at the song's rate.
const MAX_WINDOW_SECONDS: i64 = 2;

/// The audio owner's refill request (ADR-0183 decision 6): plan the raw
/// window `[from, to)` for the stored transport, mint a voice per play, and
/// enqueue the scheduled sends. The caller drains the ordinary audio batch,
/// so the answer is one targeted `{type:'audio'}` message and there is exactly
/// one path from machine to window. Returns the status JSON the worker logs.
pub(crate) fn refill(m: &mut Machine, from: i64, to: i64, epoch: i64) -> String {
    let status = |s: &str| format!("{{\"status\":\"{s}\"}}");
    let Some((song, t)) = read_transport(m) else {
        return status("idle");
    };
    if !t.playing {
        return status("idle");
    }
    let from = from.max(0);
    if to <= from {
        return status("empty");
    }
    let cap = t.frames.min(MAX_WINDOW_SECONDS.saturating_mul(t.rate));
    let mut to = to;
    if to - from > cap {
        to = from + cap;
    }
    if !t.looping {
        let end = t.start.saturating_add(t.frames);
        if from >= end {
            return status("end");
        }
        to = to.min(end);
    }
    if to <= from {
        return status("empty");
    }
    // The scheduler is DB-resident language code, reached by the ordinary
    // dispatch path (the view invocation's mechanism) — never a view handler,
    // so music survives navigation (ADR-0183 decision 3).
    let Ok(plan_entity) = crate::emit::ident_of(m, "song.plan") else {
        return status("idle");
    };
    let Some(clause) = m
        .checkout
        .attr_values(plan_entity, crate::idents::PREDICATE)
        .into_iter()
        .next()
    else {
        return status("idle");
    };
    let args = vec![
        Value::box_(song, Vec::new()),
        Value::int(from),
        Value::int(to),
        Value::int(epoch),
    ];
    let plays = match crate::runtime::apply_first(m, &clause, args, "plays") {
        Ok(crate::runtime::Applied::Tree(v)) => v,
        Ok(crate::runtime::Applied::Exhausted) => return status("empty"),
        Ok(crate::runtime::Applied::Threw(thrown)) => {
            let why = crate::runtime::throw_string(m, &thrown);
            return format!("{{\"status\":\"error\",\"detail\":{}}}", json_string(&why));
        }
        Err(e) => return format!("{{\"status\":\"error\",\"detail\":{}}}", json_string(&e)),
    };
    let Ok((head, items)) = plays.resolve_box() else {
        return status("empty");
    };
    let Ok(play_head) = crate::emit::ident_of(m, "song.plan.play") else {
        return status("empty");
    };
    if head != crate::idents::LIST {
        return status("empty");
    }
    let transport_gain = screen_song_gain(m);
    let mut count = 0usize;
    for item in items.iter() {
        let Ok((h, parts)) = item.resolve_box() else {
            continue;
        };
        if h != play_head || parts.len() != 3 {
            continue;
        }
        let Ok((sound, rest)) = parts[0].resolve_box() else {
            continue;
        };
        if !rest.is_empty() {
            continue;
        }
        let ValueData::Int(at) = &*parts[1].0 else {
            continue;
        };
        let gain = match &*parts[2].0 {
            ValueData::Int(i) => *i as f64,
            ValueData::Float(f) => *f,
            _ => continue,
        };
        let voice = m.mint_voice();
        m.audio_sends.push(AudioSend {
            sound,
            gain: gain * transport_gain,
            voice: Some(voice),
            at: Some(*at),
        });
        count += 1;
    }
    format!("{{\"status\":\"ok\",\"plays\":{count}}}")
}

/// The transport's stored gain (`ui.screen.song_gain`, absent = 1.0), clamped
/// to the `sound.play` gain domain. Applied to each planned event's gain where
/// the refill builds the scheduled play, so the plan stays a pure song
/// function (ADR-0183 decision 8).
fn screen_song_gain(m: &Machine) -> f64 {
    let Ok(root) = crate::emit::ident_of(m, "ui.screen.root") else {
        return 1.0;
    };
    let Ok(attr) = crate::emit::ident_of(m, "ui.screen.song_gain") else {
        return 1.0;
    };
    match m.checkout.attr_values(root, attr).into_iter().next() {
        Some(v) => match &*v.0 {
            ValueData::Float(f) if f.is_finite() && *f >= 0.0 => *f,
            ValueData::Int(i) if *i >= 0 => *i as f64,
            _ => 1.0,
        },
        None => 1.0,
    }
}

/// A minimal JSON string encoder for the refill status (the `detail` slot) —
/// the throw text can carry quotes and newlines, so it cannot be interpolated
/// raw.
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Op;
    use crate::value::Value;

    /// ADR-0174 decisions 7-8, amended: the screen's mix is a live bus at
    /// the host, so a volume/mute command that queues no play still has to
    /// reach it — once, and only when it moved.
    #[test]
    fn the_mix_ships_alone_when_it_changes() {
        let mut m = crate::glossary::fixture_machine();

        // The first batch names the mix once (any attached window learns it),
        // and a steady pair re-ships nothing.
        let first = take_batch(&mut m).expect("the mix is named once");
        assert!(first.plays.is_empty());
        assert!((first.volume - 1.0).abs() < f64::EPSILON);
        assert!(!first.muted);
        assert!(take_batch(&mut m).is_none());

        let root = crate::emit::ident_of(&m, "ui.screen.root").expect("fixture screen root");
        let volume = crate::emit::ident_of(&m, "ui.screen.volume").expect("screen volume attr");
        m.transact(
            vec![(Op::Assert, root, volume, Value::float(0.25))],
            // The boundary's own write (ADR-0049 decision 5): the subject is
            // the command stamp; this claim is about the mix, not about it.
            Value::box_(root, Vec::new()),
        )
        .expect("volume write commits");

        let batch = take_batch(&mut m).expect("the changed mix ships");
        assert!(batch.plays.is_empty(), "a mix-only batch carries no play");
        assert!((batch.volume - 0.25).abs() < f64::EPSILON);
        assert!(!batch.muted);
        assert!(
            take_batch(&mut m).is_none(),
            "the mix is deduplicated: a steady pair never re-ships"
        );

        let muted = crate::emit::ident_of(&m, "ui.screen.muted").expect("screen muted attr");
        m.transact(
            vec![(Op::Assert, root, muted, Value::box_(root, Vec::new()))],
            Value::box_(root, Vec::new()),
        )
        .expect("mute write commits");
        let batch = take_batch(&mut m).expect("muting ships");
        assert!(batch.muted, "the mute marker rides the batch");
    }

    /// ADR-0183: the refill is the seam's pull. It plans the stored
    /// transport's raw window through the DB-resident `song.plan`, mints a
    /// tracked voice per play with its absolute frame, and the batch carries
    /// the transport basis. A non-looping transport's window clamps at the
    /// phrase's end (the boundary's rule, never the plan's); a looping one
    /// crosses the wrap, and the wrapped cue keeps its raw absolute time. A
    /// stopped transport ships the basis alone so the owner cancels.
    #[test]
    fn a_refill_plans_the_window_and_mints_tracked_plays() {
        use crate::db::Op;
        let mut m = crate::glossary::fixture_machine();
        let root = crate::emit::ident_of(&m, "ui.screen.root").expect("screen root");
        let snd_a = crate::ids::now_v7();
        let snd_b = crate::ids::now_v7();
        let song = crate::ids::now_v7();
        let event = |m: &Machine, snd, at: i64, gain: f64| {
            let head = crate::emit::ident_of(m, "song.event").expect("song.event");
            Value::box_(
                head,
                vec![
                    Value::box_(snd, Vec::new()),
                    Value::int(at),
                    Value::float(gain),
                ],
            )
        };
        let sound = |m: &Machine, snd, frames: i64| {
            let pcm8u = crate::emit::ident_of(m, "sound.encoding.pcm8u").expect("pcm8u");
            vec![
                // the sound is a sound()-typed value (song.events' items):
                // stamp its family membership (ADR-0295)
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "db.schema").unwrap(),
                    Value::box_(crate::emit::ident_of(m, "sound").unwrap(), Vec::new()),
                ),
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "sound.frames").unwrap(),
                    Value::int(frames),
                ),
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "sound.channels").unwrap(),
                    Value::int(1),
                ),
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "sound.sample_rate").unwrap(),
                    Value::int(8000),
                ),
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "sound.encoding").unwrap(),
                    Value::box_(pcm8u, Vec::new()),
                ),
                (
                    Op::Assert,
                    snd,
                    crate::emit::ident_of(m, "sound.data").unwrap(),
                    Value::bytes(vec![0x80; frames as usize]),
                ),
            ]
        };
        let mut triples = sound(&m, snd_a, 8);
        triples.extend(sound(&m, snd_b, 4));
        triples.extend(vec![
            (
                Op::Assert,
                song,
                crate::emit::ident_of(&m, "db.schema").unwrap(),
                Value::box_(crate::emit::ident_of(&m, "song").unwrap(), Vec::new()),
            ),
            (
                Op::Assert,
                song,
                crate::emit::ident_of(&m, "song.rate").unwrap(),
                Value::int(1000),
            ),
            (
                Op::Assert,
                song,
                crate::emit::ident_of(&m, "song.frames").unwrap(),
                Value::int(100),
            ),
            (
                Op::Assert,
                song,
                crate::emit::ident_of(&m, "song.events").unwrap(),
                Value::list(vec![event(&m, snd_a, 10, 1.0), event(&m, snd_b, 50, 0.5)]),
            ),
            (
                Op::Assert,
                root,
                crate::emit::ident_of(&m, "ui.screen.song").unwrap(),
                Value::box_(song, Vec::new()),
            ),
            (
                Op::Assert,
                root,
                crate::emit::ident_of(&m, "ui.screen.song_playing").unwrap(),
                Value::box_(root, Vec::new()),
            ),
        ]);
        m.transact(triples, Value::box_(root, Vec::new()))
            .expect("transport fixture commits");

        // a window inside the song, non-looping: two tracked plays
        let status = refill(&mut m, 0, 60, 0);
        assert!(status.contains("ok"), "status: {status}");
        assert_eq!(m.audio_sends.len(), 2);
        let batch = take_batch(&mut m).expect("the refill ships");
        assert_eq!(batch.plays.len(), 2);
        assert!(
            batch
                .plays
                .iter()
                .all(|p| p.voice.is_some() && p.at.is_some())
        );
        let basis = batch
            .transport
            .expect("the transport basis rides the batch");
        assert!(basis.playing);
        assert_eq!((basis.rate, basis.frames, basis.start), (1000, 100, 0));
        assert!(!basis.looping);

        // the non-looping window clamps at the phrase's end
        assert!(refill(&mut m, 100, 200, 0).contains("end"));
        assert!(m.audio_sends.is_empty());

        // looping: a window crossing the wrap keeps the wrapped cue's raw time
        let loop_attr = crate::emit::ident_of(&m, "ui.screen.song_loop").unwrap();
        m.transact(
            vec![(Op::Assert, root, loop_attr, Value::box_(root, Vec::new()))],
            Value::box_(root, Vec::new()),
        )
        .expect("loop write commits");
        let _ = take_batch(&mut m); // the basis change
        let status = refill(&mut m, 50, 120, 0);
        assert!(status.contains("ok"), "status: {status}");
        let batch = take_batch(&mut m).expect("the wrapped window ships");
        let ats: Vec<i64> = batch.plays.iter().filter_map(|p| p.at).collect();
        assert_eq!(
            ats,
            vec![50, 110],
            "the wrap needs no report: at is absolute"
        );
        assert!(batch.transport.is_some_and(|t| t.looping));

        // stopping ships the basis alone (the mix/basis-only batch)
        let playing = crate::emit::ident_of(&m, "ui.screen.song_playing").unwrap();
        m.transact(
            vec![(Op::Retract, root, playing, Value::box_(root, Vec::new()))],
            Value::box_(root, Vec::new()),
        )
        .expect("stop write commits");
        let batch = take_batch(&mut m).expect("the stop ships");
        assert!(batch.plays.is_empty());
        assert!(batch.transport.is_some_and(|t| !t.playing));
        assert!(refill(&mut m, 0, 60, 0).contains("idle"));
    }
}
