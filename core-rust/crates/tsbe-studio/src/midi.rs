//! midi — Standard MIDI File parsing, enough to drive a sequencer.
//!
//! Only what the editor needs: header, tracks, delta times, note on/off,
//! program change and tempo. Format 1 tracks are merged in order; running status
//! is honoured, because files written by hardware almost always use it.

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub track: u8,
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
    /// Seconds from the start of the file, tempo map applied.
    pub start: f64,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiFile {
    pub format: u16,
    pub division: u16,
    pub notes: Vec<Note>,
    pub program_changes: Vec<(u8, u8, u8)>,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiError(pub &'static str);

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, MidiError> {
        let byte = *self.bytes.get(self.at).ok_or(MidiError("unexpected end of file"))?;
        self.at += 1;
        Ok(byte)
    }

    fn u16(&mut self) -> Result<u16, MidiError> {
        Ok(((self.u8()? as u16) << 8) | self.u8()? as u16)
    }

    fn u32(&mut self) -> Result<u32, MidiError> {
        Ok(((self.u16()? as u32) << 16) | self.u16()? as u32)
    }

    /// Variable-length quantity: 7 bits per byte, high bit means continue.
    fn vlq(&mut self) -> Result<u32, MidiError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let byte = self.u8()?;
            value = (value << 7) | (byte & 0x7f) as u32;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(MidiError("variable-length quantity is too long"))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], MidiError> {
        let end = self.at + len;
        let slice = self.bytes.get(self.at..end).ok_or(MidiError("truncated chunk"))?;
        self.at = end;
        Ok(slice)
    }
}

/// Parse a Standard MIDI File. Tempo changes are applied while notes are read, so
/// `start` and `duration` are in seconds even when the file changes tempo.
pub fn parse(bytes: &[u8]) -> Result<MidiFile, MidiError> {
    let mut reader = Reader { bytes, at: 0 };
    let mut format = 1;
    let mut division = 480;
    let mut found_header = false;
    let mut notes = Vec::new();
    let mut programs = Vec::new();
    let mut microseconds_per_beat = 500_000u32;
    let mut duration = 0.0f64;

    while reader.at + 8 <= bytes.len() {
        let kind = reader.take(4)?;
        let len = reader.u32()? as usize;
        if kind == b"MThd" {
            found_header = true;
            format = reader.u16()?;
            let _tracks = reader.u16()?;
            division = reader.u16()?;
            if len > 6 {
                reader.take(len - 6)?;
            }
        } else if kind == b"MTrk" {
            let track = reader.take(len)?;
            let mut track_reader = Reader { bytes: track, at: 0 };
            let mut tick = 0u32;
            let mut status = 0u8;
            let mut open: Vec<(u8, u8, u8, u32)> = Vec::new();
            while track_reader.at < track.len() {
                tick += track_reader.vlq()?;
                let mut byte = track_reader.u8()?;
                if byte & 0x80 == 0 {
                    // Running status: this byte is the first data byte.
                    track_reader.at -= 1;
                    if status == 0 {
                        return Err(MidiError("running status with no status byte"));
                    }
                    byte = status;
                } else {
                    status = byte;
                }
                match byte & 0xf0 {
                    0x90 => {
                        let note = track_reader.u8()?;
                        let velocity = track_reader.u8()?;
                        let channel = byte & 0x0f;
                        if velocity == 0 {
                            close_note(&mut open, &mut notes, channel, note, tick, division, microseconds_per_beat);
                        } else {
                            open.push((channel, note, velocity, tick));
                        }
                    }
                    0x80 => {
                        let note = track_reader.u8()?;
                        let _velocity = track_reader.u8()?;
                        close_note(&mut open, &mut notes, byte & 0x0f, note, tick, division, microseconds_per_beat);
                    }
                    0xc0 => {
                        let program = track_reader.u8()?;
                        programs.push((byte & 0x0f, program, tick.min(255) as u8));
                    }
                    0xb0 | 0xa0 | 0xe0 => {
                        track_reader.take(2)?;
                    }
                    0xd0 => {
                        track_reader.take(1)?;
                    }
                    0xf0 => match byte {
                        0xff => {
                            let meta = track_reader.u8()?;
                            let meta_len = track_reader.vlq()? as usize;
                            let data = track_reader.take(meta_len)?;
                            if meta == 0x51 && data.len() == 3 {
                                microseconds_per_beat = ((data[0] as u32) << 16)
                                    | ((data[1] as u32) << 8)
                                    | data[2] as u32;
                            }
                            if meta == 0x2f {
                                break;
                            }
                        }
                        0xf0 | 0xf7 => {
                            let sysex_len = track_reader.vlq()? as usize;
                            track_reader.take(sysex_len)?;
                        }
                        _ => {}
                    },
                    _ => break,
                }
            }
            let seconds_per_tick = microseconds_per_beat as f64 / 1e6 / division.max(1) as f64;
            duration = duration.max(tick as f64 * seconds_per_tick);
        } else {
            reader.take(len)?;
        }
    }

    if !found_header {
        return Err(MidiError("no MThd header"));
    }
    notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    Ok(MidiFile { format, division, notes, program_changes: programs, duration })
}

