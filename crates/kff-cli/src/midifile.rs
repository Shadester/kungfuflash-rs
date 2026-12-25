//! MIDI files for `kff midi`: their messages with the time of each, and which
//! channels matter most.

use crate::synth::DRUMS;
use kff_core::{Error, Result};
use midly::{Format, MetaMessage, Smf, Timing, TrackEventKind};
use std::time::Duration;

pub struct Song {
    /// In order of time.
    pub events: Vec<(Duration, [u8; 3])>,
    pub length: Duration,
    /// For each channel: 0 drums, 1 other parts, 2 the melody, 3 the bass.
    pub importance: [u8; 16],
    /// The channel of the bass, or the only one.
    pub bass: usize,
}

impl Song {
    pub fn parse(file: &[u8]) -> Result<Song> {
        let bad = |e: String| Error::Format(format!("cannot play this MIDI file: {e}"));
        let smf = Smf::parse(file).map_err(|e| bad(e.to_string()))?;
        if smf.header.format == Format::Sequential {
            return Err(bad("it holds separate songs (format 2)".into()));
        }

        // All tracks in one, by ticks. The sort keeps the order in a track.
        let mut merged = Vec::new();
        for track in &smf.tracks {
            let mut at = 0u64;
            for event in track {
                at += u64::from(event.delta.as_int());
                merged.push((at, event.kind));
            }
        }
        merged.sort_by_key(|e| e.0);

        let per_tick = |tempo: u32| match smf.header.timing {
            Timing::Metrical(beat) => f64::from(tempo) / 1e6 / f64::from(beat.as_int().max(1)),
            Timing::Timecode(fps, parts) => 1.0 / f64::from(fps.as_f32()) / f64::from(parts.max(1)),
        };
        let mut tick = per_tick(500_000);
        let (mut last, mut seconds) = (0, 0.0);
        let mut events = Vec::new();
        for (at, kind) in merged {
            seconds += (at - last) as f64 * tick;
            last = at;
            match kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) => tick = per_tick(t.as_int()),
                TrackEventKind::Midi { channel, message } => {
                    let mut bytes = Vec::new();
                    let live = midly::live::LiveEvent::Midi { channel, message };
                    live.write_std(&mut bytes).map_err(|e| bad(e.to_string()))?;
                    bytes.resize(3, 0);
                    let time = Duration::try_from_secs_f64(seconds)
                        .map_err(|_| bad("it is too long".into()))?;
                    events.push((time, [bytes[0], bytes[1], bytes[2]]));
                }
                _ => {}
            }
        }

        let mut notes = [(0u32, 0u32); 16];
        for (_, [status, note, velocity]) in &events {
            if status & 0xf0 == 0x90 && *velocity > 0 {
                let (count, sum) = &mut notes[usize::from(status & 15)];
                *count += 1;
                *sum += u32::from(*note);
            }
        }
        // Channels with notes, from low to high.
        let mut channels: Vec<usize> = (0..16).filter(|&c| c != DRUMS && notes[c].0 > 0).collect();
        channels.sort_by_key(|&c| notes[c].1 * 100 / notes[c].0);
        if channels.is_empty() && notes[DRUMS].0 == 0 {
            return Err(bad("it has no notes".into()));
        }
        let mut importance = [1; 16];
        importance[DRUMS] = 0;
        if let [bass, .., melody] = channels[..] {
            importance[melody] = 2;
            importance[bass] = 3;
        }
        Ok(Song {
            length: events.last().map_or(Duration::ZERO, |e| e.0),
            events,
            importance,
            bass: channels.first().copied().unwrap_or(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(format: u8, tracks: &[&[u8]]) -> Vec<u8> {
        let mut f = b"MThd\0\0\0\x06\0".to_vec();
        f.extend([format, 0, tracks.len() as u8, 0, 100]); // 100 ticks a beat
        for track in tracks {
            f.extend(b"MTrk");
            f.extend((track.len() as u32 + 4).to_be_bytes());
            f.extend_from_slice(track);
            f.extend([0, 0xff, 0x2f, 0]);
        }
        f
    }

    #[test]
    fn times_follow_the_tempo() {
        // One beat at 120, then one at 60 beats per minute, set by track 1.
        let tempo = [100, 0xff, 0x51, 3, 0x0f, 0x42, 0x40];
        let low = [0, 0x91, 40, 90, 0x81, 0x48, 40, 0]; // off after 200 ticks
        let high = [100, 0x90, 80, 90, 0, 0xc0, 5];
        let song = Song::parse(&file(1, &[&tempo, &low, &high])).unwrap();
        let ms: Vec<_> = song.events.iter().map(|e| e.0.as_millis()).collect();
        assert_eq!(ms, [0, 500, 500, 1500]);
        assert_eq!(song.events[2].1, [0xc0, 5, 0]);
        assert_eq!(song.events[3].1, [0x91, 40, 0]);
        assert_eq!(song.importance[..2], [2, 3]);
        assert_eq!((song.importance[DRUMS], song.bass), (0, 1));
    }

    #[test]
    fn broken_files_are_errors() {
        let good = file(0, &[&[0, 0x90, 60, 90]]);
        assert!(Song::parse(&good).is_ok());
        assert!(Song::parse(&file(2, &[&[0, 0x90, 60, 90]])).is_err());
        assert!(Song::parse(&file(0, &[&[]])).is_err()); // no notes
        assert!(Song::parse(b"").is_err());
        for n in 0..good.len() {
            let _ = Song::parse(&good[..n]); // must not panic
        }
    }
}
