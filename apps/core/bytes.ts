/**
 * Byte helpers shared by the app features.
 *
 * Everything is implemented here rather than taken from a platform global:
 * `TextEncoder`, `atob` and `Buffer` are all host-dependent, and the engine is
 * compiled with no ambient types so it cannot depend on them by accident.
 */

const HEX = '0123456789abcdef';
const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

/** UTF-8 encode, including surrogate pairs. Unpaired surrogates become U+FFFD. */
export function utf8Encode(text: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < text.length; i++) {
    let code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        code = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
        i += 1;
      } else {
        code = 0xfffd;
      }
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      code = 0xfffd;
    }

    if (code < 0x80) out.push(code);
    else if (code < 0x800) out.push(0xc0 | (code >> 6), 0x80 | (code & 63));
    else if (code < 0x10000) {
      out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
    } else {
      out.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 63),
        0x80 | ((code >> 6) & 63),
        0x80 | (code & 63),
      );
    }
  }
  return Uint8Array.from(out);
}

/** UTF-8 decode. Malformed sequences become U+FFFD rather than throwing. */
export function utf8Decode(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; ) {
    const b0 = bytes[i] as number;
    if (b0 < 0x80) {
      out += String.fromCharCode(b0);
      i += 1;
      continue;
    }
    let need = 0;
    let code = 0;
    let min = 0;
    if (b0 >= 0xc2 && b0 <= 0xdf) {
      need = 1;
      code = b0 & 0x1f;
      min = 0x80;
    } else if (b0 >= 0xe0 && b0 <= 0xef) {
      need = 2;
      code = b0 & 0x0f;
      min = 0x800;
    } else if (b0 >= 0xf0 && b0 <= 0xf4) {
      need = 3;
      code = b0 & 0x07;
      min = 0x10000;
    } else {
      out += '\ufffd';
      i += 1;
      continue;
    }
    if (i + need >= bytes.length + 0 && i + need > bytes.length - 1) {
      out += '\ufffd';
      break;
    }
    let valid = true;
    for (let k = 1; k <= need; k++) {
      const b = bytes[i + k] as number;
      if ((b & 0xc0) !== 0x80) {
        valid = false;
        break;
      }
      code = (code << 6) | (b & 63);
    }
    if (!valid || code < min || code > 0x10ffff) {
      out += '\ufffd';
      i += 1;
      continue;
    }
    if (code > 0xffff) {
      const offset = code - 0x10000;
      out += String.fromCharCode(0xd800 + (offset >> 10), 0xdc00 + (offset & 1023));
    } else {
      out += String.fromCharCode(code);
    }
    i += need + 1;
  }
  return out;
}

export function toHex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += (HEX[b >> 4] ?? '0') + (HEX[b & 15] ?? '0');
  return out;
}

export function fromHex(text: string): Uint8Array {
  const clean = text.replace(/[^0-9a-fA-F]/g, '');
  const out = new Uint8Array(Math.floor(clean.length / 2));
  for (let i = 0; i < out.length; i++) out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export function toBase64(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const a = bytes[i] as number;
    const b = i + 1 < bytes.length ? (bytes[i + 1] as number) : -1;
    const c = i + 2 < bytes.length ? (bytes[i + 2] as number) : -1;
    out += B64[a >> 2];
    out += B64[((a & 3) << 4) | (b < 0 ? 0 : b >> 4)];
    out += b < 0 ? '=' : B64[((b & 15) << 2) | (c < 0 ? 0 : c >> 6)];
    out += c < 0 ? '=' : B64[c & 63];
  }
  return out;
}

export function fromBase64(text: string): Uint8Array {
  const clean = text.replace(/[\s=]/g, '');
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4));
  let o = 0;
  for (let i = 0; i < clean.length; i += 4) {
    const a = B64.indexOf(clean[i] as string);
    const b = B64.indexOf(clean[i + 1] as string);
    const c = B64.indexOf(clean[i + 2] as string);
    const d = B64.indexOf(clean[i + 3] as string);
    if (a < 0 || b < 0) throw new Error('invalid base64 payload');
    out[o++] = (a << 2) | (b >> 4);
    if (c >= 0) out[o++] = ((b & 15) << 4) | (c >> 2);
    if (d >= 0) out[o++] = ((c & 3) << 6) | d;
  }
  return o === out.length ? out : out.subarray(0, o);
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[i] = c >>> 0;
  }
  return table;
})();

