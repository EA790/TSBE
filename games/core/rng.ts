/**
 * Deterministic randomness.
 *
 * The engine never uses Math.random. Saves replay by seed, and separate systems
 * draw from named streams: adding a roll to the war system must not change what
 * the weather system rolls on the same day.
 */

/** FNV-1a over UTF-8 bytes; stable across platforms. */
export function hashString(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

/** Mulberry32: small, fast, good enough for games, and exactly reproducible. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export class Rng {
  private readonly next01: () => number;

  constructor(seed: number) {
    this.next01 = mulberry32(seed >>> 0);
  }

  /** Uniform float in [0, 1). */
  float(): number {
    return this.next01();
  }

  /** Integer in [min, max] inclusive. */
  int(min: number, max: number): number {
    if (max < min) throw new RangeError(`empty range ${min}..${max}`);
    return min + Math.floor(this.next01() * (max - min + 1));
  }

  bool(p = 0.5): boolean {
    return this.next01() < p;
  }

  pick<T>(items: readonly T[]): T {
    if (items.length === 0) throw new RangeError('pick from empty array');
    return items[Math.floor(this.next01() * items.length)] as T;
  }

  /** Fisher-Yates on a copy; the input is never mutated. */
  shuffle<T>(items: readonly T[]): T[] {
    const out = items.slice();
    for (let i = out.length - 1; i > 0; i--) {
      const j = Math.floor(this.next01() * (i + 1));
      const a = out[i] as T;
      out[i] = out[j] as T;
      out[j] = a;
    }
    return out;
  }

  /** A weighted pick from `[value, weight]` pairs. */
  weighted<T>(entries: readonly (readonly [T, number])[]): T {
    const total = entries.reduce((sum, [, w]) => sum + Math.max(0, w), 0);
    if (total <= 0) throw new RangeError('weights must sum above zero');
    let roll = this.next01() * total;
    for (const [value, weight] of entries) {
      roll -= Math.max(0, weight);
      if (roll <= 0) return value;
    }
    return (entries[entries.length - 1] as readonly [T, number])[0];
  }

  /**
   * An independent stream. Two systems forked from the same root cannot
   * perturb each other's sequence.
   */
  stream(label: string): Rng {
    return new Rng(hashString(`${label}:${this.next01().toFixed(9)}`) ^ this.next01() * 2 ** 32);
  }
}

/** Property-style helper: two RNGs with the same seed agree forever. */
export function sameSequence(seed: number, count: number): boolean {
  const a = new Rng(seed);
  const b = new Rng(seed);
  for (let i = 0; i < count; i++) if (a.float() !== b.float()) return false;
  return true;
}
