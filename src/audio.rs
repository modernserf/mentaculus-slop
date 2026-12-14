//! The play seam's native half (ADR-0174): the machine's queued plays and the
//! screen's mix, resolved into the batch the host performs.
//!
//! This lives outside [`crate::web`] deliberately — the WASM ABI module is
//! `wasm32`-gated, so anything decided there is untestable on the host. The
//! decisions here are ordinary database reads over a [`Machine`]: what is
//! playable, how a sound becomes a wire request, and when the mix alone
//! warrants a batch. The shell's host call is the thin remainder.

use crate::interp::machine::Machine;
use crate::value::ValueData;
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
    let volume = screen_volume(m);
    let muted = screen_muted(m);
    let mix_changed = m.audio_mix_sent != Some((volume, muted));
    if sends.is_empty() && !mix_changed {
        return None;
    }
    let plays = sends
        .iter()
        .filter_map(|send| play(m, send.sound, send.gain))
        .collect::<Vec<_>>();
    if plays.is_empty() && !mix_changed {
        return None;
    }
    m.audio_mix_sent = Some((volume, muted));
    Some(AudioBatch {
        plays,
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
fn play(m: &Machine, snd: uuid::Uuid, gain: f64) -> Option<AudioPlay> {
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
        gain,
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
}
