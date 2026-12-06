//! The durable log (ADR-0050): an append-and-replay frame file, the first
//! binding of the storage seam ("the log is the storage").
//!
//! File layout: the 8-byte magic `MNTLOG\x01\0`, then a sequence of
//! frames. One frame is one committed transaction — the tx id plus the
//! stamped TEAV-ordered datom batch exactly as `Db::transact` appended it
//! (the `db.tx.command` datom included; boot transactions carry none). A
//! frame's on-disk shape is `[u32 seq][u32 len][u32 crc][payload]`: `seq`
//! is the frame's 0-based position (its integrity role: after a damaged
//! frame, finding a *later* valid frame proves mid-file corruption — the
//! loud case — while finding none proves a torn tail), `len` is the
//! payload size, and `crc` is CRC-32 (IEEE) over `seq || len || payload`.
//! The payload is the frame codec: tx id (16 bytes), datom count, then per
//! datom the op byte and the fields, values in the value encoding
//! ([`crate::value::encode_value`]).
//!
//! Crash posture (ADR-0050 decision 7): a trailing frame that fails its
//! length/checksum is a torn write — the log ends at the last complete
//! frame, and open truncates the torn bytes away. Damage with a valid
//! frame after it — or a checksum-valid payload that will not decode, or a
//! sequence break — is corruption *within* the log and fails the load
//! loudly; nothing auto-repairs. Writes are eager: each append is
//! `write_all` + `sync_all` (the prototype fsyncs every commit; the
//! posture is configurable later per ADR-0050 decision 3). Backups are
//! file copies. Compaction/segment rewrite stays 5.4's — the seq + length
//! framing does not preclude it.

use crate::db::{Datom, Op};
use crate::value::{CodecError, decode_value, encode_value};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The file header: magic + format version.
const MAGIC: [u8; 8] = *b"MNTLOG\x01\x00";
/// Frame header size: seq + len + crc.
const HEADER: usize = 12;
/// Smallest plausible payload: tx id (16) + a count byte (1) — an empty
/// batch is legal, so the floor is just "a payload that could decode".
/// The resync scan's sanity floor.
const MIN_PAYLOAD: u32 = 16 + 1;

/// One committed transaction as stored: the logged tx id plus its stamped
/// batch (TEAV-sorted, command datom included when the transaction carried
/// one — replay passes the batch through `Db::replay_transact` verbatim).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub tx: uuid::Uuid,
    pub datoms: Vec<Datom>,
}

#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    /// The file exists but does not start with the magic — not a Mentaculus
    /// log (or a format this build cannot read).
    BadMagic {
        path: PathBuf,
    },
    /// Damage with the log still live after it (a valid later frame, a
    /// sequence break, or an undecodable checksum-valid payload): ADR-0050
    /// decision 7's loud case. Never auto-repaired.
    Corrupt {
        offset: u64,
        detail: String,
    },
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "log io error: {e}"),
            Self::BadMagic { path } => {
                write!(f, "{} is not a Mentaculus log (bad magic)", path.display())
            }
            Self::Corrupt { offset, detail } => {
                write!(f, "log corrupt at byte {offset}: {detail}")
            }
        }
    }
}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<CodecError> for StorageError {
    fn from(e: CodecError) -> Self {
        // A checksum-valid payload that will not decode is corruption, not
        // truncation (decision 7's "unparseable value")
        Self::Corrupt {
            offset: 0,
            detail: format!("undecodable frame payload: {e}"),
        }
    }
}

/// CRC-32 (IEEE 802.3, poly 0xEDB88320 reflected), the classic zlib
/// checksum — hand-rolled to keep the dependency set at `im` + `uuid`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Encode a frame's payload (tx id, count, datoms).
fn encode_payload(frame: &Frame, out: &mut Vec<u8>) {
    out.extend_from_slice(frame.tx.as_bytes());
    put_u32(out, frame.datoms.len() as u32);
    for d in &frame.datoms {
        out.push(match d.op {
            Op::Assert => 0,
            Op::Retract => 1,
        });
        out.extend_from_slice(d.entity.as_bytes());
        out.extend_from_slice(d.attribute.as_bytes());
        encode_value(&d.value, out);
    }
}