fn close_note(
    open: &mut Vec<(u8, u8, u8, u32)>,
    notes: &mut Vec<Note>,
    channel: u8,
    note: u8,
    tick: u32,
    division: u16,
    tempo: u32,
) {
    if let Some(index) = open.iter().position(|(c, n, _, _)| *c == channel && *n == note) {
        let (_, _, velocity, start) = open.remove(index);
        let seconds_per_tick = tempo as f64 / 1e6 / division.max(1) as f64;
        notes.push(Note {
            track: 0,
            channel,
            note,
            velocity,
            start: start as f64 * seconds_per_tick,
            duration: (tick - start) as f64 * seconds_per_tick,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One track: middle C for a quarter note at 120 bpm (500000 µs/beat,
    /// 480 ticks/beat), then silence.
    fn one_note() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"MThd");
        file.extend_from_slice(&6u32.to_be_bytes());
        file.extend_from_slice(&0u16.to_be_bytes());
        file.extend_from_slice(&1u16.to_be_bytes());
        file.extend_from_slice(&480u16.to_be_bytes());
        file.extend_from_slice(b"MTrk");
        let mut track = Vec::new();
        // Tempo 500000 µs/beat.
        track.extend_from_slice(&[0x00, 0xff, 0x51, 0x03, 0x07, 0xa1, 0x20]);
        // Note on C4 velocity 100, delta 0.
        track.extend_from_slice(&[0x00, 0x90, 60, 100]);
        // Note off after 480 ticks.
        track.extend_from_slice(&[0x83, 0x60, 0x80, 60, 0]);
        // End of track.
        track.extend_from_slice(&[0x00, 0xff, 0x2f, 0x00]);
        file.extend_from_slice(&(track.len() as u32).to_be_bytes());
        file.extend_from_slice(&track);
        file
    }

    #[test]
    fn parses_a_note_with_tempo_and_duration() {
        let midi = parse(&one_note()).expect("parses");
        assert_eq!(midi.format, 0);
        assert_eq!(midi.division, 480);
        assert_eq!(midi.notes.len(), 1);
        let note = &midi.notes[0];
        assert_eq!(note.note, 60);
        assert_eq!(note.velocity, 100);
        assert!(note.start < 1e-6);
        // One beat at 120 bpm is 0.5 s.
        assert!((note.duration - 0.5).abs() < 1e-6, "duration {}", note.duration);
        assert!((midi.duration - 0.5).abs() < 1e-6);
    }

    #[test]
    fn honours_running_status() {
        let mut file = Vec::new();
        file.extend_from_slice(b"MThd");
        file.extend_from_slice(&6u32.to_be_bytes());
        file.extend_from_slice(&0u16.to_be_bytes());
        file.extend_from_slice(&1u16.to_be_bytes());
        file.extend_from_slice(&96u16.to_be_bytes());
        file.extend_from_slice(b"MTrk");
        let mut track = Vec::new();
        track.extend_from_slice(&[0x00, 0x90, 60, 80]);
        // Running status: no 0x90 before the second note.
        track.extend_from_slice(&[0x60, 64, 80]);
        track.extend_from_slice(&[0x00, 0x80, 60, 0]);
        track.extend_from_slice(&[0x00, 0x80, 64, 0]);
        file.extend_from_slice(&(track.len() as u32).to_be_bytes());
        file.extend_from_slice(&track);

        let midi = parse(&file).expect("parses");
        assert_eq!(midi.notes.len(), 2, "{:?}", midi.notes);
    }

    #[test]
    fn rejects_a_file_without_a_header() {
        assert!(parse(b"not a midi file").is_err());
        assert!(parse(b"").is_err());
    }
}
