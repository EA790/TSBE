/**
 * Host boundary for app features.
 *
 * The engine cannot open a socket or read a file, so a feature that needs one
 * takes a capability object. This module defines the smallest useful shapes and
 * a fake implementation of each, which is what the checks use.
 */

import type { AppCapability } from './feature';

export interface HostCapabilities {
  /** True when the host can provide this service. */
  has(capability: AppCapability): boolean;
  /** Throws a descriptive error when a required capability is missing. */
  require(capability: AppCapability): void;
}

export class Capabilities implements HostCapabilities {
  private readonly available: Set<AppCapability>;

  constructor(available: Iterable<AppCapability> = []) {
    this.available = new Set(available);
  }

  has(capability: AppCapability): boolean {
    return this.available.has(capability);
  }

  require(capability: AppCapability): void {
    if (!this.available.has(capability)) {
      throw new Error(`this feature needs the "${capability}" capability, which the host did not provide`);
    }
  }

  static all(): Capabilities {
    return new Capabilities(['files', 'network', 'media', 'device', 'telephony', 'system', 'ui']);
  }
}

/** Monotonic millisecond clock. Injectable so time-dependent logic is testable. */
export interface Clock {
  now(): number;
}

export class FakeClock implements Clock {
  constructor(private millis = 0) {}

  now(): number {
    return this.millis;
  }

  advance(ms: number): number {
    this.millis += Math.max(0, ms);
    return this.millis;
  }

  set(ms: number): void {
    this.millis = Math.max(0, ms);
  }
}

/** Minimal byte transport, standing in for a socket or a filesystem read. */
export interface Readable {
  read(maxBytes?: number): Uint8Array | null;
}

export interface Writable {
  write(chunk: Uint8Array): void;
}

/** In-memory transport pair, for protocol tests that must stay offline. */
export class MemoryPipe {
  readonly outbound: Uint8Array[] = [];

  constructor(private queue: Uint8Array[] = []) {}

  readonly readable: Readable = {
    read: (maxBytes = Infinity): Uint8Array | null => {
      const next = this.queue.shift();
      if (!next) return null;
      return next.length > maxBytes ? next.subarray(0, maxBytes) : next;
    },
  };

  readonly writable: Writable = {
    write: (chunk: Uint8Array): void => {
      this.outbound.push(chunk);
    },
  };

  push(chunk: Uint8Array): void {
    this.queue.push(chunk);
  }

  get pending(): number {
    return this.queue.length;
  }

  written(): Uint8Array {
    let total = 0;
    for (const chunk of this.outbound) total += chunk.length;
    const out = new Uint8Array(total);
    let offset = 0;
    for (const chunk of this.outbound) {
      out.set(chunk, offset);
      offset += chunk.length;
    }
    return out;
  }
}

/** Clamp helper used across app features; kept here so they share one copy. */
export const clamp = (value: number, min: number, max: number): number =>
  value < min ? min : value > max ? max : value;

export const clamp01 = (value: number): number => clamp(value, 0, 1);