/// The inverse — one frame from a checksum-verified payload.
fn decode_payload(payload: &[u8]) -> Result<Frame, CodecError> {
    let bytes: [u8; 16] = *payload.first_chunk::<16>().ok_or(CodecError::Truncated)?;
    let tx = uuid::Uuid::from_bytes(bytes);
    let (count, n) = take_u32(&payload[16..])?;
    let mut pos = 16 + n;
    let mut datoms = Vec::new();
    for _ in 0..count {
        let (&op, _rest) = payload[pos..].split_first().ok_or(CodecError::Truncated)?;
        pos += 1;
        let op = match op {
            0 => Op::Assert,
            1 => Op::Retract,
            other => return Err(CodecError::BadTag(other)),
        };
        let e: [u8; 16] = *payload
            .get(pos..pos + 16)
            .ok_or(CodecError::Truncated)?
            .first_chunk::<16>()
            .ok_or(CodecError::Truncated)?;
        pos += 16;
        let a: [u8; 16] = *payload
            .get(pos..pos + 16)
            .ok_or(CodecError::Truncated)?
            .first_chunk::<16>()
            .ok_or(CodecError::Truncated)?;
        pos += 16;
        let (value, used) = decode_value(&payload[pos..])?;
        pos += used;
        datoms.push(Datom {
            entity: uuid::Uuid::from_bytes(e),
            attribute: uuid::Uuid::from_bytes(a),
            op,
            value,
            tx,
        });
    }
    Ok(Frame { tx, datoms })
}

fn put_u32(out: &mut Vec<u8>, x: u32) {
    out.extend_from_slice(&x.to_le_bytes());
}

fn take_u32(buf: &[u8]) -> Result<(u32, usize), CodecError> {
    let bytes: [u8; 4] = *buf.first_chunk::<4>().ok_or(CodecError::Truncated)?;
    Ok((u32::from_le_bytes(bytes), 4))
}

/// Serialize a whole frame (header + payload) — also the unit the tests
/// corrupt.
pub fn encode_frame(seq: u32, frame: &Frame) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_payload(frame, &mut payload);
    let mut out = Vec::with_capacity(HEADER + payload.len());
    put_u32(&mut out, seq);
    put_u32(&mut out, payload.len() as u32);
    let mut crc_input = Vec::with_capacity(8 + payload.len());
    crc_input.extend_from_slice(&seq.to_le_bytes());
    crc_input.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    crc_input.extend_from_slice(&payload);
    put_u32(&mut out, crc32(&crc_input));
    out.extend_from_slice(&payload);
    out
}

/// The parse result over stored log bytes ([`parse_log`]).
pub struct LogParse {
    /// Every complete, checksum-valid frame, in log order.
    pub frames: Vec<Frame>,
    /// The next frame's sequence number (the frames read count).
    pub next_seq: u32,
    /// The valid prefix length: everything after it is torn tail. The crash
    /// posture (ADR-0050 decision 6) is the caller's to apply — the file
    /// binding truncates in place; a substrate binding (ADR-0051 decision
    /// 2) rewrites the stored bytes to this length.
    pub valid_len: usize,
}

/// A log-bytes parse failure: bad magic, or corruption with a live frame
/// after it — the loud case (ADR-0050's crash posture: mid-log corruption
/// fails the load, torn tails truncate).
#[derive(Debug)]
pub enum ParseError {
    BadMagic,
    Corrupt { offset: u64, detail: String },
}

