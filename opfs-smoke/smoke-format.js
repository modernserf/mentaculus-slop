// Frame codec + crash posture for the OPFS flush smoke test (ADR-0051
// decision 7) — a faithful JS mirror of `src/storage.rs` (ADR-0050): the
// 8-byte magic `MNTLOG\x01\0`, the 12-byte frame header
// `[u32 seq][u32 len][u32 crc]`, CRC-32 (IEEE, poly 0xEDB88320 reflected)
// over `seq || len || payload`, and `FrameLog::open`'s crash posture — a
// torn tail truncates, mid-file corruption fails loudly. Harness frames
// carry one Assert datom whose Int value is the frame's index, so a
// recovered log reads back its own committed prefix. Values are LEB128
// varints per `src/value.rs` (`put_u64`), not fixed-width. Loaded via
// importScripts (classic workers — SharedWorker module scripts are not
// portable). Self-test vector: crc32("123456789") = 0xcbf43926.
(function () {
  'use strict';

  const MAGIC = new Uint8Array([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]);
  const HEADER = 12;
  // src/storage.rs's resync-scan sanity floor: tx id (16) + a plausible
  // count field.
  const MIN_PAYLOAD = 16 + 1;

  const CRC_TABLE = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    CRC_TABLE[n] = c >>> 0;
  }
  function crc32(bytes) {
    let crc = 0xffffffff;
    for (let i = 0; i < bytes.length; i++) crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
  }
  function crc32SelfTest() {
    return crc32(new TextEncoder().encode('123456789')) === 0xcbf43926 && crc32(new Uint8Array(0)) === 0;
  }

  const u32 = (b, at) => (b[at] | (b[at + 1] << 8) | (b[at + 2] << 16) | (b[at + 3] << 24)) >>> 0;

  // LEB128 unsigned varint (src/value.rs's put_u64 / its inverse). BigInt
  // is used because Int values are stored as u64 (the tag-order XOR).
  function putLeb128(bytes, x) {
    let v = BigInt.asUintN(64, x);
    do {
      let byte = Number(v & 0x7fn);
      v >>= 7n;
      if (v !== 0n) byte |= 0x80;
      bytes.push(byte);
    } while (v !== 0n);
  }
  function takeLeb128(buf, pos) {
    let result = 0n;
    let shift = 0n;
    let p = pos;
    while (true) {
      if (p >= buf.length) return null;
      const byte = buf[p++];
      result |= BigInt(byte & 0x7f) << shift;
      if ((byte & 0x80) === 0) break;
      shift += 7n;
      if (shift > 63n) return null;
    }
    return { value: result, next: p };
  }

  // One harness frame: payload = tx(16) + count(4) + [op(1) + e(16) +
  // a(16) + Int(tag 0 + LEB128(seq XOR 0x8000…))]; the value decodes back
  // to i64 `seq`, so frames self-describe their position. All bytes are
  // deterministic in seq (byte-stable re-verification).
  function encodeFrame(seq) {
    const value = [];
    value.push(0); // value tag: Int
    putLeb128(value, BigInt(seq) ^ 0x8000000000000000n); // i64 → u64 monotone
    const payload = new Uint8Array(16 + 4 + 1 + 16 + 16 + value.length);
    const dv = new DataView(payload.buffer);
    for (let i = 0; i < 16; i++) payload[i] = (0xa0 + ((seq + i) & 0x0f)) & 0xff; // tx
    dv.setUint32(16, 1, true); // one datom
    payload[20] = 0; // op: Assert
    for (let i = 21; i < 37; i++) payload[i] = (0xe0 + ((seq + i) & 0x0f)) & 0xff; // entity
    for (let i = 37; i < 53; i++) payload[i] = (0xb0 + ((seq + i) & 0x0f)) & 0xff; // attribute
    payload.set(value, 53);
    const frame = new Uint8Array(HEADER + payload.length);
    const fdv = new DataView(frame.buffer);
    fdv.setUint32(0, seq >>> 0, true);
    fdv.setUint32(4, payload.length, true);
    const input = new Uint8Array(8 + payload.length);
    input.set(frame.subarray(0, 8), 0);
    input.set(payload, 8);
    fdv.setUint32(8, crc32(input), true);
    frame.set(payload, HEADER);
    return frame;
  }

  // Structural value walk — mirrors decode_value's shape (tags 0–6)
  // closely enough that a checksum-valid but malformed payload is caught
  // (decision 7's checksum-valid-but-undecodable loud case). Returns
  // { ok, next, int? } where `int` is the decoded i64 when tag 0.
  function walkValue(buf, pos, depth) {
    if (depth > 100 || pos >= buf.length) return { ok: false, detail: 'truncated value' };
    const tag = buf[pos++];
    switch (tag) {
      case 0: {
        const r = takeLeb128(buf, pos);
        if (!r) return { ok: false, detail: 'truncated int' };
        const i = BigInt.asIntN(64, r.value ^ 0x8000000000000000n);
        const int = i >= -9007199254740991n && i <= 9007199254740991n ? Number(i) : null;
        return { ok: true, next: r.next, int };
      }
      case 1: {
        if (pos + 8 > buf.length) return { ok: false, detail: 'truncated float' };
        return { ok: true, next: pos + 8 };
      }
      case 2:
      case 3: {
        const r = takeLeb128(buf, pos);
        if (!r) return { ok: false, detail: 'truncated length' };
        const len = r.value;
        if (len > BigInt(buf.length - r.next)) return { ok: false, detail: 'length past end' };
        return { ok: true, next: r.next + Number(len) };
      }
      case 4: {
        if (pos + 16 > buf.length) return { ok: false, detail: 'truncated box id' };
        let p = pos + 16;
        const r = takeLeb128(buf, p);
        if (!r) return { ok: false, detail: 'truncated box length' };
        p = r.next;
        for (let i = 0; i < Number(r.value); i++) {
          const item = walkValue(buf, p, depth + 1);
          if (!item.ok) return item;
          p = item.next;
        }
        return { ok: true, next: p };
      }
      case 5: {
        const r = takeLeb128(buf, pos);
        if (!r) return { ok: false, detail: 'truncated map length' };
        let p = r.next;
        for (let i = 0; i < Number(r.value); i++) {
          const key = walkValue(buf, p, depth + 1);
          if (!key.ok) return key;
          p = key.next;
          if (p >= buf.length) return { ok: false, detail: 'truncated map pair' };
          const has = buf[p++];
          if (has === 1) {
            const val = walkValue(buf, p, depth + 1);
            if (!val.ok) return val;
            p = val.next;
          } else if (has !== 0) {
            return { ok: false, detail: 'bad map pair tag' };
          }
        }
        return { ok: true, next: p };
      }
      case 6: {
        let r = takeLeb128(buf, pos);
        if (!r) return { ok: false, detail: 'truncated var id' };
        r = takeLeb128(buf, r.next);
        if (!r) return { ok: false, detail: 'truncated var name length' };
        if (r.value > BigInt(buf.length - r.next)) return { ok: false, detail: 'name past end' };
        return { ok: true, next: r.next + Number(r.value) };
      }
      default:
        return { ok: false, detail: 'bad value tag ' + tag };
    }
  }

  // Structural payload walk — mirrors decode_payload: tx(16), count(4),
  // then per datom op(1) + e(16) + a(16) + value. Trailing payload bytes
  // are tolerated (the core's decode consumes `count` datoms and stops).
  function walkPayload(payload) {
    if (payload.length < 20) return { ok: false, detail: 'payload too short' };
    const count = u32(payload, 16);
    let pos = 20;
    let firstInt = null;
    for (let i = 0; i < count; i++) {
      if (pos >= payload.length) return { ok: false, detail: 'truncated datom list' };
      const op = payload[pos++];
      if (op > 1) return { ok: false, detail: 'bad op ' + op };
      if (pos + 32 > payload.length) return { ok: false, detail: 'truncated datom ids' };
      pos += 32;
      const v = walkValue(payload, pos, 0);
      if (!v.ok) return v;
      if (i === 0 && v.int !== null && v.int !== undefined) firstInt = v.int;
      pos = v.next;
    }
    return { ok: true, firstInt };
  }

  // FrameLog::open's parse, minus the file mutation: parse `bytes`,
  // classify the tail, and report where a torn tail would truncate to
  // (`endPos`). Statuses: empty (fresh file), bad-magic, clean, torn
  // (trailing damage — truncate to endPos), corrupt (mid-file damage,
  // sequence break, or undecodable payload — loud, never repaired).
  function parseLog(bytes) {
    const size = bytes.length;
    if (size === 0) return { status: 'empty', frames: [], endPos: MAGIC.length, size };
    if (size < MAGIC.length || !MAGIC.every((b, i) => bytes[i] === b)) {
      return { status: 'bad-magic', frames: [], endPos: MAGIC.length, size };
    }
    const frames = [];
    let pos = MAGIC.length;
    let expectedSeq = 0;
    const tornTail = () => ({ status: 'torn', frames, endPos: pos, size, tornFrom: pos });
    while (true) {
      if (pos === size) return { status: 'clean', frames, endPos: pos, size };
      const remain = size - pos;
      if (remain < HEADER) return tornTail();
      const at = pos;
      const seq = u32(bytes, at);
      const len = u32(bytes, at + 4);
      const crc = u32(bytes, at + 8);
      const payloadEnd = at + HEADER + len;
      let checksumOk = len >= MIN_PAYLOAD && payloadEnd <= size;
      if (checksumOk) {
        const input = new Uint8Array(8 + len);
        input.set(bytes.subarray(at, at + 8), 0);
        input.set(bytes.subarray(at + HEADER, payloadEnd), 8);
        checksumOk = crc32(input) === crc;
      }
      if (!checksumOk) {
        // Resync scan (storage.rs): a valid frame with the *next*
        // expected sequence after the damage proves mid-file corruption —
        // the loud case; finding none proves a torn tail.
        let scan = at + 1;
        let liveAfter = false;
        while (scan + HEADER <= size) {
          const s = u32(bytes, scan);
          const l = u32(bytes, scan + 4);
          const end = scan + HEADER + l;
          if (s === expectedSeq + 1 && l >= MIN_PAYLOAD && end <= size) {
            const input = new Uint8Array(8 + l);
            input.set(bytes.subarray(scan, scan + 8), 0);
            input.set(bytes.subarray(scan + HEADER, end), 8);
            if (crc32(input) === u32(bytes, scan + 8)) {
              liveAfter = true;
              break;
            }
          }
          scan++;
        }
        if (liveAfter) {
          return {
            status: 'corrupt',
            frames,
            endPos: pos,
            size,
            corruptAt: pos,
            detail: 'damaged frame ' + seq + ' with a valid frame ' + (expectedSeq + 1) + ' after it',
          };
        }
        return tornTail();
      }
      const decoded = walkPayload(bytes.subarray(at + HEADER, payloadEnd));
      if (!decoded.ok) {
        return {
          status: 'corrupt',
          frames,
          endPos: pos,
          size,
          corruptAt: pos,
          detail: 'checksum-valid frame failed to decode: ' + decoded.detail,
        };
      }
      if (seq !== expectedSeq) {
        return {
          status: 'corrupt',
          frames,
          endPos: pos,
          size,
          corruptAt: pos,
          detail: 'frame sequence break: got ' + seq + ', expected ' + expectedSeq,
        };
      }
      expectedSeq++;
      pos = payloadEnd;
      frames.push({ seq, index: decoded.firstInt });
    }
  }

  const MntFormat = {
    MAGIC,
    HEADER,
    MIN_PAYLOAD,
    crc32,
    crc32SelfTest,
    encodeFrame,
    parseLog,
  };
  self.MntFormat = MntFormat;
})();
