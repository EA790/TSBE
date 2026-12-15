/**
 * The audio backend panel.
 *
 * Every row comes from `studio_audio_json`; this file has no list of its own.
 * That matters because the table is also the catalogue appendix and the CLI
 * output — three views of one registry, which cannot disagree.
 *
 * Status is the catalogue's: `I` means the signal path is implemented and
 * tested in Rust, not that the platform API was called. The panel says so in the
 * footer rather than leaving a reader to guess.
 */
import { useMemo, useState } from 'react';
import type { StudioAudio, StudioAudioRow } from '../../core-bridge';

type Props = {
  audio: StudioAudio | null;
  onBack: () => void;
  /** Inside the editor dock there is no page to go back to. */
  embedded?: boolean;
};

const TONE: Record<StudioAudioRow['status'], 'good' | 'warn' | undefined> = {
  I: 'good',
  S: 'warn',
  D: undefined,
};

export function AudioPanel({ audio, onBack, embedded = false }: Props) {
  const [platform, setPlatform] = useState('android');
  const [query, setQuery] = useState('');
  const [onlyImplemented, setOnlyImplemented] = useState(false);

  const active = audio?.platforms.find((item) => item.id === platform) ?? audio?.platforms[0];
  const rows = useMemo(() => {
    if (!active) return [];
    const needle = query.trim().toLowerCase();
    return active.rows.filter((row) => {
      if (onlyImplemented && row.status !== 'I') return false;
      if (!needle) return true;
      return (
        row.name.toLowerCase().includes(needle) ||
        row.id.includes(needle) ||
        row.kind.includes(needle) ||
        row.dsp.toLowerCase().includes(needle)
      );
    });
  }, [active, query, onlyImplemented]);

  if (!audio) {
    return (
      <section className="studio-sheet" data-embedded={embedded || undefined} aria-label="Audio backends">
        <h2>Audio backends</h2>
        <p className="studio-hint">
          The Rust core is not loaded, so the registry cannot be read. Nothing is shown rather than
          a second copy in the browser.
        </p>
        {!embedded && (
          <button type="button" className="studio-button" onClick={onBack}>
            Back
          </button>
        )}
      </section>
    );
  }

  const nameOf = (id: string) => active?.rows.find((row) => row.id === id)?.name ?? id;

  return (
    <section className="studio-sheet" data-embedded={embedded || undefined} aria-label="Audio backends">
      <div>
        <h2>Audio backends</h2>
        <p className="studio-hint">
          {audio.total} platform APIs across Android, Linux and Windows, read from
          <code> audio_backends.rs</code>. <strong>I</strong> means the processing path exists in
          <code> audio_dsp.rs</code> or <code>midi.rs</code>; the binding to the platform library is
          scaffolded, because this build cannot open a driver.
        </p>
      </div>

      <div className="studio-audio-switch" role="tablist" aria-label="Platform">
        {audio.platforms.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={item.id === active?.id}
            className="studio-button"
            data-variant={item.id === active?.id ? 'primary' : undefined}
            onClick={() => setPlatform(item.id)}
          >
            {item.label}
            <span className="studio-audio-count">
              {item.implemented}/{item.count}
            </span>
          </button>
        ))}
      </div>

      {active && (
        <>
          <p className="studio-hint studio-audio-chain">
            Routing order: {active.preference.map(nameOf).join(' → ')}
          </p>

          <div className="studio-audio-tools">
            <label className="studio-field">
              <span>Filter</span>
              <input
                type="text"
                value={query}
                placeholder="reverb, codec, wasapi…"
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            <label className="studio-check">
              <input
                type="checkbox"
                checked={onlyImplemented}
                onChange={(event) => setOnlyImplemented(event.target.checked)}
              />
              Implemented only
            </label>
            <span className="studio-hint">
              {rows.length} of {active.count} shown
            </span>
          </div>

          <div className="studio-table-wrap">
            <table className="studio-table studio-audio-table">
              <thead>
                <tr>
                  <th scope="col">API</th>
                  <th scope="col">Kind</th>
                  <th scope="col">Status</th>
                  <th scope="col">Latency</th>
                  <th scope="col">Ch</th>
                  <th scope="col">Rust processor</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.id}>
                    <td>
                      {row.name}
                      <span className="studio-audio-id"> {row.id}</span>
                    </td>
                    <td>{row.kind}</td>
                    <td>
                      <span className="studio-badge" data-tone={TONE[row.status]}>
                        {row.status}
                      </span>
                    </td>
                    <td>{row.latency}</td>
                    <td>
                      {row.channels}
                      {row.resamples ? ' · rs' : ''}
                      {row.hotplug ? ' · hp' : ''}
                    </td>
                    <td>{row.dsp ? <code>{row.dsp}</code> : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}

      <div className="studio-save">
        {!embedded && (
          <button type="button" className="studio-button" onClick={onBack}>
            Back to editor
          </button>
        )}
        <code>registry: audio_backends.rs · {audio.total} rows</code>
      </div>
    </section>
  );
}