/// Parse stored log bytes (from the magic on): every frame plus the crash
/// posture's verdict. Pure — no I/O — so the file binding and the browser
/// substrate binding parse identically (byte-mirrored by construction, the
/// opfs-smoke gate's discipline carried into the real binding).
pub fn parse_log(bytes: &[u8]) -> Result<LogParse, ParseError> {
    if bytes.len() < MAGIC.len() || bytes[..MAGIC.len()] != MAGIC {
        return Err(ParseError::BadMagic);
    }
    let mut frames = Vec::new();
    let mut pos = MAGIC.len() as u64;
    let mut expected_seq = 0u32;
    let mut valid_len = MAGIC.len();
    loop {
        if pos as usize == bytes.len() {
            break; // clean end
        }
        let remain = bytes.len() - pos as usize;
        // trailing damage, nothing live after it: the log ends at the last
        // complete frame — the caller truncates to `valid_len`
        let torn = |valid_len: &mut usize, frames: &[Frame], pos: u64| {
            *valid_len = if frames.is_empty() {
                MAGIC.len()
            } else {
                pos as usize
            };
        };
        if remain < HEADER {
            torn(&mut valid_len, &frames, pos);
            break;
        }
        let at = pos as usize;
        let seq = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap());
        let crc = u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap());
        let payload_end = at + HEADER + len as usize;
        let checksum_ok = len >= MIN_PAYLOAD && payload_end <= bytes.len() && {
            let mut input = Vec::with_capacity(8 + len as usize);
            input.extend_from_slice(&bytes[at..at + 8]);
            input.extend_from_slice(&bytes[at + HEADER..payload_end]);
            crc32(&input) == crc
        };
        if !checksum_ok {
            // Trailing damage or mid-file corruption? Scan forward for
            // a valid later frame (right sequence, sane length, good
            // checksum): found — the log is corrupt, loudly; not found
            // — everything from here is torn, truncate.
            let mut scan = at + 1;
            let mut live_after = false;
            while scan + HEADER <= bytes.len() {
                let s = u32::from_le_bytes(bytes[scan..scan + 4].try_into().unwrap());
                let l = u32::from_le_bytes(bytes[scan + 4..scan + 8].try_into().unwrap());
                let end = scan + HEADER + l as usize;
                if s == expected_seq + 1 && l >= MIN_PAYLOAD && end <= bytes.len() {
                    let mut input = Vec::with_capacity(8 + l as usize);
                    input.extend_from_slice(&bytes[scan..scan + 8]);
                    input.extend_from_slice(&bytes[scan + HEADER..end]);
                    if crc32(&input)
                        == u32::from_le_bytes(bytes[scan + 8..scan + 12].try_into().unwrap())
                    {
                        live_after = true;
                        break;
                    }
                }
                scan += 1;
            }
            if live_after {
                return Err(ParseError::Corrupt {
                    offset: pos,
                    detail: format!(
                        "damaged frame {} with a valid frame {} after it",
                        seq,
                        expected_seq + 1
                    ),
                });
            }
            torn(&mut valid_len, &frames, pos);
            break;
        }
        let frame =
            decode_payload(&bytes[at + HEADER..payload_end]).map_err(|e| ParseError::Corrupt {
                offset: pos,
                detail: format!("checksum-valid frame failed to decode: {e}"),
            })?;
        if seq != expected_seq {
            return Err(ParseError::Corrupt {
                offset: pos,
                detail: format!("frame sequence break: got {seq}, expected {expected_seq}"),
            });
        }
        expected_seq += 1;
        pos = payload_end as u64;
        valid_len = pos as usize;
        frames.push(frame);
    }
    Ok(LogParse {
        frames,
        next_seq: expected_seq,
        valid_len,
    })
}

/// The storage seam (ADR-0050's engine-internal, substrate-agnostic seam;
/// the point ADR-0051 decision 2 binds): append one committed frame. The
/// file log is the native binding (6.2); the browser shell binds a
/// JS-substrate implementation over it.
pub trait LogSink: std::fmt::Debug + Send {
    fn append(&mut self, frame: &Frame) -> Result<(), StorageError>;
    /// The `Db: Clone` seam (ADR-0064's snapshot): the boxed sink cloned as
    /// a fresh handle to the same substrate. The snapshot mechanism's only
    /// client clones in-memory machines (sink `None`); a durable machine's
    /// snapshot would carry a new handle that the runner restores over
    /// before any commit could reach it — never driven concurrently.
    fn clone_box(&self) -> Box<dyn LogSink>;
}

impl LogSink for FrameLog {
    fn append(&mut self, frame: &Frame) -> Result<(), StorageError> {
        FrameLog::append(self, frame)
    }
    fn clone_box(&self) -> Box<dyn LogSink> {
        Box::new(self.clone())
    }
}

/// An already-boxed sink is a sink — the substrate constructor hands the
/// machine a boxed dyn sink and the boot path re-wraps it.
impl LogSink for Box<dyn LogSink> {
    fn append(&mut self, frame: &Frame) -> Result<(), StorageError> {
        (**self).append(frame)
    }
    fn clone_box(&self) -> Box<dyn LogSink> {
        (**self).clone_box()
    }
}

/// The open log: the frames read at open, plus the append handle. `Db`
/// owns one; every commit appends exactly one frame (one commit, one
/// frame) through [`FrameLog::append`].
#[derive(Debug)]
pub struct FrameLog {
    file: std::fs::File,
    path: PathBuf,
    /// The next frame's sequence number — frames read at open count.
    next_seq: u32,
}