/** CRC-32 (IEEE 802.3), the checksum ZIP and PNG use. */
export function crc32(bytes: Uint8Array, seed = 0): number {
  let crc = (seed ^ 0xffffffff) >>> 0;
  for (const b of bytes) crc = ((crc >>> 8) ^ (CRC_TABLE[(crc ^ b) & 0xff] as number)) >>> 0;
  return (crc ^ 0xffffffff) >>> 0;
}

export function concatBytes(...parts: readonly Uint8Array[]): Uint8Array {
  let total = 0;
  for (const part of parts) total += part.length;
  const out = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

export function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

/** Big-endian reader with bounds checks, so a malformed file throws clearly. */
export class ByteReader {
  offset = 0;

  constructor(private readonly bytes: Uint8Array) {}

  get remaining(): number {
    return this.bytes.length - this.offset;
  }

  get eof(): boolean {
    return this.offset >= this.bytes.length;
  }

  private need(count: number): void {
    if (this.offset + count > this.bytes.length) {
      throw new RangeError(`read of ${count} bytes at ${this.offset} runs past the end`);
    }
  }

  u8(): number {
    this.need(1);
    return this.bytes[this.offset++] as number;
  }

  u16be(): number {
    this.need(2);
    const v = ((this.bytes[this.offset] as number) << 8) | (this.bytes[this.offset + 1] as number);
    this.offset += 2;
    return v;
  }

  u16le(): number {
    this.need(2);
    const v = (this.bytes[this.offset] as number) | ((this.bytes[this.offset + 1] as number) << 8);
    this.offset += 2;
    return v;
  }

  u32le(): number {
    this.need(4);
    const b = this.bytes;
    const o = this.offset;
    const v =
      ((b[o] as number) +
        ((b[o + 1] as number) << 8) +
        ((b[o + 2] as number) << 16) +
        (b[o + 3] as number) * 0x1000000) >>>
      0;
    this.offset += 4;
    return v;
  }

  u32be(): number {
    this.need(4);
    const b = this.bytes;
    const o = this.offset;
    const v =
      ((b[o] as number) * 0x1000000 +
        ((b[o + 1] as number) << 16) +
        ((b[o + 2] as number) << 8) +
        (b[o + 3] as number)) >>>
      0;
    this.offset += 4;
    return v;
  }

  bytesOf(count: number): Uint8Array {
    this.need(count);
    const out = this.bytes.subarray(this.offset, this.offset + count);
    this.offset += count;
    return out;
  }

  ascii(count: number): string {
    let out = '';
    for (const b of this.bytesOf(count)) out += String.fromCharCode(b);
    return out;
  }

  /** Base-128 varint, little-endian continuation, as SQLite and protobuf use. */
  varint(): number {
    let value = 0;
    for (let i = 0; i < 9; i++) {
      const byte = this.u8();
      value = value * 128 + (byte & 0x7f);
      if ((byte & 0x80) === 0) return value;
    }
    throw new Error('varint is longer than nine bytes');
  }
}

export class ByteWriter {
  private out: number[] = [];

  u8(value: number): this {
    this.out.push(value & 0xff);
    return this;
  }

  u16be(value: number): this {
    return this.u8((value >> 8) & 0xff).u8(value & 0xff);
  }

  u16le(value: number): this {
    return this.u8(value & 0xff).u8((value >> 8) & 0xff);
  }

  u32le(value: number): this {
    return this.u8(value & 0xff)
      .u8((value >>> 8) & 0xff)
      .u8((value >>> 16) & 0xff)
      .u8((value >>> 24) & 0xff);
  }

  u32be(value: number): this {
    return this.u8((value >>> 24) & 0xff)
      .u8((value >>> 16) & 0xff)
      .u8((value >>> 8) & 0xff)
      .u8(value & 0xff);
  }

  bytes(part: Uint8Array): this {
    for (const b of part) this.out.push(b);
    return this;
  }

  ascii(text: string): this {
    for (let i = 0; i < text.length; i++) this.out.push(text.charCodeAt(i) & 0xff);
    return this;
  }

  get length(): number {
    return this.out.length;
  }

  /** Overwrites an already-written byte, for flags and back-patched lengths. */
  patch(index: number, value: number): this {
    if (index < 0 || index >= this.out.length) throw new RangeError(`patch at ${index} is out of range`);
    this.out[index] = value & 0xff;
    return this;
  }

  toBytes(): Uint8Array {
    return Uint8Array.from(this.out);
  }
}

/** Human byte size, e.g. 1536 -> "1.5 KiB". */
export function formatBytes(bytes: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : Math.round(value * 10) / 10} ${units[unit]}`;
}