impl Clone for FrameLog {
    /// A fresh handle to the same log file (`try_clone` duplicates the
    /// descriptor): the `Db: Clone` seam (ADR-0064's snapshot). The
    /// snapshot mechanism's only client clones in-memory machines, whose
    /// sink is `None`; a cloned durable handle is never driven — the runner
    /// restores over it before any commit could reach it.
    fn clone(&self) -> Self {
        FrameLog {
            file: self
                .file
                .try_clone()
                .expect("FrameLog clone: the log handle is alive"),
            path: self.path.clone(),
            next_seq: self.next_seq,
        }
    }
}

impl FrameLog {
    /// Open (or create) the log at `path`: read every frame, applying the
    /// crash posture (truncate a torn tail; fail loudly on mid-file
    /// corruption), and return the frames plus the append handle. A fresh
    /// file gets its magic written (and synced) immediately, so the next
    /// open sees a valid, empty log. The parse itself is [`parse_log`] —
    /// the pure half the browser substrate binding shares.
    pub fn open(path: &Path) -> Result<(Vec<Frame>, FrameLog), StorageError> {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&MAGIC)?;
            file.sync_all()?;
            return Ok((
                Vec::new(),
                FrameLog {
                    file,
                    path: path.to_path_buf(),
                    next_seq: 0,
                },
            ));
        }
        let parse = parse_log(&bytes).map_err(|e| match e {
            ParseError::BadMagic => StorageError::BadMagic {
                path: path.to_path_buf(),
            },
            ParseError::Corrupt { offset, detail } => StorageError::Corrupt { offset, detail },
        })?;
        // The crash posture, applied to the file: everything past the valid
        // prefix is torn tail — truncate it away, then append from the end.
        if bytes.len() > parse.valid_len {
            file.set_len(parse.valid_len as u64)?;
        }
        file.seek(SeekFrom::End(0))?;
        Ok((
            parse.frames,
            FrameLog {
                file,
                path: path.to_path_buf(),
                next_seq: parse.next_seq,
            },
        ))
    }

    /// Append one frame: encode, write whole, fsync (one commit, one
    /// frame — ADR-0050 decision 3; the frame is written whole per commit,
    /// so a torn write can only ever cost the last frame).
    pub fn append(&mut self, frame: &Frame) -> Result<(), StorageError> {
        let bytes = encode_frame(self.next_seq, frame);
        self.file.write_all(&bytes)?;
        self.file.sync_all()?;
        self.next_seq += 1;
        Ok(())
    }

    /// The log's path (diagnostics).
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;

    fn datom(tx: uuid::Uuid, v: i64) -> Datom {
        Datom {
            entity: uuid::Uuid::now_v7(),
            attribute: crate::idents::DB_IDENT,
            op: Op::Assert,
            value: Value::int(v),
            tx,
        }
    }

    fn frame(v: i64) -> Frame {
        let tx = uuid::Uuid::now_v7();
        Frame {
            tx,
            datoms: vec![datom(tx, v)],
        }
    }

    fn tmpdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mentaculus-storage-{name}-{}",
            uuid::Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn crc32_known_vector() {
        // the classic check value
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn frame_codec_roundtrip() {
        let tx = uuid::Uuid::now_v7();
        let f = Frame {
            tx,
            datoms: vec![
                datom(tx, 1),
                Datom {
                    entity: uuid::Uuid::now_v7(),
                    attribute: crate::idents::DB_IDENT,
                    op: Op::Retract,
                    value: Value::string("héllo".into()),
                    tx,
                },
            ],
        };
        let bytes = encode_frame(3, &f);
        let (seq, len, crc) = (
            u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
        );
        assert_eq!(seq, 3);
        assert_eq!(len as usize + HEADER, bytes.len());
        // crc coverage is seq || len || payload — the header words and the
        // payload, skipping the crc field itself
        let mut crc_input = Vec::new();
        crc_input.extend_from_slice(&bytes[..8]);
        crc_input.extend_from_slice(&bytes[HEADER..]);
        assert_eq!(crc32(&crc_input), crc);
        assert_eq!(decode_payload(&bytes[HEADER..]).unwrap(), f);
    }

    #[test]
    fn open_write_reload_roundtrip() {
        let dir = tmpdir("roundtrip");
        let path = dir.join("session.mntlog");
        let (frames, mut log) = FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let f1 = frame(1);
        let f2 = frame(2);
        log.append(&f1).unwrap();
        log.append(&f2).unwrap();
        drop(log);
        let (frames, log) = FrameLog::open(&path).unwrap();
        assert_eq!(frames, vec![f1, f2]);
        assert_eq!(log.next_seq, 2);
    }

    #[test]
    fn torn_tail_is_truncated() {
        let dir = tmpdir("torn");
        let path = dir.join("session.mntlog");
        let (frames, mut log) = FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let f1 = frame(1);
        let f2 = frame(2);
        log.append(&f1).unwrap();
        log.append(&f2).unwrap();
        drop(log);
        // simulate a torn write: chop the file mid-second-frame
        let full = std::fs::read(&path).unwrap();
        let cut = full.len() - 3;
        std::fs::write(&path, &full[..cut]).unwrap();
        let (frames, mut log) = FrameLog::open(&path).unwrap();
        assert_eq!(frames, vec![f1.clone()], "the torn tail frame is discarded");
        assert_eq!(log.next_seq, 1);
        // the file is physically truncated: the next append reuses seq 1
        let f3 = frame(3);
        log.append(&f3).unwrap();
        drop(log);
        let (frames, _) = FrameLog::open(&path).unwrap();
        assert_eq!(frames, vec![f1, f3]);
    }

    #[test]
    fn midfile_corruption_is_loud() {
        let dir = tmpdir("corrupt");
        let path = dir.join("session.mntlog");
        let (frames, mut log) = FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let f1 = frame(1);
        let f2 = frame(2);
        let f3 = frame(3);
        log.append(&f1).unwrap();
        log.append(&f2).unwrap();
        log.append(&f3).unwrap();
        drop(log);
        // corrupt bytes INSIDE frame 1's payload — frame 2 survives, so the
        // resync finds a live frame and the load fails loudly
        let mut bytes = std::fs::read(&path).unwrap();
        let after_first = MAGIC.len() + HEADER;
        bytes[after_first + 2] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        match FrameLog::open(&path) {
            Err(StorageError::Corrupt { offset, .. }) => {
                assert_eq!(offset, MAGIC.len() as u64)
            }
            other => panic!("expected a loud corruption error, got {other:?}"),
        }
    }

    #[test]
    fn bad_magic_is_loud() {
        let dir = tmpdir("magic");
        let path = dir.join("other.bin");
        std::fs::write(&path, b"not a log at all").unwrap();
        assert!(matches!(
            FrameLog::open(&path),
            Err(StorageError::BadMagic { .. })
        ));
    }

    #[test]
    fn checksum_valid_but_undecodable_is_corruption() {
        // Flip a payload byte AND its checksum coverage: recompute the crc
        // over the damaged frame so the checksum passes but the payload no
        // longer decodes — decision 7's "unparseable value" case, loud.
        let dir = tmpdir("undecodable");
        let path = dir.join("session.mntlog");
        let (_, mut log) = FrameLog::open(&path).unwrap();
        let f1 = frame(1);
        let f2 = frame(2);
        log.append(&f1).unwrap();
        log.append(&f2).unwrap();
        drop(log);
        let mut bytes = std::fs::read(&path).unwrap();
        let at = MAGIC.len();
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        // damage the datom's value TAG byte (payload = tx 16 + count 4 +
        // op 1 + entity 16 + attr 16, then the value's tag) so the payload
        // cannot decode — then recompute the frame's crc over the damaged
        // content so the checksum alone still passes
        bytes[at + HEADER + 16 + 4 + 1 + 16 + 16] = 0x99;
        // recompute the frame's crc over the damaged content
        let mut input = Vec::new();
        input.extend_from_slice(&bytes[at..at + 8]);
        input.extend_from_slice(&bytes[at + HEADER..at + HEADER + len]);
        let crc = crc32(&input);
        bytes[at + 8..at + 12].copy_from_slice(&crc.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        // the second frame still parses, so this is the loud case
        match FrameLog::open(&path) {
            Err(StorageError::Corrupt { detail, .. }) => {
                assert!(detail.contains("decode"), "{detail}")
            }
            other => panic!("expected a loud corruption error, got {other:?}"),
        }
    }
}
